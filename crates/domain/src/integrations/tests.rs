use super::*;
use crate::EntityId;

fn day(value: &str) -> CivilDate {
    value.parse().unwrap()
}
fn id(n: u128) -> EntityId {
    EntityId::from_uuid(uuid::Uuid::from_u128(n)).unwrap()
}
fn api() -> ConnectionInput {
    ConnectionInput {
        kind: ConnectionKind::ApiClient,
        label: "Sistema fictício de custos".into(),
        account_ref: "conta-ficticia.01".into(),
        scopes: vec![ApiScope::Context, ApiScope::Documents],
        scope_ids: vec![id(1)],
        destination_url: None,
        expires_on: day("2027-06-30"),
    }
}

#[test]
fn connection_never_takes_public_accounts_or_passwords() {
    let today = day("2027-01-02");
    assert_eq!(api().validate(today), Ok(()));
    for account in ["usuario:senha", "pessoa@empresa", "a/b", ""] {
        let mut input = api();
        input.account_ref = account.into();
        assert_eq!(input.validate(today), Err(ConnectionError::Account));
    }
    for account in ["SICOP-conta", "sgpe01"] {
        let mut input = api();
        input.account_ref = account.into();
        assert_eq!(input.validate(today), Err(ConnectionError::PublicSystem));
    }
    let mut input = api();
    input.label = "Integração Sicop".into();
    assert_eq!(input.validate(today), Err(ConnectionError::PublicSystem));
    let json = serde_json::json!({"kind":"api_client","label":"x y","account_ref":"a",
        "scopes":["contexto:ler"],"scope_ids":[id(1)],"destination_url":null,
        "expires_on":"2027-06-30","senha":"nao"});
    assert!(serde_json::from_value::<ConnectionInput>(json).is_err());
}

#[test]
fn scopes_ids_destination_and_expiry_are_bounded() {
    let today = day("2027-01-02");
    let mut input = api();
    input.scopes.clear();
    assert_eq!(input.validate(today), Err(ConnectionError::Scopes));
    let mut input = api();
    input.scopes = vec![ApiScope::Context, ApiScope::Context];
    assert_eq!(input.validate(today), Err(ConnectionError::Scopes));
    let mut input = api();
    input.scope_ids.clear();
    assert_eq!(input.validate(today), Err(ConnectionError::ScopeIds));
    let mut input = api();
    input.scope_ids = (1..=51).map(id).collect();
    assert_eq!(input.validate(today), Err(ConnectionError::ScopeIds));
    for expiry in ["2027-01-02", "2028-01-04"] {
        let mut input = api();
        input.expires_on = day(expiry);
        assert_eq!(input.validate(today), Err(ConnectionError::Expiry));
    }
    let mut hook = api();
    hook.kind = ConnectionKind::OutboundWebhook;
    hook.scopes.clear();
    hook.scope_ids.clear();
    assert_eq!(hook.validate(today), Err(ConnectionError::Destination));
    hook.destination_url = Some("https://destino.exemplo.test/avisos/canteiro".into());
    assert_eq!(hook.validate(today), Ok(()));
    for url in [
        "http://destino.exemplo.test/a",
        "https://usuario:senha@destino.exemplo.test/a",
        "https://destino.exemplo.test/a?token=1",
        "https://destino.exemplo.test/a#f",
        "https://127.0.0.1/a",
        "https://localhost/a",
        "https://servidor.local/a",
        "https://Destino.Exemplo.test/a",
    ] {
        assert_eq!(
            valid_destination(url),
            Err(ConnectionError::Destination),
            "{url}"
        );
    }
    for url in [
        "https://www.sicop.sc.gov.br/api",
        "https://compras.sc.gov.br/a",
        "https://integracao-sgpe.exemplo.test/a",
    ] {
        assert_eq!(
            valid_destination(url),
            Err(ConnectionError::PublicSystem),
            "{url}"
        );
    }
    let mut signer = api();
    signer.kind = ConnectionKind::SignatureProvider;
    assert_eq!(
        signer.validate(today),
        Err(ConnectionError::ScopesNotAllowed)
    );
    signer.scopes.clear();
    signer.scope_ids.clear();
    signer.destination_url = Some("https://destino.exemplo.test/a".into());
    assert_eq!(
        signer.validate(today),
        Err(ConnectionError::DestinationNotAllowed)
    );
}

#[test]
fn notices_out_of_order_or_repeated_do_not_apply() {
    assert_eq!(apply_sequence(None, 1), Sequence::Apply);
    assert_eq!(apply_sequence(Some(3), 4), Sequence::Apply);
    assert_eq!(apply_sequence(Some(3), 3), Sequence::Stale);
    assert_eq!(apply_sequence(Some(3), 2), Sequence::Stale);
    let sha = "a".repeat(64);
    let mut notice = SignatureNotice {
        evento: "evt-1".into(),
        pedido: id(9),
        sequencia: 1,
        situacao: SignatureState::Signed,
        sha256: Some(sha),
    };
    assert_eq!(notice.validate(), Ok(()));
    notice.sha256 = None;
    assert_eq!(notice.validate(), Err(NoticeError::Format));
    notice.situacao = SignatureState::Sent;
    assert_eq!(notice.validate(), Ok(()));
    notice.sequencia = 0;
    assert_eq!(notice.validate(), Err(NoticeError::Format));
    notice.sequencia = 1;
    notice.evento = "com espaço".into();
    assert_eq!(notice.validate(), Err(NoticeError::Format));
    assert!(SignatureState::Signed.terminal() && !SignatureState::Sent.terminal());
}

#[test]
fn timeout_requires_lookup_before_repeating_the_external_effect() {
    use AttemptAction::*;
    use AttemptOutcome::*;
    let sign = OperationKind::SignatureRequest;
    assert_eq!(next_step(sign, &[]), Step::Submit);
    assert_eq!(next_step(sign, &[(Submit, Timeout)]), Step::Lookup);
    assert_eq!(next_step(sign, &[(Submit, Unavailable)]), Step::Lookup);
    assert_eq!(
        next_step(sign, &[(Submit, Timeout), (Lookup, Timeout)]),
        Step::Lookup
    );
    assert_eq!(
        next_step(sign, &[(Submit, Timeout), (Lookup, NotFound)]),
        Step::Submit
    );
    assert_eq!(
        next_step(sign, &[(Submit, Timeout), (Lookup, Found)]),
        Step::Done
    );
    assert_eq!(next_step(sign, &[(Submit, Accepted)]), Step::Done);
    assert_eq!(next_step(sign, &[(Submit, Blocked)]), Step::Done);
    let many = [
        (Submit, Timeout),
        (Lookup, Timeout),
        (Lookup, Timeout),
        (Lookup, Timeout),
        (Lookup, Timeout),
        (Lookup, Timeout),
    ];
    assert_eq!(next_step(sign, &many), Step::Done);
    let hook = OperationKind::WebhookDelivery;
    assert_eq!(next_step(hook, &[(Submit, Timeout)]), Step::Submit);
    assert_eq!(next_step(hook, &[(Submit, Blocked)]), Step::Done);
}

#[test]
fn signature_is_valid_only_for_the_signed_revision() {
    assert_eq!(signature_validity(2, 2), Validity::Current);
    let old = signature_validity(2, 3);
    assert!(!old.current());
    assert_eq!(
        old.text(),
        "Assinada na revisão 2. A revisão atual é a 3 e não tem esta assinatura."
    );
}

#[test]
fn situation_orders_revocation_expiry_and_suspension() {
    let today = day("2027-01-02");
    assert_eq!(
        situation(true, false, day("2027-02-01"), today),
        Situation::Revoked
    );
    assert_eq!(
        situation(false, true, day("2027-01-01"), today),
        Situation::Expired
    );
    assert_eq!(
        situation(false, true, day("2027-01-02"), today),
        Situation::Suspended
    );
    assert_eq!(
        situation(false, false, day("2027-01-02"), today),
        Situation::Active
    );
    assert!(export_excluded("integration_secrets").is_some());
    assert!(export_excluded("documents").is_none());
}

#[test]
fn public_system_is_refused_by_whole_word_only() {
    for text in [
        "SICOP",
        "Integração Sicop",
        "conta-sgpe",
        "sgpe01",
        "https://sicop.example.com",
    ] {
        assert!(mentions_public_system(text), "{text}");
    }
    for text in ["Sicoplast Embalagens", "sgpeixe", "conta-ficticia.01"] {
        assert!(!mentions_public_system(text), "{text}");
    }
    let today = day("2027-01-02");
    let mut input = api();
    input.label = "Sicoplast Embalagens".into();
    input.account_ref = "sicoplast.01".into();
    assert_eq!(input.validate(today), Ok(()));
}

#[test]
fn retry_waits_grow_and_calls_end_before_the_lease() {
    let waits: Vec<i64> = (1..MAX_ATTEMPTS).map(retry_delay_seconds).collect();
    assert_eq!(waits, [30, 120, 600, 1_800, 7_200]);
    assert!(waits.windows(2).all(|w| w[0] < w[1]));
    const { assert!(EXTERNAL_CALL_TIMEOUT_SECONDS * 3 <= EXTERNAL_LEASE_SECONDS) };
    assert!(AttemptOutcome::Superseded.terminal());
    assert!(!AttemptOutcome::Superseded.delivered());
    assert_eq!(
        next_step(
            OperationKind::SignatureRequest,
            &[(AttemptAction::Submit, AttemptOutcome::Superseded)]
        ),
        Step::Done
    );
}

#[test]
fn export_is_an_allow_list_without_secret_columns() {
    for column in [
        "token_hash",
        "access_code_hash",
        "secret_hash",
        "sealed_secret",
        "mfa_secret",
        "password_hash",
    ] {
        assert!(export_column_excluded(column), "{column}");
    }
    for column in ["sha256", "document_sha256", "operation_key", "name"] {
        assert!(!export_column_excluded(column), "{column}");
    }
    assert!(export_included("contract_amendments"));
    for (table, _) in EXPORT_EXCLUDED {
        assert!(!export_included(table), "{table}");
    }
    assert!(!export_included("tabela_nova_sem_conferencia"));
}
