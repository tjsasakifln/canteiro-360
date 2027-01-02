//! #60, MED04 e BR27. Implantação assistida de obras e contratos existentes.
//! O servidor lê o arquivo, confere contra a base contratual, exige aprovação
//! das diferenças por outra pessoa e aceita o lote inteiro ou nada. Aceitar
//! não envia mensagens, não cria títulos nem movimenta caixa.
use super::{
    authorized_requests::entity,
    contract_start::today,
    formal_amendments,
    measurement_workbench::contract_basis,
    projects::{
        RecordAccess, operation_id, reason, record_conflict, record_denied, repeated_conflict,
    },
    *,
};
use canteiro_contracts::{implantation::*, reliability::ReliabilityScope};
use canteiro_domain::{
    CivilDate, EntityId,
    access::AccessAction,
    decimal::Money,
    implantation::{
        BatchAction, BatchError, BatchState, ControlTotals, LineError, LineResult, ParsedFile,
        ParsedLine, Reference, RowData, RowKind, acceptance, balances, parse, simulate,
    },
    measurement_calculation::{MeasurementBasis, MeasurementResult, MeasurementTerms},
};
use canteiro_persistence::implantation::{
    BatchWrite, EventWrite, LineWrite, ResultWrite, StoredBatch, StoredLine,
};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

fn failure(e: impl std::fmt::Display) -> AuthError {
    invalid(e.to_string())
}
fn json<T: serde::Serialize>(value: &T) -> Result<String, AuthError> {
    serde_json::to_string(value).map_err(|_| AuthError::unavailable())
}
fn civil(day: time::Date) -> Result<CivilDate, AuthError> {
    CivilDate::from_naive_date(day).map_err(|_| AuthError::unavailable())
}
fn state(row: &StoredBatch) -> Result<BatchState, AuthError> {
    BatchState::parse(&row.state).ok_or_else(AuthError::unavailable)
}

/// Gestão do contrato e papel administrativo da empresa, com segundo fator.
fn may_manage(a: &RecordAccess, contract: Uuid, now: OffsetDateTime) -> bool {
    a.actor.mfa
        && a.administrator
        && a.permits(contract, AccessAction::View, now)
        && a.permits(contract, AccessAction::EditContractRecord, now)
}
/// Alçada de aprovação de medição na obra. A separação de quem carregou é
/// conferida no ato e no banco.
fn may_approve(a: &RecordAccess, s: ImplantationScope, now: OffsetDateTime) -> bool {
    a.actor.mfa
        && a.permits(s.contract.as_uuid(), AccessAction::View, now)
        && a.permits(s.work.as_uuid(), AccessAction::ApproveMeasurement, now)
}

/// Mapeamento aplicado, guardado com o lote para explicar a leitura.
fn mapping() -> serde_json::Value {
    use canteiro_domain::implantation::{COLUMNS, FORMAT};
    serde_json::json!({
        "formato": FORMAT,
        "separador": ";",
        "decimal": "vírgula, sem separador de milhar",
        "datas": "AAAA-MM-DD",
        "colunas": COLUMNS,
        "tipos": {
            "origem": "referencia=sistema anterior; descricao=responsável pela carga; fim=data de corte",
            "saldo": "referencia=código do serviço; quantidade (preço unitário) ou percentual (etapa global) acumulados; valor=acumulado informado; reajuste=reajuste acumulado informado",
            "medicao": "referencia=número; inicio e fim do período; valor informado; reajuste informado",
            "indice": "descricao=nome do índice; referencia=competência AAAA-MM; valor=índice",
            "titulo": "referencia=número; fim=vencimento; valor; situacao=liquidado ou em_aberto",
            "documento": "referencia=nome; sha256 do arquivo; descricao opcional"
        }
    })
}

fn parsed_from(lines: &[StoredLine]) -> Result<ParsedFile, AuthError> {
    Ok(ParsedFile {
        lines: lines
            .iter()
            .map(|l| {
                Ok(ParsedLine {
                    line: u32::try_from(l.line_no).map_err(|_| AuthError::unavailable())?,
                    kind: l.kind.as_deref().map(row_kind).transpose()?,
                    reference: l.reference.clone(),
                    data: l
                        .data
                        .as_deref()
                        .map(serde_json::from_str)
                        .transpose()
                        .map_err(|_| AuthError::unavailable())?,
                    error: l.error.as_ref().map(|e| LineError {
                        field: l.error_field.clone().unwrap_or_default(),
                        message: e.clone(),
                    }),
                })
            })
            .collect::<Result<_, AuthError>>()?,
    })
}

fn row_kind(value: &str) -> Result<RowKind, AuthError> {
    serde_json::from_value(serde_json::Value::String(value.to_owned()))
        .map_err(|_| AuthError::unavailable())
}
fn kind_key(kind: RowKind) -> &'static str {
    match kind {
        RowKind::Origin => "origin",
        RowKind::Balance => "balance",
        RowKind::Measurement => "measurement",
        RowKind::Index => "index",
        RowKind::Title => "title",
        RowKind::Document => "document",
    }
}
fn money(value: Option<&str>) -> Result<Option<Money>, AuthError> {
    value
        .map(|v| v.parse().map_err(|_| AuthError::unavailable()))
        .transpose()
}

fn results_of(lines: &[StoredLine]) -> Result<Vec<LineResult>, AuthError> {
    lines
        .iter()
        .map(|l| {
            let error = match (&l.error, &l.result_error) {
                (Some(e), _) => Some(LineError {
                    field: l.error_field.clone().unwrap_or_default(),
                    message: e.clone(),
                }),
                (None, Some(e)) => Some(LineError {
                    field: l.result_field.clone().unwrap_or_default(),
                    message: e.clone(),
                }),
                _ => None,
            };
            Ok(LineResult {
                line: u32::try_from(l.line_no).map_err(|_| AuthError::unavailable())?,
                calculated: money(l.calculated.as_deref())?,
                difference: money(l.difference.as_deref())?,
                error,
                note: l.note.clone(),
            })
        })
        .collect()
}

fn approved(lines: &[StoredLine]) -> BTreeSet<u32> {
    lines
        .iter()
        .filter(|l| l.approved_by.is_some())
        .filter_map(|l| u32::try_from(l.line_no).ok())
        .collect()
}

/// Base contratual vigente hoje, sem a implantação.
async fn basis(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    s: ImplantationScope,
) -> Result<MeasurementBasis, AuthError> {
    let acts = formal_amendments::amendments(tx, tenant, s.contract.as_uuid()).await?;
    let day = today(tx.now().await?)?;
    Ok(
        contract_basis(tx, tenant, s.contract.as_uuid(), s.work, &acts, day)
            .await?
            .0,
    )
}

/// MED04. Posição de abertura da implantação aceita, usada como acumulado
/// anterior da primeira medição nova. Nenhuma medição é fabricada.
pub(super) async fn opening(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
    work: Uuid,
    basis: &MeasurementBasis,
) -> Result<Option<MeasurementResult>, AuthError> {
    let Some(batch) = tx.implantation_accepted(tenant, contract, work).await? else {
        return Ok(None);
    };
    if batch.contract_version != basis.reference.contract_version
        || batch.global_plan_version != basis.reference.global_plan_version
    {
        return Err(invalid(
            "A base do contrato mudou depois da implantação aceita e o saldo do sistema anterior não serve mais de acumulado anterior. Se a obra ainda não tem medição, reverta a implantação e carregue o arquivo de novo.",
        ));
    }
    let lines = tx.implantation_lines(tenant, batch.id).await?;
    let file = parsed_from(&lines)?;
    basis
        .opening_position(&balances(&file))
        .map(Some)
        .map_err(failure)
}

/// MED04. Totais financeiros de abertura para a primeira consolidação:
/// base e reajuste informados e aprovados no lote aceito.
pub(super) async fn opening_totals(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
    work: Uuid,
) -> Result<Option<canteiro_domain::measurement_finalization::FinalTotals>, AuthError> {
    let Some(batch) = tx.implantation_accepted(tenant, contract, work).await? else {
        return Ok(None);
    };
    let lines = tx.implantation_lines(tenant, batch.id).await?;
    let (base, adjustment) =
        canteiro_domain::implantation::opening_amounts(&parsed_from(&lines)?).map_err(failure)?;
    let accumulated = Money::new(
        base.value()
            .checked_add(adjustment.value())
            .map_err(failure)?,
    )
    .map_err(failure)?;
    Ok(Some(
        canteiro_domain::measurement_finalization::FinalTotals {
            base,
            adjustment,
            period: accumulated,
            previous_accumulated: super::access::zero(),
            accumulated,
            remaining: super::access::zero(),
        },
    ))
}

/// Obra em implantação não recebe novos atos; depois do aceite, a medição
/// nova começa depois da data de corte. O banco repete esta regra.
pub(super) async fn act_guard(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
    work: Option<Uuid>,
    starts_on: Option<time::Date>,
) -> Result<(), AuthError> {
    if tx.implantation_open(tenant, contract, work).await? {
        return Err(invalid(
            "Esta obra está em implantação. Aceite ou descarte o lote de implantação antes de registrar novos atos.",
        ));
    }
    if let (Some(work), Some(starts_on)) = (work, starts_on)
        && let Some(cut) = tx.implantation_cutoff(tenant, contract, work).await?
        && starts_on <= cut
    {
        return Err(invalid(format!(
            "A medição nova precisa começar depois da data de corte da implantação, em {}.",
            format_args!(
                "{:02}/{:02}/{}",
                cut.day(),
                u8::from(cut.month()),
                cut.year()
            )
        )));
    }
    Ok(())
}

/// Pedidos, aditivos e pré-aditivos esperam o fim da conferência do lote,
/// com a mesma regra do banco e uma explicação do ato recusado.
pub(super) async fn act_guard_for(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
    work: Option<Uuid>,
    what: &str,
) -> Result<(), AuthError> {
    if tx.implantation_open(tenant, contract, work).await? {
        return Err(invalid(format!(
            "{} Aceite ou descarte o lote em Implantação de obra existente antes de registrar {what}.",
            if work.is_some() {
                "Esta obra está em implantação."
            } else {
                "Este contrato tem obra em implantação."
            }
        )));
    }
    Ok(())
}

/// Decomposição presa por lote em conferência ou aceito, também depois da
/// primeira medição (opção restritiva da decisão 0002). `proposed` é a
/// decomposição do cronograma a aprovar; sem ela, qualquer nova decomposição.
/// A mensagem oferece só a saída que existe no estado de cada lote.
pub(super) async fn plan_guard(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
    proposed: Option<Option<i64>>,
) -> Result<(), AuthError> {
    let bound: Vec<_> = tx
        .implantation_plan_bindings(tenant, contract)
        .await?
        .into_iter()
        .filter(|(plan, ..)| proposed.is_none_or(|p| *plan != p))
        .collect();
    if bound.is_empty() {
        return Ok(());
    }
    let conferring = bound.iter().any(|(_, state, _)| state != "accepted");
    let revertible = bound.iter().any(|(_, _, revertible)| *revertible);
    let used = bound
        .iter()
        .any(|(_, state, revertible)| state == "accepted" && !revertible);
    let subject = if proposed.is_none() {
        "A decomposição está presa a uma implantação de obra: os saldos do sistema anterior foram conferidos com estas etapas."
    } else {
        "Este cronograma usa outra decomposição que a da implantação de obra: os saldos do sistema anterior foram conferidos com as etapas atuais."
    };
    if used {
        return Err(invalid(format!(
            "{subject} A implantação aceita já foi usada por medição, título financeiro, pedido ou aditivo e não pode mais ser revertida. Preserve a referência e use um suplemento formal para futuras alterações."
        )));
    }
    let way = match (conferring, revertible) {
        (true, true) => "descarte o lote em conferência ou reverta a implantação aceita",
        (true, false) => "descarte o lote em conferência",
        _ => "reverta a implantação aceita",
    };
    Err(invalid(format!(
        "{subject} Para mudar as etapas, {way} em Implantação de obra existente e carregue o arquivo de novo."
    )))
}

/// Cronograma aprovado com vigência futura que troca a decomposição: o saldo
/// conferido deixaria de servir nessa data. A mensagem diz até quando esperar,
/// o que fazer nessa data e que medir antes disso torna a implantação
/// impossível (decisão 0002, pendente de confirmação). O banco repete a regra.
async fn upcoming_guard(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
    plan: Option<i64>,
    accept: bool,
) -> Result<(), AuthError> {
    let today = today(tx.now().await?)?.as_naive_date();
    if let Some(on) = tx
        .implantation_upcoming_plan_change(tenant, contract, plan, today)
        .await?
    {
        return Err(invalid(upcoming_message(on, accept)));
    }
    Ok(())
}

fn upcoming_message(on: time::Date, accept: bool) -> String {
    let on = format!("{:02}/{:02}/{}", on.day(), u8::from(on.month()), on.year());
    let way = if accept {
        format!(
            "O saldo deste lote foi conferido com etapas que deixam de valer nessa data, por isso ele não pode ser aceito. Descarte o lote e, a partir de {on}, carregue o arquivo conferido com as etapas novas."
        )
    } else {
        format!(
            "O saldo do sistema anterior seria conferido com etapas que deixam de valer nessa data, por isso a implantação não pode ser carregada antes dela. A partir de {on}, carregue o arquivo conferido com as etapas novas."
        )
    };
    format!(
        "Este contrato tem cronograma aprovado que troca a decomposição em {on}. {way} Até lá, não registre medição nesta obra: qualquer medição registrada, mesmo um rascunho depois descartado, torna a implantação impossível."
    )
}

/// MED04. Resumo do saldo aceito para as telas que mostram o acumulado.
pub(super) async fn accepted_summary(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
    work: Uuid,
) -> Result<Option<(CivilDate, String, Money, Money)>, AuthError> {
    let Some(batch) = tx.implantation_accepted(tenant, contract, work).await? else {
        return Ok(None);
    };
    let (Some(cutoff), Some(source)) = (batch.cutoff, batch.source_system.clone()) else {
        return Err(AuthError::unavailable());
    };
    let lines = tx.implantation_lines(tenant, batch.id).await?;
    let (base, adjustment) =
        canteiro_domain::implantation::opening_amounts(&parsed_from(&lines)?).map_err(failure)?;
    Ok(Some((civil(cutoff)?, source, base, adjustment)))
}

/// MED04. Posição de abertura com a base vigente hoje, para consumidores do
/// acumulado fora da medição (pré-aditivo e reprogramação).
pub(super) async fn opening_now(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
    work: Uuid,
) -> Result<Option<MeasurementResult>, AuthError> {
    if tx
        .implantation_accepted(tenant, contract, work)
        .await?
        .is_none()
    {
        return Ok(None);
    }
    let s = ImplantationScope {
        contract: entity(contract)?,
        work: entity(work)?,
    };
    let reference = basis(tx, tenant, s).await?;
    opening(tx, tenant, contract, work, &reference).await
}

async fn scope_label(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    s: ImplantationScope,
    now: OffsetDateTime,
) -> Result<(String, CivilDate), AuthError> {
    let contract = s.contract.as_uuid();
    if !a.permits(contract, AccessAction::View, now) {
        return Err(record_denied());
    }
    let row = tx
        .implantation_works(a.tenant, &[contract])
        .await?
        .into_iter()
        .find(|w| w.work_id == s.work.as_uuid())
        .ok_or_else(record_denied)?;
    Ok((row.label, civil(row.starts_on)?))
}

fn receipt(row: &StoredBatch, repeated: bool) -> Result<ImplantationReceipt, AuthError> {
    Ok(ImplantationReceipt {
        batch: entity(row.id)?,
        version: row.version,
        state: state(row)?,
        repeated,
    })
}

impl AuthService {
    #[allow(clippy::too_many_lines)]
    pub async fn implantation_execute(
        &self,
        token: &str,
        command: ImplantationCommand,
    ) -> Result<ImplantationReceipt, AuthError> {
        self.limit("implantation", token, 30, 60).await?;
        let operation = operation_id(&command.operation_key)?;
        let why = reason(&command.reason)?.to_owned();
        let fingerprint = crypto::hash("implantation-v1", &json(&command)?);
        let (mut tx, a) = self.record_access(token, Some(&command.context)).await?;
        let a = a.ok_or_else(record_denied)?;
        let s = command.scope;
        let now = tx.now().await?;
        let (_, started_on) = scope_label(&mut tx, &a, s, now).await?;
        let manage = may_manage(&a, s.contract.as_uuid(), now);
        let approve = may_approve(&a, s, now);
        if !manage && !approve {
            return Err(record_denied());
        }
        // Mesma fila das medições desta obra. Aceites simultâneos esperam.
        tx.measurement_chain_lock(a.tenant, s.contract.as_uuid(), s.work.as_uuid())
            .await?;
        // Aceite e reversão esperam pedidos, aditivos, planos e títulos do
        // contrato em curso, e os novos esperam por eles.
        if matches!(
            command.change,
            ImplantationChange::Accept { .. } | ImplantationChange::Revert { .. }
        ) {
            tx.contract_closure_lock(a.tenant, s.contract.as_uuid())
                .await?;
        }
        let (contract, work) = (s.contract.as_uuid(), s.work.as_uuid());
        let result = match &command.change {
            ImplantationChange::Load { content } => {
                if let Some(row) = tx
                    .implantation_batch_by_operation(a.tenant, operation)
                    .await?
                {
                    if row.actor_id != a.actor.id || row.fingerprint != fingerprint {
                        return Err(repeated_conflict());
                    }
                    let out = receipt(&row, true)?;
                    tx.commit().await?;
                    return Ok(out);
                }
                if !manage {
                    return Err(record_denied());
                }
                // O lote guarda o arquivo de origem byte a byte. A leitura e a
                // identificação (SHA-256) usam o texto com CRLF trocado por LF:
                // o mesmo conteúdo colado ou enviado tem a mesma identificação.
                let original = content.as_str();
                if original.len() > canteiro_domain::implantation::MAX_BYTES {
                    return Err(failure(canteiro_domain::implantation::FileError::TooLarge));
                }
                let normalized = original.replace("\r\n", "\n");
                let file = parse(normalized.as_bytes()).map_err(failure)?;
                let sha256 = format!("{:x}", Sha256::digest(normalized.as_bytes()));
                // Reenviar a mesma carga devolve o lote vivo já registrado. Lote
                // descartado ou revertido não impede carregar o arquivo de novo.
                if let Some(row) = tx
                    .implantation_batch_by_hash(a.tenant, contract, work, &sha256)
                    .await?
                {
                    let out = receipt(&row, true)?;
                    tx.commit().await?;
                    return Ok(out);
                }
                if command.expected_version != 0 {
                    return Err(record_conflict());
                }
                if tx
                    .implantation_has_measurements(a.tenant, contract, work)
                    .await?
                {
                    return Err(invalid(
                        "Esta obra já tem medição registrada no Canteiro 360. A implantação só vale antes da primeira medição.",
                    ));
                }
                if let Some(other) = tx
                    .implantation_batches(a.tenant, contract, work)
                    .await?
                    .into_iter()
                    .find(|b| matches!(b.state.as_str(), "loaded" | "simulated" | "accepted"))
                {
                    return Err(invalid(format!(
                        "Esta obra já tem um lote de implantação {}. Conclua ou reverta esse lote antes de carregar outro.",
                        if other.state == "accepted" {
                            "aceito"
                        } else {
                            "em conferência"
                        }
                    )));
                }
                let reference = basis(&mut tx, a.tenant, s).await?;
                upcoming_guard(
                    &mut tx,
                    a.tenant,
                    contract,
                    reference.reference.global_plan_version,
                    false,
                )
                .await?;
                let origin = file.origin();
                let id = Uuid::new_v4();
                let mapping = mapping().to_string();
                let lines = file
                    .lines
                    .iter()
                    .map(|l| {
                        Ok(LineWrite {
                            line_no: i32::try_from(l.line).map_err(|_| AuthError::unavailable())?,
                            kind: l.kind.map(kind_key),
                            reference: l.reference.as_str(),
                            data: l.data.as_ref().map(json).transpose()?,
                            error: l
                                .error
                                .as_ref()
                                .map(|e| (e.field.as_str(), e.message.as_str())),
                        })
                    })
                    .collect::<Result<Vec<_>, AuthError>>()?;
                self.locked(&mut tx, token).await?;
                tx.implantation_insert(
                    &BatchWrite {
                        tenant: a.tenant,
                        id,
                        contract,
                        work,
                        format: canteiro_domain::implantation::FORMAT,
                        sha256: &sha256,
                        origin: origin.map(|(sys, who, cut)| (sys, who, cut.as_naive_date())),
                        contract_version: reference.reference.contract_version,
                        global_plan_version: reference.reference.global_plan_version,
                        mapping: &mapping,
                        content: original,
                        actor: a.actor.id,
                        operation,
                        fingerprint: &fingerprint,
                    },
                    &lines,
                )
                .await?;
                let rejected = file.lines.iter().filter(|l| l.error.is_some()).count();
                tx.implantation_event_insert(&EventWrite {
                    tenant: a.tenant,
                    batch: id,
                    version: 1,
                    state: BatchState::Loaded.key(),
                    action: "load",
                    actor: a.actor.id,
                    reason: &why,
                    operation,
                    fingerprint: &fingerprint,
                    payload: &json(&serde_json::json!({"linhas": file.lines.len(), "recusadas": rejected, "sha256": sha256}))?,
                })
                .await?;
                tx.org_audit(
                    a.tenant,
                    a.actor.id,
                    "implantacao_carga",
                    Some(contract),
                    &format!(
                        "Lote de implantação carregado com {} linhas, {} recusadas na leitura. Nenhum saldo vale antes do aceite.",
                        file.lines.len(),
                        rejected
                    ),
                )
                .await?;
                (id, 1, BatchState::Loaded)
            }
            ImplantationChange::ApproveDifference { batch, line } => {
                if let Some(done) = tx
                    .implantation_approval_by_operation(a.tenant, operation)
                    .await?
                {
                    if done.actor_id != a.actor.id
                        || done.fingerprint != fingerprint
                        || done.batch_id != batch.as_uuid()
                    {
                        return Err(repeated_conflict());
                    }
                    let row = self.batch_in(&mut tx, a.tenant, s, *batch).await?;
                    let out = receipt(&row, true)?;
                    tx.commit().await?;
                    return Ok(out);
                }
                if !approve {
                    return Err(record_denied());
                }
                let row = self.batch_in(&mut tx, a.tenant, s, *batch).await?;
                if row.version != command.expected_version {
                    return Err(record_conflict());
                }
                state(&row)?
                    .next(BatchAction::ApproveDifference)
                    .map_err(failure)?;
                if row.actor_id == a.actor.id {
                    return Err(failure(BatchError::SameActor));
                }
                if why.chars().count() < 10 {
                    return Err(invalid(
                        "Explique a diferença com pelo menos 10 caracteres, por exemplo a regra de truncagem do sistema anterior.",
                    ));
                }
                let lines = tx.implantation_lines(a.tenant, row.id).await?;
                let target = lines
                    .iter()
                    .find(|l| u32::try_from(l.line_no).ok() == Some(*line))
                    .filter(|l| {
                        l.error.is_none()
                            && l.result_error.is_none()
                            && l.approved_by.is_none()
                            && l.difference.as_deref().is_some_and(|d| {
                                d.parse::<Money>().is_ok_and(|m| !m.value().is_zero())
                            })
                    })
                    .ok_or_else(|| failure(BatchError::NotDivergent))?;
                let difference = target.difference.clone().unwrap_or_default();
                self.locked(&mut tx, token).await?;
                tx.implantation_approval_insert(
                    a.tenant,
                    row.id,
                    target.line_no,
                    &difference,
                    a.actor.id,
                    &why,
                    operation,
                    &fingerprint,
                )
                .await?;
                let version = row.version + 1;
                tx.implantation_event_insert(&EventWrite {
                    tenant: a.tenant,
                    batch: row.id,
                    version,
                    state: BatchState::Simulated.key(),
                    action: BatchAction::ApproveDifference.key(),
                    actor: a.actor.id,
                    reason: &why,
                    operation: Uuid::new_v4(),
                    fingerprint: &fingerprint,
                    payload: &json(&serde_json::json!({"linha": line, "diferenca": difference}))?,
                })
                .await?;
                tx.org_audit(
                    a.tenant,
                    a.actor.id,
                    "implantacao_diferenca",
                    Some(contract),
                    &format!(
                        "Diferença de {difference} aprovada na linha {line}. O valor informado no sistema anterior fica preservado."
                    ),
                )
                .await?;
                (row.id, version, BatchState::Simulated)
            }
            ImplantationChange::Simulate { batch }
            | ImplantationChange::Accept { batch }
            | ImplantationChange::Revert { batch }
            | ImplantationChange::Discard { batch } => {
                let action = match command.change {
                    ImplantationChange::Simulate { .. } => BatchAction::Simulate,
                    ImplantationChange::Accept { .. } => BatchAction::Accept,
                    ImplantationChange::Revert { .. } => BatchAction::Revert,
                    _ => BatchAction::Discard,
                };
                if let Some((done_batch, event)) = tx
                    .implantation_event_by_operation(a.tenant, operation)
                    .await?
                {
                    if event.actor_id != a.actor.id
                        || event.fingerprint != fingerprint
                        || done_batch != batch.as_uuid()
                    {
                        return Err(repeated_conflict());
                    }
                    let row = self.batch_in(&mut tx, a.tenant, s, *batch).await?;
                    let out = receipt(&row, true)?;
                    tx.commit().await?;
                    return Ok(out);
                }
                if !manage {
                    return Err(record_denied());
                }
                let row = self.batch_in(&mut tx, a.tenant, s, *batch).await?;
                if row.version != command.expected_version {
                    return Err(record_conflict());
                }
                let next = state(&row)?.next(action).map_err(failure)?;
                let lines = tx.implantation_lines(a.tenant, row.id).await?;
                let mut payload = serde_json::json!({});
                match action {
                    BatchAction::Simulate => {
                        let reference = basis(&mut tx, a.tenant, s).await?;
                        if reference.reference.contract_version != row.contract_version
                            || reference.reference.global_plan_version != row.global_plan_version
                        {
                            return Err(invalid(
                                "A base do contrato mudou depois da carga. Descarte este lote e carregue o arquivo de novo.",
                            ));
                        }
                        let stored = tx
                            .implantation_stored_documents(a.tenant, contract, work)
                            .await?
                            .into_iter()
                            .collect::<BTreeSet<_>>();
                        let file = parsed_from(&lines)?;
                        let simulation = simulate(
                            &file,
                            &Reference {
                                basis: &reference,
                                started_on,
                                today: today(now)?,
                                stored_documents: &stored,
                            },
                        );
                        let results = simulation
                            .results
                            .iter()
                            .map(|r| ResultWrite {
                                line_no: i32::try_from(r.line).unwrap_or(i32::MAX),
                                calculated: r.calculated.map(|m| m.to_string()),
                                difference: r.difference.map(|m| m.to_string()),
                                error: r
                                    .error
                                    .as_ref()
                                    .map(|e| (e.field.as_str(), e.message.as_str())),
                                note: r.note.as_deref(),
                            })
                            .collect::<Vec<_>>();
                        self.locked(&mut tx, token).await?;
                        tx.implantation_results_insert(a.tenant, row.id, a.actor.id, &results)
                            .await?;
                        payload = serde_json::to_value(&simulation.totals)
                            .map_err(|_| AuthError::unavailable())?;
                    }
                    BatchAction::Accept => {
                        acceptance(&results_of(&lines)?, &approved(&lines)).map_err(failure)?;
                        if tx
                            .implantation_has_measurements(a.tenant, contract, work)
                            .await?
                        {
                            return Err(invalid(
                                "Esta obra já tem medição registrada no Canteiro 360. A implantação só vale antes da primeira medição.",
                            ));
                        }
                        // O saldo aceito precisa servir de anterior para a base atual.
                        let reference = basis(&mut tx, a.tenant, s).await?;
                        if reference.reference.contract_version != row.contract_version
                            || reference.reference.global_plan_version != row.global_plan_version
                        {
                            return Err(invalid(
                                "A base do contrato mudou depois da carga. Descarte este lote e carregue o arquivo de novo.",
                            ));
                        }
                        upcoming_guard(&mut tx, a.tenant, contract, row.global_plan_version, true)
                            .await?;
                        reference
                            .opening_position(&balances(&parsed_from(&lines)?))
                            .map_err(failure)?;
                        self.locked(&mut tx, token).await?;
                    }
                    BatchAction::Revert => {
                        if tx
                            .implantation_has_measurements(a.tenant, contract, work)
                            .await?
                        {
                            return Err(invalid(
                                "Esta obra já tem medição registrada no Canteiro 360, ainda que em rascunho ou descartada. A implantação não pode mais ser revertida. Corrija por lançamento próprio.",
                            ));
                        }
                        let (titles, requests, amendments) =
                            tx.implantation_posterior_acts(a.tenant, row.id).await?;
                        let used = [
                            (titles, "título financeiro"),
                            (requests, "pedido de autorização"),
                            (amendments, "aditivo"),
                        ]
                        .into_iter()
                        .filter_map(|(found, label)| found.then_some(label))
                        .collect::<Vec<_>>();
                        if !used.is_empty() {
                            return Err(invalid(format!(
                                "Depois do aceite, o contrato recebeu {}. A implantação não pode mais ser revertida. Corrija por lançamento próprio.",
                                used.join(", ")
                            )));
                        }
                        self.locked(&mut tx, token).await?;
                    }
                    _ => {
                        self.locked(&mut tx, token).await?;
                    }
                }
                let version = row.version + 1;
                tx.implantation_event_insert(&EventWrite {
                    tenant: a.tenant,
                    batch: row.id,
                    version,
                    state: next.key(),
                    action: action.key(),
                    actor: a.actor.id,
                    reason: &why,
                    operation,
                    fingerprint: &fingerprint,
                    payload: &json(&payload)?,
                })
                .await?;
                let detail = match action {
                    BatchAction::Simulate => "Lote conferido contra a base do contrato. Nenhum saldo vale antes do aceite.".to_owned(),
                    BatchAction::Accept => "Implantação aceita. Os saldos informados passam a ser o acumulado anterior da primeira medição nova. Nenhuma mensagem, cobrança ou movimento financeiro foi criado.".to_owned(),
                    BatchAction::Revert => "Implantação revertida. Os saldos deixam de valer; o lote e seu histórico permanecem.".to_owned(),
                    _ => "Lote de implantação descartado. O arquivo e as recusas permanecem para consulta.".to_owned(),
                };
                tx.org_audit(
                    a.tenant,
                    a.actor.id,
                    match action {
                        BatchAction::Simulate => "implantacao_conferencia",
                        BatchAction::Accept => "implantacao_aceite",
                        BatchAction::Revert => "implantacao_reversao",
                        _ => "implantacao_descarte",
                    },
                    Some(contract),
                    &detail,
                )
                .await?;
                (row.id, version, next)
            }
        };
        tx.commit().await?;
        Ok(ImplantationReceipt {
            batch: entity(result.0)?,
            version: result.1,
            state: result.2,
            repeated: false,
        })
    }

    /// Lote desta obra. Outro identificador recebe a mesma recusa de acesso.
    async fn batch_in(
        &self,
        tx: &mut AuthTransaction,
        tenant: Uuid,
        s: ImplantationScope,
        batch: EntityId,
    ) -> Result<StoredBatch, AuthError> {
        tx.implantation_batch(tenant, batch.as_uuid())
            .await?
            .filter(|b| b.contract_id == s.contract.as_uuid() && b.work_id == s.work.as_uuid())
            .ok_or_else(record_denied)
    }

    pub async fn implantation_page(
        &self,
        token: &str,
        context: Option<&ReliabilityScope>,
        selected: Option<ImplantationScope>,
        batch: Option<EntityId>,
    ) -> Result<ImplantationPage, AuthError> {
        self.limit("implantation-page", token, 120, 60).await?;
        let (mut tx, access) = self.record_access(token, context).await?;
        let mut page = ImplantationPage {
            context: None,
            csrf: self.csrf(token),
            organization: String::new(),
            works: vec![],
            detail: None,
        };
        let Some(a) = access else {
            if selected.is_some() {
                return Err(record_denied());
            }
            tx.commit().await?;
            return Ok(page);
        };
        let now = tx.now().await?;
        page.context = Some(a.context.clone());
        page.organization.clone_from(&a.organization_name);
        let contracts = a
            .snapshot
            .scopes
            .iter()
            .filter(|sc| sc.kind == "contract" && a.permits(sc.id, AccessAction::View, now))
            .map(|sc| sc.id)
            .collect::<Vec<_>>();
        for w in tx.implantation_works(a.tenant, &contracts).await? {
            let scope = ImplantationScope {
                contract: entity(w.contract_id)?,
                work: entity(w.work_id)?,
            };
            if may_manage(&a, w.contract_id, now) || may_approve(&a, scope, now) {
                page.works.push((scope, w.label));
            }
        }
        if let Some(s) = selected {
            let label = page
                .works
                .iter()
                .find(|(w, _)| *w == s)
                .map(|(_, l)| l.clone())
                .ok_or_else(record_denied)?;
            page.detail = Some(self.detail(&mut tx, &a, s, label, batch, now).await?);
        } else if batch.is_some() {
            return Err(record_denied());
        }
        tx.commit().await?;
        Ok(page)
    }

    async fn detail(
        &self,
        tx: &mut AuthTransaction,
        a: &RecordAccess,
        s: ImplantationScope,
        label: String,
        batch: Option<EntityId>,
        now: OffsetDateTime,
    ) -> Result<ImplantationDetail, AuthError> {
        let (contract, work) = (s.contract.as_uuid(), s.work.as_uuid());
        let (_, started_on) = scope_label(tx, a, s, now).await?;
        let manage = may_manage(a, contract, now);
        let approve = may_approve(a, s, now);
        let mut rows = tx.implantation_batches(a.tenant, contract, work).await?;
        let older = rows.len() > 50;
        rows.truncate(50);
        let in_implantation = rows
            .iter()
            .any(|b| matches!(b.state.as_str(), "loaded" | "simulated"));
        let measured = tx
            .implantation_has_measurements(a.tenant, contract, work)
            .await?;
        let load_blocked = if measured {
            Some("Esta obra já tem medição registrada no Canteiro 360. A implantação só vale antes da primeira medição.".to_owned())
        } else if rows
            .iter()
            .any(|b| matches!(b.state.as_str(), "loaded" | "simulated" | "accepted"))
        {
            Some("Esta obra já tem um lote em conferência ou aceito. Conclua, descarte ou reverta esse lote antes de carregar outro.".to_owned())
        } else if !manage {
            Some("A carga cabe a quem administra a empresa e gere este contrato.".to_owned())
        } else {
            None
        };
        let services = match basis(tx, a.tenant, s).await {
            Ok(b) => b
                .for_display()
                .map_err(failure)?
                .lines
                .iter()
                .map(|l| {
                    let (mode, unit, contracted) = match &l.terms {
                        MeasurementTerms::Unit {
                            contracted, unit, ..
                        } => (
                            "quantidade",
                            unit.symbol().to_owned(),
                            contracted.to_string(),
                        ),
                        MeasurementTerms::Global { .. } => {
                            ("percentual", "%".to_owned(), "100".to_owned())
                        }
                        MeasurementTerms::Incidence { .. } => {
                            ("incidência", String::new(), String::new())
                        }
                    };
                    Ok(ImplantationServiceLine {
                        id: l.id.clone(),
                        label: format!("{} · {}", l.group, l.label),
                        mode: mode.to_owned(),
                        unit,
                        contracted,
                        limit: b
                            .line_limit(&l.id)
                            .unwrap_or_else(|_| super::access::zero()),
                    })
                })
                .collect::<Result<Vec<_>, AuthError>>()?,
            Err(_) => vec![],
        };
        let chosen = batch
            .map(|b| b.as_uuid())
            .or_else(|| rows.first().map(|b| b.id));
        let batch_view = match chosen {
            Some(id) => {
                // Lote mais antigo que a lista continua acessível pelo endereço.
                let row = match rows.iter().find(|b| b.id == id).cloned() {
                    Some(row) => row,
                    None => self.batch_in(tx, a.tenant, s, entity(id)?).await?,
                };
                Some(self.batch_view(tx, a, &row, manage, approve).await?)
            }
            None => None,
        };
        Ok(ImplantationDetail {
            scope: s,
            label,
            started_on,
            services,
            batches: rows
                .iter()
                .map(|b| {
                    Ok(ImplantationSummary {
                        id: entity(b.id)?,
                        state: state(b)?,
                        sha256: b.sha256.clone(),
                        recorded_at: b.recorded_at.to_rfc3339(),
                    })
                })
                .collect::<Result<_, AuthError>>()?,
            batch: batch_view,
            older_batches: older,
            in_implantation,
            may_manage: manage,
            may_approve: approve,
            load_blocked,
        })
    }

    async fn batch_view(
        &self,
        tx: &mut AuthTransaction,
        a: &RecordAccess,
        row: &StoredBatch,
        manage: bool,
        approve: bool,
    ) -> Result<ImplantationBatchView, AuthError> {
        let current = state(row)?;
        let lines = tx.implantation_lines(a.tenant, row.id).await?;
        let events = tx.implantation_events(a.tenant, row.id).await?;
        let totals: Option<ControlTotals> = events
            .iter()
            .rev()
            .find(|e| e.action == "simulate")
            .map(|e| serde_json::from_str(&e.payload).map_err(|_| AuthError::unavailable()))
            .transpose()?;
        let results = results_of(&lines)?;
        let approvals = approved(&lines);
        let mut actions = Vec::new();
        let mut blocked = None;
        match current {
            BatchState::Loaded if manage => {
                actions.extend([BatchAction::Simulate, BatchAction::Discard]);
            }
            BatchState::Simulated => {
                if manage {
                    match acceptance(&results, &approvals) {
                        Ok(()) => actions.push(BatchAction::Accept),
                        Err(e) => blocked = Some(e.to_string()),
                    }
                    actions.push(BatchAction::Discard);
                }
                if approve
                    && row.actor_id != a.actor.id
                    && results
                        .iter()
                        .any(|r| r.divergent() && !approvals.contains(&r.line))
                {
                    actions.push(BatchAction::ApproveDifference);
                } else if approve && row.actor_id == a.actor.id && blocked.is_none() {
                    blocked = Some(BatchError::SameActor.to_string());
                }
            }
            BatchState::Accepted if manage => actions.push(BatchAction::Revert),
            _ => {}
        }
        Ok(ImplantationBatchView {
            id: entity(row.id)?,
            version: row.version,
            state: current,
            format: row.format.clone(),
            sha256: row.sha256.clone(),
            source_system: row.source_system.clone(),
            responsible: row.responsible.clone(),
            cutoff: row.cutoff.map(civil).transpose()?,
            author: row.author.clone(),
            recorded_at: row.recorded_at.to_rfc3339(),
            totals,
            lines: lines
                .iter()
                .zip(&results)
                .map(|(l, r)| {
                    Ok(ImplantationLine {
                        line: r.line,
                        kind: l.kind.as_deref().map(row_kind).transpose()?,
                        reference: l.reference.clone(),
                        data: l
                            .data
                            .as_deref()
                            .map(serde_json::from_str::<RowData>)
                            .transpose()
                            .map_err(|_| AuthError::unavailable())?,
                        calculated: r.calculated,
                        difference: r.difference,
                        error_field: r.error.as_ref().map(|e| e.field.clone()),
                        error: r.error.as_ref().map(|e| e.message.clone()),
                        note: r.note.clone(),
                        approved_by: l.approved_by.clone(),
                        approval_reason: l.approval_reason.clone(),
                    })
                })
                .collect::<Result<_, AuthError>>()?,
            events: events
                .iter()
                .map(|e| ImplantationEvent {
                    version: e.version,
                    action: e.action.clone(),
                    label: event_label(&e.action).to_owned(),
                    author: e.author.clone(),
                    reason: e.reason.clone(),
                    recorded_at: e.recorded_at.to_rfc3339(),
                })
                .collect(),
            actions,
            blocked,
        })
    }

    /// BR27. Exportação de controle com identificadores para reconstruir as
    /// relações fora da tela: lote, contrato, obra, linha e serviço.
    pub async fn implantation_export(
        &self,
        token: &str,
        s: ImplantationScope,
        batch: EntityId,
    ) -> Result<String, AuthError> {
        self.limit("implantation-export", token, 30, 60).await?;
        let page = self
            .implantation_page(token, None, Some(s), Some(batch))
            .await?;
        let detail = page.detail.ok_or_else(record_denied)?;
        let view = detail.batch.ok_or_else(record_denied)?;
        if view.id != batch {
            return Err(record_denied());
        }
        Ok(export_csv(&detail.scope, &detail.label, &view))
    }
}

pub(super) fn event_label(action: &str) -> &'static str {
    match action {
        "load" => "Implantação carregada",
        "simulate" => BatchAction::Simulate.label(),
        "approve_difference" => BatchAction::ApproveDifference.label(),
        "accept" => BatchAction::Accept.label(),
        "revert" => BatchAction::Revert.label(),
        _ => BatchAction::Discard.label(),
    }
}

/// Número decimal simples, como os valores do lote: sinal opcional, dígitos
/// e no máximo um separador decimal.
fn plain_number(value: &str) -> bool {
    let digits = value.strip_prefix(['-', '+']).unwrap_or(value);
    let mut parts = digits.splitn(2, ['.', ',']);
    let whole = parts.next().unwrap_or_default();
    let fraction = parts.next();
    !whole.is_empty()
        && whole.bytes().all(|b| b.is_ascii_digit())
        && fraction.is_none_or(|f| !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()))
}

fn cell(value: &str) -> String {
    // Aspas sempre; fórmula de planilha neutralizada com apóstrofo, inclusive
    // quando começa por tabulação ou retorno de carro.
    let value = if value.starts_with(['=', '+', '-', '@', '\t', '\r']) && !plain_number(value) {
        format!("'{value}")
    } else {
        value.to_owned()
    };
    format!("\"{}\"", value.replace('"', "\"\""))
}

fn export_csv(scope: &ImplantationScope, label: &str, v: &ImplantationBatchView) -> String {
    let mut out = String::from("\u{feff}");
    let mut row = |cells: &[&str]| {
        out.push_str(&cells.iter().map(|c| cell(c)).collect::<Vec<_>>().join(";"));
        out.push_str("\r\n");
    };
    row(&["secao", "campo", "valor"]);
    let cutoff = v.cutoff.map(|c| c.to_string()).unwrap_or_default();
    for (name, value) in [
        ("lote", v.id.to_string()),
        ("contrato", scope.contract.to_string()),
        ("obra", scope.work.to_string()),
        ("obra_nome", label.to_owned()),
        ("formato", v.format.clone()),
        ("sha256_arquivo", v.sha256.clone()),
        (
            "sistema_anterior",
            v.source_system.clone().unwrap_or_default(),
        ),
        ("responsavel", v.responsible.clone().unwrap_or_default()),
        ("data_corte", cutoff),
        ("situacao", v.state.key().to_owned()),
        ("versao", v.version.to_string()),
    ] {
        row(&["lote", name, &value]);
    }
    if let Some(t) = &v.totals {
        for (name, value) in [
            ("linhas", t.lines.to_string()),
            ("saldos", t.balances.to_string()),
            ("saldo_informado", t.balances_informed.to_string()),
            ("saldo_calculado", t.balances_calculated.to_string()),
            ("saldo_diferenca", t.balances_difference.to_string()),
            ("reajuste_informado", t.adjustment_informed.to_string()),
            ("medicoes_historicas", t.measurements.to_string()),
            ("medicoes_informado", t.measurements_informed.to_string()),
            ("indices", t.indices.to_string()),
            ("titulos_liquidados", t.titles_settled.to_string()),
            ("titulos_em_aberto", t.titles_open.to_string()),
            ("documentos", t.documents.to_string()),
            ("documentos_localizados", t.documents_located.to_string()),
            ("recusas", t.rejections.to_string()),
            ("divergencias", t.divergences.to_string()),
        ] {
            row(&["totais", name, &value]);
        }
    }
    row(&[]);
    row(&[
        "lote",
        "linha",
        "tipo",
        "referencia",
        "inicio",
        "fim",
        "quantidade",
        "percentual",
        "valor_informado",
        "valor_calculado",
        "diferenca",
        "reajuste_informado",
        "situacao",
        "sha256",
        "erro_campo",
        "erro",
        "observacao",
        "aprovado_por",
        "motivo_aprovacao",
    ]);
    let lote = v.id.to_string();
    for l in &v.lines {
        let (mut start, mut end, mut qty, mut pct, mut value, mut adj, mut sit, mut sha) = (
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        );
        match &l.data {
            Some(RowData::Origin { cutoff, .. }) => end = cutoff.to_string(),
            Some(RowData::Balance {
                quantity,
                percent,
                informed,
                adjustment,
                ..
            }) => {
                qty = quantity.map(|q| q.to_string()).unwrap_or_default();
                pct = percent.map(|p| p.to_string()).unwrap_or_default();
                value = informed.to_string();
                adj = adjustment.map(|a| a.to_string()).unwrap_or_default();
            }
            Some(RowData::Measurement {
                starts_on,
                ends_on,
                informed,
                adjustment,
                ..
            }) => {
                start = starts_on.to_string();
                end = ends_on.to_string();
                value = informed.to_string();
                adj = adjustment.map(|a| a.to_string()).unwrap_or_default();
            }
            Some(RowData::Index { value: v, .. }) => value = v.to_string(),
            Some(RowData::Title {
                due_on,
                amount,
                situation,
                ..
            }) => {
                end = due_on.to_string();
                value = amount.to_string();
                sit = situation.key().to_owned();
            }
            Some(RowData::Document { sha256, .. }) => sha = sha256.clone(),
            None => {}
        }
        row(&[
            &lote,
            &l.line.to_string(),
            l.kind.map_or("", RowKind::key),
            &l.reference,
            &start,
            &end,
            &qty,
            &pct,
            &value,
            &l.calculated.map(|m| m.to_string()).unwrap_or_default(),
            &l.difference.map(|m| m.to_string()).unwrap_or_default(),
            &adj,
            &sit,
            &sha,
            l.error_field.as_deref().unwrap_or(""),
            l.error.as_deref().unwrap_or(""),
            l.note.as_deref().unwrap_or(""),
            l.approved_by.as_deref().unwrap_or(""),
            l.approval_reason.as_deref().unwrap_or(""),
        ]);
    }
    row(&[]);
    row(&["dicionario", "coluna", "significado"]);
    for (name, meaning) in [
        ("lote", "Identificador do lote de implantação."),
        (
            "linha",
            "Número da linha no arquivo de origem, contando o cabeçalho.",
        ),
        (
            "referencia",
            "Código do serviço no contrato, número da medição ou do título, índice e competência ou SHA-256 do documento.",
        ),
        (
            "valor_informado",
            "Valor do sistema anterior, preservado sem recálculo.",
        ),
        (
            "valor_calculado",
            "Valor pela política de cálculo atual para a mesma posição.",
        ),
        (
            "diferenca",
            "Valor informado menos valor calculado. Diferença diferente de zero exige aprovação.",
        ),
        (
            "situacao",
            "Situação informada do título histórico: liquidado ou em_aberto. Nenhuma cobrança é criada.",
        ),
        (
            "erro_campo",
            "Coluna recusada. Qualquer recusa impede o aceite do lote inteiro.",
        ),
    ] {
        row(&["dicionario", name, meaning]);
    }
    out
}

#[cfg(test)]
mod csv_tests {
    use super::{cell, plain_number};

    #[test]
    fn spreadsheet_formulas_are_neutralised_but_numbers_stay_numbers() {
        assert_eq!(cell("=SOMA(A1)"), "\"'=SOMA(A1)\"");
        assert_eq!(cell("@x"), "\"'@x\"");
        assert_eq!(cell("\t=1+1"), "\"'\t=1+1\"");
        assert_eq!(cell("\r=1+1"), "\"'\r=1+1\"");
        assert_eq!(cell("-10.50"), "\"-10.50\"");
        assert_eq!(cell("+3"), "\"+3\"");
        assert_eq!(cell("-1e5"), "\"'-1e5\"");
        assert_eq!(cell("-inf"), "\"'-inf\"");
        assert_eq!(cell("a\"b"), "\"a\"\"b\"");
        assert!(plain_number("12,5") && !plain_number("1.") && !plain_number("-"));
    }
}
