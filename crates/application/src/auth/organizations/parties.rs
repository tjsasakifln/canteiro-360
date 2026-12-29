//! Clientes, fornecedores, contatos, contas bancárias, profissionais e designações
//! (issue 11; OP01, BR01, BR02).
//!
//! - toda leitura e mutação revalida sessão, empresa ativa, vínculo efetivo e a
//!   capacidade de cadastro da pessoa; recurso de outra empresa responde como inexistente;
//! - documento consultado antes de cadastrar e único só dentro da empresa;
//! - conta bancária: capacidade própria, verificação em duas etapas e motivo; cada
//!   alteração é nova revisão permanente; auditoria geral só com a conta mascarada;
//! - profissional não é usuário: designar não cria vínculo, concessão nem acesso.
use super::super::PartyDataKeys;
use super::*;
use canteiro_contracts::parties::*;
use canteiro_domain::access::AccessAction;
use canteiro_domain::parties::{
    self as rules, AccountType, Capabilities, Capability, Council, DesignationFunction, PartyKind,
    TaxId,
};
use canteiro_persistence::parties::{
    NewBankRevision, PartyFields, ProfessionalFields, ProfessionalUpdate, StoredParty,
    StoredProfessional,
};
use chrono::NaiveDate;

/// Cadastros por página da lista.
pub const PARTIES_PAGE: i64 = 50;
const EXPORT_LIMIT: i64 = 10_000;
/// Conferências de CPF por pessoa e empresa a cada hora (consulta prévia, inclusão de
/// pessoa física, profissional com CPF e prévia de importação com CPF).
const CPF_CHECKS: i32 = 30;
const CPF_WINDOW: i32 = 3600;
const SENSITIVE_RESUMED: &str = "Vínculo retomado. Cadastrar e alterar, Ver CPF completo, as permissões bancárias e as de preparar e revisar catálogos exigem nova concessão.";

fn unavailable_party() -> AuthError {
    AuthError::new(
        AuthErrorKind::Forbidden,
        "party_unavailable",
        "Este cadastro não está disponível para seu acesso. Atualize a lista de cadastros.",
    )
}
fn view_denied() -> AuthError {
    AuthError::new(
        AuthErrorKind::Forbidden,
        "parties_denied",
        "Sua conta não pode consultar os cadastros desta empresa. Peça ao administrador a permissão Consultar cadastros.",
    )
}
fn manage_denied() -> AuthError {
    AuthError::new(
        AuthErrorKind::Forbidden,
        "parties_manage_denied",
        "Sua conta não pode cadastrar nem alterar clientes, fornecedores ou profissionais. Peça ao administrador a permissão Cadastrar e alterar. Nada foi gravado.",
    )
}
fn bank_denied() -> AuthError {
    AuthError::new(
        AuthErrorKind::Forbidden,
        "bank_denied",
        "Sua conta não pode alterar contas bancárias. Peça ao administrador a permissão Alterar contas bancárias. Nada foi gravado.",
    )
}
fn bank_mfa() -> AuthError {
    AuthError::new(
        AuthErrorKind::Forbidden,
        "mfa_required",
        "Para alterar contas bancárias, confirme a verificação em duas etapas na página de acesso. Nada foi gravado.",
    )
}
fn cpf_check_denied() -> AuthError {
    AuthError::new(
        AuthErrorKind::Forbidden,
        "cpf_check_denied",
        "A conferência de CPF é feita por quem cadastra. Procure pelo nome ou peça ao administrador a permissão Cadastrar e alterar. Nada foi consultado.",
    )
}
fn bank_keys_missing() -> AuthError {
    AuthError::new(
        AuthErrorKind::Unavailable,
        "bank_keys_unavailable",
        "Contas bancárias estão indisponíveis porque a chave dos dados de cadastro não foi configurada no servidor. Peça ao administrador do sistema para configurá-la. Nada foi gravado.",
    )
}
fn key_required() -> AuthError {
    AuthError::new(
        AuthErrorKind::InvalidInput,
        "operation_key_required",
        "Atualize a página para gerar a identificação da operação e envie de novo. Nada foi gravado.",
    )
}
fn party_exists() -> AuthError {
    AuthError::new(
        AuthErrorKind::Conflict,
        "party_exists",
        "Esta empresa já tem um cadastro com este documento. Abra o cadastro existente para reutilizá-lo ou acrescentar o papel de cliente ou fornecedor. Nada foi gravado.",
    )
}
fn professional_exists() -> AuthError {
    AuthError::new(
        AuthErrorKind::Conflict,
        "professional_exists",
        "Esta empresa já tem um profissional com este CPF ou registro. Abra o cadastro existente para reutilizá-lo. Nada foi gravado.",
    )
}
fn inactive() -> AuthError {
    AuthError::new(
        AuthErrorKind::Conflict,
        "party_inactive",
        "Cadastro inativo. Reative-o com um motivo antes de usá-lo em novos vínculos.",
    )
}
fn identity_error(error: rules::IdentityError) -> AuthError {
    use rules::IdentityError as E;
    let (code, message) = match error {
        E::CnpjFormat => (
            "cnpj_invalid",
            "CNPJ inválido. Confira as 14 posições: as 12 primeiras podem ter letras e números; as 2 últimas são números. Nada foi gravado.",
        ),
        E::CnpjCheckDigits => (
            "cnpj_invalid",
            "CNPJ inválido. Os dígitos verificadores não correspondem às demais posições; confira a digitação. Nada foi gravado.",
        ),
        E::CpfFormat => (
            "cpf_invalid",
            "CPF inválido. Informe os 11 números do CPF. Nada foi gravado.",
        ),
        E::CpfCheckDigits => (
            "cpf_invalid",
            "CPF inválido. Os dígitos verificadores não correspondem aos demais números; confira a digitação. Nada foi gravado.",
        ),
        E::Trivial => (
            "invalid_input",
            "Este documento é uma sequência sem inscrição possível. Confira a digitação. Nada foi gravado.",
        ),
        E::Uf => ("invalid_input", "Selecione a UF pela sigla de duas letras."),
        E::Cep => (
            "invalid_input",
            "Informe o CEP com 8 números, ou deixe em branco se não houver CEP.",
        ),
        E::Registration => (
            "invalid_input",
            "Informe o registro no conselho com até 30 letras, números, ponto, barra ou hífen.",
        ),
        E::BankCode => (
            "invalid_input",
            "Informe o código do banco com 3 números (código de compensação).",
        ),
        E::Branch => (
            "invalid_input",
            "Informe a agência com até 5 números e, se houver, o dígito após o hífen.",
        ),
        E::Account => (
            "invalid_input",
            "Informe o número da conta com até 20 números e o dígito verificador, que pode ser X.",
        ),
    };
    AuthError::new(AuthErrorKind::InvalidInput, code, message)
}
fn input(message: &'static str) -> AuthError {
    AuthError::new(AuthErrorKind::InvalidInput, "invalid_input", message)
}

fn optional(value: &str, max: usize, message: &'static str) -> Result<Option<String>, AuthError> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    if value.chars().count() > max || value.chars().any(char::is_control) {
        return Err(input(message));
    }
    Ok(Some(value.to_owned()))
}
fn reason(value: &str) -> Result<String, AuthError> {
    let value = value.trim();
    if !(3..=500).contains(&value.chars().count()) || value.chars().any(char::is_control) {
        return Err(input(
            "Informe o motivo com 3 a 500 caracteres. Ele fica registrado no histórico.",
        ));
    }
    Ok(value.to_owned())
}
fn opt_email(value: &str) -> Result<Option<String>, AuthError> {
    if value.trim().is_empty() {
        return Ok(None);
    }
    rules::email(value)
        .map(Some)
        .ok_or_else(|| input("Confira o e-mail: use o formato nome@dominio.com.br."))
}
fn opt_phone(value: &str) -> Result<Option<String>, AuthError> {
    if value.trim().is_empty() {
        return Ok(None);
    }
    rules::phone(value)
        .map(Some)
        .ok_or_else(|| input("Confira o telefone: de 10 a 13 números com DDD."))
}
fn civil(value: &str, message: &'static str) -> Result<NaiveDate, AuthError> {
    NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d").map_err(|_| input(message))
}
fn brasilia(value: DateTime<Utc>) -> String {
    value
        .with_timezone(&chrono_tz::America::Sao_Paulo)
        .format("%d/%m/%Y %H:%M")
        .to_string()
}

fn party_fields(input_value: &PartyInput) -> Result<PartyFields, AuthError> {
    let name = rules::party_name(&input_value.name).ok_or_else(|| {
        input("Informe o nome ou a razão social com 2 a 200 caracteres, sem quebras de linha.")
    })?;
    if !input_value.client && !input_value.supplier {
        return Err(input(
            "Marque se o cadastro é cliente, fornecedor ou ambos.",
        ));
    }
    let trade_name = optional(
        &input_value.trade_name,
        200,
        "Confira o nome fantasia: até 200 caracteres, sem quebras de linha.",
    )?;
    let uf = match input_value.uf.trim() {
        "" => None,
        value => Some(rules::uf(value).map_err(identity_error)?.to_owned()),
    };
    let search_key = rules::search_key(&format!(
        "{name} {}",
        trade_name.as_deref().unwrap_or_default()
    ));
    Ok(PartyFields {
        search_key,
        trade_name,
        is_client: input_value.client,
        is_supplier: input_value.supplier,
        email: opt_email(&input_value.email)?,
        phone: opt_phone(&input_value.phone)?,
        street: optional(
            &input_value.street,
            200,
            "Confira o logradouro: até 200 caracteres, sem quebras de linha.",
        )?,
        number: optional(
            &input_value.number,
            20,
            "Confira o número do endereço: até 20 caracteres.",
        )?,
        complement: optional(
            &input_value.complement,
            120,
            "Confira o complemento: até 120 caracteres, sem quebras de linha.",
        )?,
        district: optional(
            &input_value.district,
            120,
            "Confira o bairro: até 120 caracteres, sem quebras de linha.",
        )?,
        city: optional(
            &input_value.city,
            120,
            "Confira o município: até 120 caracteres, sem quebras de linha.",
        )?,
        uf,
        cep: rules::cep(&input_value.cep).map_err(identity_error)?,
        name,
    })
}

fn professional_fields(p: &ProfessionalInput) -> Result<ProfessionalFields, AuthError> {
    let name = rules::party_name(&p.name)
        .ok_or_else(|| input("Informe o nome do profissional com 2 a 200 caracteres."))?;
    let cpf = match p.cpf.trim() {
        "" => None,
        value => Some(
            rules::Cpf::parse(value)
                .map_err(identity_error)?
                .as_str()
                .to_owned(),
        ),
    };
    let registration = match (p.council, p.registration.trim(), p.registration_uf.trim()) {
        (None, "", "") => None,
        (Some(council), number, uf) if !number.is_empty() && !uf.is_empty() => Some((
            council.as_str().to_owned(),
            rules::registration(number).map_err(identity_error)?,
            rules::uf(uf).map_err(identity_error)?.to_owned(),
        )),
        _ => {
            return Err(input(
                "Para registrar o conselho, informe juntos o conselho, o número do registro e a UF.",
            ));
        }
    };
    if cpf.is_none() && registration.is_none() {
        return Err(input(
            "Informe o CPF ou o registro no conselho, para identificar o profissional sem duplicidade.",
        ));
    }
    let (council, number, uf) = match registration {
        Some((c, n, u)) => (Some(c), Some(n), Some(u)),
        None => (None, None, None),
    };
    Ok(ProfessionalFields {
        search_key: rules::search_key(&name),
        name,
        cpf,
        council,
        registration: number,
        registration_uf: uf,
        profession: optional(
            &p.profession,
            120,
            "Confira a profissão: até 120 caracteres, sem quebras de linha.",
        )?,
        email: opt_email(&p.email)?,
        phone: opt_phone(&p.phone)?,
    })
}

fn kind_of(p: &StoredParty) -> PartyKind {
    PartyKind::parse(&p.kind).unwrap_or(PartyKind::Company)
}
fn tax_of(p: &StoredParty) -> Result<TaxId, AuthError> {
    TaxId::stored(kind_of(p), &p.tax_id).map_err(|_| AuthError::unavailable())
}
/// Documento para a auditoria geral: CNPJ completo, CPF mascarado.
fn audit_document(p: &StoredParty) -> String {
    tax_of(p).map(|t| t.display(false)).unwrap_or_default()
}
fn roles_label(client: bool, supplier: bool) -> &'static str {
    match (client, supplier) {
        (true, true) => "Cliente e fornecedor",
        (true, false) => "Cliente",
        _ => "Fornecedor",
    }
}

fn party_summary(p: &StoredParty, personal: bool) -> Result<PartySummary, AuthError> {
    Ok(PartySummary {
        id: p.id.to_string(),
        kind: kind_of(p),
        document: tax_of(p)?.display(personal),
        name: p.name.clone(),
        trade_name: p.trade_name.clone(),
        roles_label: roles_label(p.is_client, p.is_supplier).into(),
        client: p.is_client,
        supplier: p.is_supplier,
        active: p.status == "active",
        city_label: match (&p.city, &p.uf) {
            (Some(c), Some(u)) => format!("{c}/{u}"),
            (Some(c), None) => c.clone(),
            (None, Some(u)) => u.clone(),
            (None, None) => String::new(),
        },
        version: p.version,
    })
}

fn party_input(p: &StoredParty) -> PartyInput {
    let text = |v: &Option<String>| v.clone().unwrap_or_default();
    PartyInput {
        name: p.name.clone(),
        trade_name: text(&p.trade_name),
        client: p.is_client,
        supplier: p.is_supplier,
        email: text(&p.email),
        phone: text(&p.phone),
        street: text(&p.street),
        number: text(&p.number),
        complement: text(&p.complement),
        district: text(&p.district),
        city: text(&p.city),
        uf: text(&p.uf),
        cep: text(&p.cep),
    }
}

fn professional_input(p: &StoredProfessional, personal: bool) -> ProfessionalInput {
    let text = |v: &Option<String>| v.clone().unwrap_or_default();
    ProfessionalInput {
        name: p.name.clone(),
        // Sem a permissão de dados pessoais, o formulário não recebe o CPF completo.
        cpf: if personal {
            text(&p.cpf)
        } else {
            String::new()
        },
        council: p.council.as_deref().and_then(Council::parse),
        registration: text(&p.registration),
        registration_uf: text(&p.registration_uf),
        profession: text(&p.profession),
        email: text(&p.email),
        phone: text(&p.phone),
    }
}

fn cpf_display(cpf: Option<&str>, personal: bool) -> String {
    cpf.and_then(|c| rules::Cpf::parse(c).ok())
        .map(|c| if personal { c.formatted() } else { c.masked() })
        .unwrap_or_default()
}

fn registration_label(p: &StoredProfessional) -> String {
    match (&p.council, &p.registration, &p.registration_uf) {
        (Some(c), Some(r), Some(u)) => format!(
            "{} {r}/{u}",
            Council::parse(c).map_or("Conselho", Council::label)
        ),
        _ => "Sem registro em conselho".into(),
    }
}

/// Pessoa, empresa e capacidades efetivas, conferidas na transação.
struct Access {
    tenant: Uuid,
    own: StoredMember,
    caps: Capabilities,
}
impl Access {
    fn administrator(&self) -> bool {
        self.own.role == "administrator"
    }
    fn view(&self) -> Result<(), AuthError> {
        if self.caps.view {
            Ok(())
        } else {
            Err(view_denied())
        }
    }
    fn manage(&self) -> Result<(), AuthError> {
        self.view()?;
        if self.caps.manage {
            Ok(())
        } else {
            Err(manage_denied())
        }
    }
}

async fn capabilities(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: &Actor,
    own: &StoredMember,
) -> Result<Capabilities, AuthError> {
    let granted: Vec<Capability> = tx
        .party_capabilities(tenant, actor.id)
        .await?
        .iter()
        .filter_map(|c| Capability::parse(c))
        .collect();
    Ok(Capabilities::resolve(
        &granted,
        own.role == "administrator",
        actor.mfa,
    ))
}

/// Como o ato se ordena com as alterações de vínculo da empresa.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Consulta sem efeito.
    Read,
    /// Ato de cadastro: trava a empresa em modo compartilhado. Uma retirada de vínculo
    /// (que trava a empresa para alteração) confirmada antes prevalece, e uma iniciada
    /// depois espera o ato terminar.
    Act,
    /// Concessão de permissões: trava a empresa para alteração, como as mudanças de vínculo.
    Serialize,
}

/// Confere seleção, vínculo e capacidades, na ordem de travas indicada.
async fn checked(
    tx: &mut AuthTransaction,
    actor: &Actor,
    context: &PartiesContext,
    mode: Mode,
) -> Result<Access, AuthError> {
    let tenant = id(&context.organization_id)?;
    let selection = tx.org_selection(actor.session).await?;
    if selection.tenant_id != Some(tenant) || selection.generation != context.context_version {
        return Err(context_changed());
    }
    let own = if mode == Mode::Serialize {
        authorize(tx, actor, tenant).await?.1
    } else {
        membership_before_lock(tx, actor, tenant).await?;
        if mode == Mode::Act && !tx.org_lock_shared(tenant).await? {
            return Err(denied());
        }
        // Relido depois da trava: vale o vínculo confirmado por último.
        tx.org_member(tenant, actor.id)
            .await?
            .filter(|m| m.effective)
            .ok_or_else(denied)?
    };
    let caps = capabilities(tx, tenant, actor, &own).await?;
    Ok(Access { tenant, own, caps })
}

/// Filtros da lista vindos do endereço da página.
#[derive(Clone, Debug, Default)]
pub struct PartiesQuery {
    pub text: String,
    pub role: Option<String>,
    pub inactive: bool,
    pub party: Option<String>,
    pub offset: i64,
}

async fn parties_state(
    tx: &mut AuthTransaction,
    actor: &Actor,
    query: &PartiesQuery,
    keys: Option<&PartyDataKeys>,
) -> Result<PartiesState, AuthError> {
    let selection = tx.org_selection(actor.session).await?;
    let mut state = PartiesState {
        current_user_email: actor.email.clone(),
        organization: None,
        context_version: selection.generation,
        permissions: PartyPermissions {
            mfa: actor.mfa,
            ..PartyPermissions::default()
        },
        query: query.text.clone(),
        parties: vec![],
        total: 0,
        detail: None,
        professionals: vec![],
        scopes: vec![],
        members: vec![],
    };
    let Some(tenant) = selection.tenant_id else {
        return Ok(state);
    };
    tx.org_set_tenant(tenant).await?;
    let Some(own) = tx
        .org_member(tenant, actor.id)
        .await?
        .filter(|m| m.effective)
    else {
        return Ok(state);
    };
    let Some(org) = tx.org_get(tenant, false).await? else {
        return Ok(state);
    };
    state.organization = Some(summary(&org, &own)?);
    let caps = capabilities(tx, tenant, actor, &own).await?;
    let administrator = own.role == "administrator";
    state.permissions = PartyPermissions {
        view: caps.view,
        manage: caps.manage,
        personal_data: caps.personal_data,
        bank_view: caps.bank_view,
        bank_manage: caps.bank_manage,
        administer: administrator && actor.mfa,
        mfa: actor.mfa,
    };
    if administrator && actor.mfa {
        let granted = tx.party_capability_list(tenant).await?;
        state.members = tx
            .org_members(tenant, "", 500, 0)
            .await?
            .into_iter()
            .filter(|m| m.effective)
            .map(|m| CapabilityMember {
                user_id: m.user_id.to_string(),
                administrator: m.role == "administrator",
                granted: granted
                    .iter()
                    .filter(|g| g.user_id == m.user_id && g.effective)
                    .filter_map(|g| Capability::parse(&g.capability))
                    .collect(),
                email: m.email,
            })
            .collect();
    }
    if !caps.view {
        return Ok(state);
    }
    let text = query.text.trim();
    // Sem Ver CPF completo, o documento só encontra CNPJ: o início de um CPF somado à
    // máscara permitiria deduzir o CPF inteiro.
    let (rows, total) = tx
        .party_search(
            tenant,
            &rules::search_key(text),
            rules::document_prefix(text).as_deref(),
            caps.personal_data,
            query.role.as_deref(),
            query.inactive,
            PARTIES_PAGE,
            query.offset,
        )
        .await?;
    state.total = total;
    state.parties = rows
        .iter()
        .map(|p| party_summary(p, caps.personal_data))
        .collect::<Result<_, _>>()?;
    if let Some(party) = query.party.as_deref().map(id).transpose()?
        && let Some(p) = tx.party(tenant, party, false).await?
    {
        let (detail, opened) = party_detail(tx, tenant, &p, caps, keys).await?;
        if opened > 0 {
            // Consulta de números completos de conta fica registrada, sem os números.
            protection::record(
                tx,
                tenant,
                actor.id,
                AuditDraft::new("bank_accounts_viewed", "party", Some(p.id))
                    .after("documento", audit_document(&p))
                    .after("revisoes_abertas", opened),
            )
            .await?;
        }
        state.detail = Some(detail);
    }
    let professionals = tx
        .professional_search(tenant, &rules::search_key(text), query.inactive, 200)
        .await?;
    let designations = tx.designations(tenant, None, None).await?;
    state.professionals = professionals
        .iter()
        .map(|p| ProfessionalView {
            id: p.id.to_string(),
            name: p.name.clone(),
            cpf: cpf_display(p.cpf.as_deref(), caps.personal_data),
            registration_label: registration_label(p),
            profession: p.profession.clone().unwrap_or_default(),
            active: p.status == "active",
            status_reason: p.status_reason.clone(),
            version: p.version,
            input: professional_input(p, caps.personal_data),
            designations: designations
                .iter()
                .filter(|d| d.professional_id == p.id)
                .map(|d| DesignationView {
                    id: d.id.to_string(),
                    scope_label: format!(
                        "{}: {}",
                        if d.scope_kind == "work" {
                            "Obra"
                        } else {
                            "Contrato"
                        },
                        d.scope_name
                    ),
                    function_label: DesignationFunction::parse(&d.function)
                        .map_or("Função", DesignationFunction::label)
                        .into(),
                    period: match d.ends_on {
                        Some(end) => format!(
                            "{} a {}",
                            d.starts_on.format("%d/%m/%Y"),
                            end.format("%d/%m/%Y")
                        ),
                        None => format!("Desde {}", d.starts_on.format("%d/%m/%Y")),
                    },
                    active: d.status == "active",
                    version: d.version,
                })
                .collect(),
        })
        .collect();
    if caps.manage {
        let now = tx.now().await?;
        let readable = if administrator && actor.mfa {
            None
        } else {
            Some(access::readable_scopes(tx, tenant, actor.id, now).await?)
        };
        state.scopes = tx
            .access_scopes(tenant)
            .await?
            .into_iter()
            .filter(|s| s.kind == "work" || s.kind == "contract")
            .filter(|s| readable.as_ref().is_none_or(|r| r.contains(&s.id)))
            .map(|s| Choice {
                value: s.id.to_string(),
                label: format!(
                    "{}: {}",
                    if s.kind == "work" { "Obra" } else { "Contrato" },
                    s.name
                ),
            })
            .collect();
    }
    Ok(state)
}

fn bank_aad(tenant: Uuid, account: Uuid, revision: i64) -> String {
    format!("bank:{tenant}:{account}:{revision}:v1")
}

/// Número da conta da revisão. Revisão que não abre (chave ausente ou trocada sem a
/// anterior) vira aviso naquela linha, sem impedir o restante do cadastro.
fn bank_number(
    keys: Option<&PartyDataKeys>,
    tenant: Uuid,
    account: Uuid,
    r: &canteiro_persistence::parties::StoredBankRevision,
) -> Option<String> {
    let opened = keys?
        .open(&bank_aad(tenant, account, r.revision), &r.account_sealed)
        .ok()?;
    String::from_utf8(opened.to_vec()).ok()
}

/// Detalhe do cadastro e quantidade de números completos de conta abertos.
async fn party_detail(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    p: &StoredParty,
    caps: Capabilities,
    keys: Option<&PartyDataKeys>,
) -> Result<(PartyDetail, usize), AuthError> {
    let mut opened = 0;
    let contacts = tx
        .party_contacts(tenant, p.id)
        .await?
        .into_iter()
        .map(|c| ContactView {
            id: c.id.to_string(),
            name: c.name,
            role_title: c.role_title.unwrap_or_default(),
            email: c.email.unwrap_or_default(),
            phone: c.phone.unwrap_or_default(),
            active: c.active,
            version: c.version,
        })
        .collect();
    let bank_accounts = if caps.bank_view {
        let mut views = vec![];
        for account in tx.party_bank_accounts(tenant, p.id).await? {
            let mut revisions = vec![];
            for r in tx.party_bank_revisions(tenant, account.id).await? {
                let number = match bank_number(keys, tenant, account.id, &r) {
                    Some(number) => {
                        opened += 1;
                        number
                    }
                    None => format!(
                        "{} (número ilegível nesta revisão; peça ao administrador do sistema para conferir a chave dos dados de cadastro)",
                        r.account_mask
                    ),
                };
                revisions.push(BankRevisionView {
                    revision: r.revision,
                    bank_code: r.bank_code,
                    branch: r.branch,
                    account_type_label: AccountType::parse(&r.account_type)
                        .map_or("Conta", AccountType::label)
                        .into(),
                    account_number: number,
                    holder: r.holder_name,
                    reason: r.reason,
                    author: r
                        .author_email
                        .unwrap_or_else(|| "Pessoa sem acesso atual".into()),
                    created_at: brasilia(r.created_at),
                    current: r.revision == account.current_revision,
                });
            }
            let summary = revisions
                .iter()
                .find(|r| r.current)
                .map(|r| {
                    format!(
                        "Banco {} agência {} {} {}",
                        r.bank_code,
                        r.branch,
                        r.account_type_label.to_lowercase(),
                        r.account_number
                    )
                })
                .unwrap_or_default();
            views.push(BankAccountView {
                id: account.id.to_string(),
                current_revision: account.current_revision,
                summary,
                revisions,
            });
        }
        Some(views)
    } else {
        None
    };
    Ok((
        PartyDetail {
            summary: party_summary(p, caps.personal_data)?,
            input: party_input(p),
            status_reason: p.status_reason.clone(),
            updated_at: brasilia(p.updated_at),
            contacts,
            bank_accounts,
        },
        opened,
    ))
}

/// Retomada de vínculo encerrado ou vencido: as permissões sensíveis ainda registradas
/// são retiradas na mesma transação, com motivo e auditoria. Voltar a ver CPF completo
/// ou contas bancárias exige nova concessão.
pub(super) async fn drop_sensitive_on_resume(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    user: Uuid,
    actor: Uuid,
    email: &str,
) -> Result<(), AuthError> {
    for (capability, version) in tx
        .party_capability_revoke_sensitive(tenant, user, SENSITIVE_RESUMED, actor)
        .await?
    {
        let catalog = canteiro_domain::catalog::CatalogCapability::parse(&capability);
        let label = match catalog {
            Some(c) => c.label(),
            None => Capability::parse(&capability).map_or("Permissão", Capability::label),
        };
        let (action, entity) = if catalog.is_some() {
            ("catalog_capability_revoked", "catalog_capability")
        } else {
            ("party_capability_revoked", "organization_capability")
        };
        protection::record(
            tx,
            tenant,
            actor,
            AuditDraft::new(action, entity, Some(user))
                .versions(Some(version - 1), version)
                .reason(SENSITIVE_RESUMED)
                .after("pessoa", email)
                .after("permissao", label),
        )
        .await?;
    }
    Ok(())
}

/// Destinatários do aviso de troca de conta: administradores e quem altera contas.
async fn bank_watchers(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
) -> Result<Vec<Uuid>, AuthError> {
    let mut people: Vec<Uuid> = tx
        .org_members(tenant, "", 500, 0)
        .await?
        .into_iter()
        .filter(|m| m.effective && m.role == "administrator")
        .map(|m| m.user_id)
        .collect();
    for c in tx.party_capability_list(tenant).await? {
        if c.effective && c.capability == "bank_manage" {
            people.push(c.user_id);
        }
    }
    people.sort();
    people.dedup();
    people.retain(|p| *p != actor);
    Ok(people)
}

fn act(command: &PartyCommand) -> &'static str {
    match command {
        PartyCommand::Lookup { .. } => "parties.lookup",
        PartyCommand::CreateParty { .. } => "parties.create",
        PartyCommand::UpdateParty { .. } => "parties.update",
        PartyCommand::SetPartyStatus { .. } => "parties.status",
        PartyCommand::AddContact { .. } => "parties.add_contact",
        PartyCommand::SetContactActive { .. } => "parties.contact_status",
        PartyCommand::SaveBankAccount { .. } => "parties.bank_account",
        PartyCommand::LookupProfessional { .. } => "parties.lookup_professional",
        PartyCommand::CreateProfessional { .. } => "parties.create_professional",
        PartyCommand::UpdateProfessional { .. } => "parties.update_professional",
        PartyCommand::SetProfessionalStatus { .. } => "parties.professional_status",
        PartyCommand::Designate { .. } => "parties.designate",
        PartyCommand::EndDesignation { .. } => "parties.end_designation",
        PartyCommand::SetCapability { .. } => "parties.capability",
        PartyCommand::ImportPreview { .. } => "parties.import_preview",
        PartyCommand::ImportConfirm { .. } => "parties.import",
    }
}

/// Repetição: a pessoa precisa ter agora o mesmo direito que o ato original exigiu.
fn replay_permitted(access: &Access, actor: &Actor, command: &PartyCommand) -> bool {
    match command {
        PartyCommand::SaveBankAccount { .. } => access.caps.bank_manage && actor.mfa,
        PartyCommand::SetCapability { .. } => access.administrator() && actor.mfa,
        _ => access.caps.manage,
    }
}

/// Código da prévia: protegido pela chave do servidor e ligado à empresa e à pessoa. O
/// cliente não consegue produzi-lo sem pedir a prévia ao servidor.
fn import_hash(key: &[u8; 32], tenant: Uuid, actor: Uuid, text: &str) -> String {
    crypto::mac(
        key.as_ref(),
        "parties-import-v1",
        &format!("{tenant}\n{actor}\n{text}"),
    )
}

/// O comando confere ou pode revelar a existência de um CPF na empresa.
fn carries_cpf(command: &PartyCommand) -> bool {
    match command {
        PartyCommand::Lookup { kind, .. } | PartyCommand::CreateParty { kind, .. } => {
            *kind == PartyKind::Person
        }
        PartyCommand::LookupProfessional { professional, .. }
        | PartyCommand::CreateProfessional { professional, .. }
        | PartyCommand::UpdateProfessional { professional, .. } => {
            !professional.cpf.trim().is_empty()
        }
        PartyCommand::ImportPreview { text, .. } | PartyCommand::ImportConfirm { text, .. } => {
            rules::parse_import(text)
                .is_ok_and(|(rows, _)| rows.iter().any(|r| r.kind == PartyKind::Person))
        }
        _ => false,
    }
}

/// Registra a conferência de um CPF (mascarado), de onde veio e o resultado.
async fn record_cpf_check(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
    masked: &str,
    result: &str,
    target: &str,
    origin: &str,
) -> Result<(), AuthError> {
    protection::record(
        tx,
        tenant,
        actor,
        AuditDraft::new("party_cpf_checked", "party", None)
            .after("cpf", masked)
            .after("cadastro", target)
            .after("origem", origin)
            .after("resultado", result),
    )
    .await?;
    Ok(())
}

/// Registro único das conferências de CPF de uma prévia ou confirmação de importação de
/// quem tem Ver CPF completo (isento da cota): quantos CPFs, quantos já cadastrados e as
/// linhas recusadas, sem CPF. Quem consultou e quando ficam no próprio evento; o volume
/// fica limitado a um evento por operação (revisão 011-fix3, M-1).
async fn record_cpf_batch(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
    origin: &str,
    checked: &[(rules::ImportRow, Option<bool>)],
    preview_hash: &str,
) -> Result<(), AuthError> {
    let people = checked
        .iter()
        .filter(|(row, state)| row.kind == PartyKind::Person && state.is_some())
        .collect::<Vec<_>>();
    if people.is_empty() {
        return Ok(());
    }
    let existing = people
        .iter()
        .filter(|(_, state)| *state == Some(true))
        .map(|(row, _)| row.line.to_string())
        .collect::<Vec<_>>();
    let mut draft = AuditDraft::new("party_cpf_checked", "party", None)
        .after("cadastro", "Cliente ou fornecedor")
        .after("origem", origin)
        // Liga a prévia à confirmação do mesmo texto, que não é guardado (revisão 012, N-2).
        .after("resumo_da_previa", preview_hash)
        .after("quantidade", people.len().to_string())
        .after(
            "resultado",
            format!(
                "{} já cadastrados, {} sem cadastro",
                existing.len(),
                people.len() - existing.len()
            ),
        );
    if !existing.is_empty() {
        draft = draft.after("linhas_ja_cadastradas", existing.join(", "));
    }
    protection::record(tx, tenant, actor, draft).await?;
    Ok(())
}

/// Conferência de CPF recusada por duplicidade, para registro.
struct CpfRefusal<'a> {
    tenant: Uuid,
    actor: Uuid,
    exempt: bool,
    masked: &'a str,
    result: &'a str,
    target: &'a str,
    origin: &'a str,
}

fn found_label(found: bool) -> &'static str {
    if found {
        "Já cadastrado"
    } else {
        "Sem cadastro"
    }
}

/// Recusa pela cota de conferências de CPF (30 por hora): operação maior que a cota,
/// cota restante menor que a operação ou cota esgotada. `remaining` é o que restava
/// antes desta operação.
fn cpf_quota(checks: usize, remaining: usize) -> AuthError {
    let limit = CPF_CHECKS;
    let message = if checks > limit as usize {
        format!(
            "Esta operação confere {checks} CPFs de pessoa física, mais do que a cota de {limit} conferências por hora de cada pessoa nesta empresa. Nada foi gravado. Divida a importação em partes de até {limit} pessoas físicas."
        )
    } else if remaining == 0 {
        format!(
            "A cota de {limit} conferências de CPF por hora acabou. Nada foi gravado. Aguarde até uma hora ou peça a quem tem a permissão Ver CPF completo."
        )
    } else {
        format!(
            "Esta operação confere {checks} CPFs de pessoa física. Restam {remaining} conferências na cota desta hora. Nada foi gravado. Divida a importação em partes de até {remaining} pessoas físicas ou aguarde até uma hora."
        )
    };
    AuthError::new(AuthErrorKind::RateLimited, "rate_limited", message)
}

/// Quantas conferências de CPF o ato faz: uma por pessoa física da importação, uma nos
/// demais comandos com CPF.
fn cpf_checks(command: &PartyCommand) -> usize {
    match command {
        PartyCommand::ImportPreview { text, .. } | PartyCommand::ImportConfirm { text, .. } => {
            rules::parse_import(text).map_or(0, |(rows, _)| {
                rows.iter().filter(|r| r.kind == PartyKind::Person).count()
            })
        }
        other => usize::from(carries_cpf(other)),
    }
}

/// Situação de cada linha válida da importação: `Some(true)` já cadastrada nesta empresa,
/// `Some(false)` nova e `None` pessoa física não conferida (prévia sem Ver CPF completo).
async fn import_check(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    rows: Vec<rules::ImportRow>,
    check_cpf: bool,
) -> Result<Vec<(rules::ImportRow, Option<bool>)>, AuthError> {
    let mut checked = Vec::with_capacity(rows.len());
    for row in rows {
        let state = if row.kind == PartyKind::Person && !check_cpf {
            None
        } else {
            Some(
                tx.party_by_tax_id(tenant, row.tax_id.as_str())
                    .await?
                    .is_some(),
            )
        };
        checked.push((row, state));
    }
    Ok(checked)
}

/// Prévia sem efeito. Sem Ver CPF completo, a linha de pessoa física não diz se o CPF já
/// existe: conhecer a máscara e testar CPFs em lote revelaria o número completo. Ela fica
/// para a confirmação, que confere cada CPF dentro da cota e com registro.
fn import_preview(
    problems: Vec<rules::ImportProblem>,
    checked: &[(rules::ImportRow, Option<bool>)],
    preview_hash: String,
) -> ImportPreview {
    let mut lines: Vec<ImportLine> = problems
        .into_iter()
        .map(|p| ImportLine {
            line: p.line,
            status: "invalid".into(),
            name: String::new(),
            explanation: p.reason,
        })
        .collect();
    for (row, state) in checked {
        let (status, explanation) = match state {
            Some(true) => (
                "existing",
                "Já cadastrado nesta empresa. A linha não altera o cadastro existente.",
            ),
            Some(false) => ("new", "Será cadastrado."),
            None => (
                "pending",
                "Pessoa física: o CPF é conferido na confirmação. Se já estiver cadastrado nesta empresa, a linha não é gravada.",
            ),
        };
        lines.push(ImportLine {
            line: row.line,
            status: status.into(),
            name: row.name.clone(),
            explanation: explanation.into(),
        });
    }
    lines.sort_by_key(|l| l.line);
    let count = |status: &[&str]| {
        lines
            .iter()
            .filter(|l| status.contains(&l.status.as_str()))
            .count()
    };
    ImportPreview {
        new_count: count(&["new"]),
        pending_count: count(&["pending"]),
        existing_count: count(&["existing"]),
        invalid_count: count(&["invalid"]),
        preview_hash,
        lines,
    }
}

fn import_fields(row: &rules::ImportRow) -> PartyFields {
    PartyFields {
        name: row.name.clone(),
        trade_name: row.trade_name.clone(),
        search_key: rules::search_key(&format!(
            "{} {}",
            row.name,
            row.trade_name.as_deref().unwrap_or_default()
        )),
        is_client: row.client,
        is_supplier: row.supplier,
        email: row.email.clone(),
        phone: row.phone.clone(),
        city: row.city.clone(),
        uf: row.uf.map(str::to_owned),
        cep: row.cep.clone(),
        ..PartyFields::default()
    }
}

/// Campos alterados para a auditoria geral. Contato e endereço aparecem só como
/// "alterado", sem o conteúdo, porque o relatório é lido por administradores.
fn party_changes(before: &StoredParty, after: &PartyFields) -> AuditDraft {
    let mut draft = AuditDraft::new("party_updated", "party", Some(before.id))
        .after("documento", audit_document(before));
    let pairs = [
        ("nome", Some(before.name.clone()), Some(after.name.clone())),
        (
            "nome_fantasia",
            before.trade_name.clone(),
            after.trade_name.clone(),
        ),
        (
            "papel",
            Some(roles_label(before.is_client, before.is_supplier).to_owned()),
            Some(roles_label(after.is_client, after.is_supplier).to_owned()),
        ),
        ("municipio", before.city.clone(), after.city.clone()),
        ("uf", before.uf.clone(), after.uf.clone()),
    ];
    for (key, old, new) in pairs {
        if old != new {
            draft = draft
                .before(key, old.unwrap_or_default())
                .after(key, new.unwrap_or_default());
        }
    }
    let private_changed = before.email != after.email
        || before.phone != after.phone
        || before.street != after.street
        || before.number != after.number
        || before.complement != after.complement
        || before.district != after.district
        || before.cep != after.cep;
    if private_changed {
        draft = draft.after("contato_ou_endereco", "alterado");
    }
    draft
}

impl AuthService {
    /// Recusa por documento já cadastrado depois de conferir um CPF: desfaz o ato e a
    /// reserva da chave, cobra de novo a conferência (o ponto de salvamento também
    /// desfez a cobrança), registra a conferência e confirma só isso.
    async fn refuse_duplicate(
        &self,
        mut tx: AuthTransaction,
        refusal: CpfRefusal<'_>,
        error: AuthError,
    ) -> Result<PartiesResponse, AuthError> {
        let CpfRefusal {
            tenant,
            actor,
            exempt,
            masked,
            result,
            target,
            origin,
        } = refusal;
        tx.rollback_to_savepoint().await?;
        // A conferência já aconteceu: conta mesmo que, nesse intervalo, a cota tenha
        // acabado por outra operação da mesma pessoa. Quem vê o CPF completo não paga.
        if !exempt {
            tx.attempt(
                &self.rate_bucket("parties-cpf", &format!("{tenant}:{actor}")),
                1,
                CPF_CHECKS,
                CPF_WINDOW,
            )
            .await?;
        }
        record_cpf_check(&mut tx, tenant, actor, masked, result, target, origin).await?;
        tx.commit().await?;
        Err(error)
    }

    /// Cobra `checks` conferências de CPF na cota da pessoa na empresa, na transação do
    /// ato. Operação maior que a cota ou cota insuficiente é recusada sem consultar nada;
    /// a transação desfeita não deixa a cobrança, e nada foi revelado. Quem tem Ver CPF
    /// completo (`exempt`) já vê e busca os CPFs da empresa: a cota não o protege de nada
    /// e não é cobrada (rodada 3 da revisão, I-2). A conferência continua registrada.
    async fn charge_cpf(
        &self,
        tx: &mut AuthTransaction,
        tenant: Uuid,
        actor: Uuid,
        checks: usize,
        exempt: bool,
    ) -> Result<(), AuthError> {
        if checks == 0 || exempt {
            return Ok(());
        }
        let weight = i32::try_from(checks).unwrap_or(i32::MAX);
        if weight > CPF_CHECKS {
            return Err(cpf_quota(checks, 0));
        }
        let total = tx
            .attempt_count(
                &self.rate_bucket("parties-cpf", &format!("{tenant}:{actor}")),
                weight,
                CPF_WINDOW,
            )
            .await?;
        if total > CPF_CHECKS {
            let before = total.saturating_sub(weight);
            let remaining = usize::try_from(CPF_CHECKS.saturating_sub(before).max(0)).unwrap_or(0);
            return Err(cpf_quota(checks, remaining));
        }
        Ok(())
    }

    pub async fn parties_context(
        &self,
        token: &str,
        query: &PartiesQuery,
    ) -> Result<PartiesResponse, AuthError> {
        self.limit("parties-context", token, 120, 60).await?;
        if query.text.chars().count() > 120 || query.text.chars().any(char::is_control) {
            return Err(input("Confira o termo de busca: até 120 caracteres."));
        }
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let state = parties_state(&mut tx, &actor, query, self.party_keys.as_deref()).await?;
        tx.commit().await?;
        Ok(PartiesResponse {
            state,
            csrf: self.csrf(token),
            message: String::new(),
            replayed: false,
            lookup: None,
            import: None,
            subject: None,
        })
    }

    pub async fn parties_execute(
        &self,
        token: &str,
        command: PartyCommand,
        operation_key: Option<Uuid>,
        query: &PartiesQuery,
    ) -> Result<PartiesResponse, AuthError> {
        if matches!(
            command,
            PartyCommand::Lookup { .. } | PartyCommand::LookupProfessional { .. }
        ) {
            // Consulta pelo documento tem limite próprio contra enumeração.
            self.limit("parties-lookup", token, 60, 60).await?;
        }
        self.limit("parties-command", token, 120, 60).await?;
        if !command.is_query() && operation_key.is_none() {
            return Err(key_required());
        }
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let mode = match command {
            PartyCommand::SetCapability { .. } => Mode::Serialize,
            _ if command.is_query() => Mode::Read,
            _ => Mode::Act,
        };
        let access = checked(&mut tx, &actor, command.context(), mode).await?;
        let tenant = access.tenant;
        let key = self.key.as_ref();
        // CPF: só quem cadastra confere, com cota por pessoa e empresa cobrada na própria
        // transação (nenhuma segunda conexão enquanto esta segura a trava da empresa) e
        // registro de cada CPF conferido, mascarado, com o resultado.
        if carries_cpf(&command) && access.manage().is_err() {
            return Err(
                if matches!(
                    command,
                    PartyCommand::Lookup { .. } | PartyCommand::LookupProfessional { .. }
                ) {
                    cpf_check_denied()
                } else {
                    manage_denied()
                },
            );
        }
        // Quem vê o CPF completo não paga a cota de conferências de CPF.
        let exempt = access.caps.personal_data;
        let mut subject: Option<Uuid> = None;
        let mut replayed = false;
        let mut detail_party: Option<String> = query.party.clone();

        // Consultas sem efeito.
        match &command {
            PartyCommand::Lookup { kind, tax_id, .. } => {
                access.view()?;
                let tax = TaxId::parse_for(*kind, tax_id).map_err(identity_error)?;
                if *kind == PartyKind::Person {
                    self.charge_cpf(&mut tx, tenant, actor.id, 1, exempt)
                        .await?;
                }
                let existing = tx.party_by_tax_id(tenant, tax.as_str()).await?;
                if *kind == PartyKind::Person {
                    record_cpf_check(
                        &mut tx,
                        tenant,
                        actor.id,
                        &tax.display(false),
                        found_label(existing.is_some()),
                        "Cliente ou fornecedor",
                        "Consulta antes de cadastrar",
                    )
                    .await?;
                }
                let lookup = Some(LookupResult {
                    document: tax.display(true),
                    existing: existing
                        .as_ref()
                        .map(|p| party_summary(p, access.caps.personal_data))
                        .transpose()?,
                    existing_professional: None,
                });
                let message = if existing.is_some() {
                    "Já cadastrado nesta empresa. Abra o cadastro para reutilizá-lo."
                } else {
                    "Nenhum cadastro com este documento nesta empresa. Continue o cadastro abaixo."
                };
                return self
                    .respond(tx, &actor, token, query, message, lookup, None, None, false)
                    .await;
            }
            PartyCommand::LookupProfessional { professional, .. } => {
                access.view()?;
                let fields = professional_fields(professional)?;
                if fields.cpf.is_some() {
                    self.charge_cpf(&mut tx, tenant, actor.id, 1, exempt)
                        .await?;
                }
                let found = tx
                    .professional_by_identity(
                        tenant,
                        fields.cpf.as_deref(),
                        fields
                            .council
                            .as_deref()
                            .zip(fields.registration_uf.as_deref())
                            .zip(fields.registration.as_deref())
                            .map(|((a, b), c)| (a, b, c)),
                    )
                    .await?;
                if fields.cpf.is_some() {
                    record_cpf_check(
                        &mut tx,
                        tenant,
                        actor.id,
                        &cpf_display(fields.cpf.as_deref(), false),
                        found_label(found.is_some()),
                        "Profissional",
                        "Consulta antes de cadastrar",
                    )
                    .await?;
                }
                let message = if found.is_some() {
                    "Profissional já cadastrado nesta empresa. Abra o cadastro para reutilizá-lo."
                } else {
                    "Nenhum profissional com este CPF ou registro nesta empresa. Continue o cadastro."
                };
                let lookup = Some(LookupResult {
                    document: String::new(),
                    existing: None,
                    existing_professional: found.map(|p| p.id.to_string()),
                });
                return self
                    .respond(tx, &actor, token, query, message, lookup, None, None, false)
                    .await;
            }
            PartyCommand::ImportPreview { text, .. } => {
                access.manage()?;
                let (rows, problems) = rules::parse_import(text).map_err(input)?;
                // Só quem vê o CPF completo sabe na prévia se o CPF já existe; essa pessoa
                // não paga cota por CPF, e cada CPF conferido fica na auditoria.
                let reveal = access.caps.personal_data;
                let checked = import_check(&mut tx, tenant, rows, reveal).await?;
                let hash = import_hash(key, tenant, actor.id, text);
                record_cpf_batch(
                    &mut tx,
                    tenant,
                    actor.id,
                    "Prévia de importação",
                    &checked,
                    &hash,
                )
                .await?;
                let preview = import_preview(problems, &checked, hash);
                let message = format!(
                    "Prévia pronta: {} novos, {}{} já cadastrados e {} com problema. Nada foi gravado ainda.{}",
                    preview.new_count,
                    if preview.pending_count > 0 {
                        format!("{} a conferir na confirmação, ", preview.pending_count)
                    } else {
                        String::new()
                    },
                    preview.existing_count,
                    preview.invalid_count,
                    if preview.pending_count > 0 {
                        " Os CPFs de pessoa física são conferidos na confirmação; os que já estiverem cadastrados nesta empresa não são gravados."
                    } else {
                        ""
                    }
                );
                return self
                    .respond(
                        tx,
                        &actor,
                        token,
                        query,
                        &message,
                        None,
                        Some(preview),
                        None,
                        false,
                    )
                    .await;
            }
            _ => {}
        }

        // Autorização do ato antes de reservar a chave.
        match &command {
            PartyCommand::SaveBankAccount { .. } => {
                access.view()?;
                if !access.caps.bank_manage {
                    return Err(bank_denied());
                }
                if !actor.mfa {
                    return Err(bank_mfa());
                }
            }
            PartyCommand::SetCapability { .. } => {
                require_mfa(&actor)?;
                if !access.administrator() {
                    return Err(denied());
                }
            }
            _ => access.manage()?,
        }
        let act = act(&command);
        // O número da conta não entra no hash guardado: vale o seu código protegido.
        let hashed = match &command {
            PartyCommand::SaveBankAccount {
                context,
                party_id,
                account_id,
                expected_revision,
                bank_code,
                branch,
                account_type,
                account_number,
                reason,
            } => PartyCommand::SaveBankAccount {
                context: context.clone(),
                party_id: party_id.clone(),
                account_id: account_id.clone(),
                expected_revision: *expected_revision,
                bank_code: bank_code.clone(),
                branch: branch.clone(),
                account_type: *account_type,
                // Sobre o número normalizado: grafias equivalentes são a mesma operação.
                account_number: crypto::mac(
                    key.as_ref(),
                    "bank-number-v1",
                    &rules::account_number(account_number)
                        .unwrap_or_else(|_| account_number.split_whitespace().collect::<String>()),
                ),
                reason: reason.clone(),
            },
            other => other.clone(),
        };
        let hash = protection::request_hash(act, tenant, actor.id, &hashed)?;
        // Inclusão com CPF e importação: o ponto de salvamento permite desfazer o ato
        // recusado por duplicidade (inclusive a reserva da chave) e ainda registrar a
        // conferência, com a cota, na mesma transação.
        let checks = cpf_checks(&command);
        if checks > 0 {
            tx.savepoint().await?;
        }
        let operation =
            protection::begin_operation(&mut tx, tenant, act, operation_key, actor.id, &hash)
                .await?;
        if let protection::Operation::Replay(result) = &operation {
            if !replay_permitted(&access, &actor, &command) {
                return Err(match command {
                    PartyCommand::SaveBankAccount { .. } => bank_denied(),
                    PartyCommand::SetCapability { .. } => denied(),
                    _ => manage_denied(),
                });
            }
            replayed = true;
            let message = result.replay_text();
            let subject = result.subject.clone();
            if detail_party.is_none() {
                detail_party.clone_from(&subject);
            }
            let query = PartiesQuery {
                party: detail_party,
                ..query.clone()
            };
            return self
                .respond(
                    tx, &actor, token, &query, &message, None, None, subject, replayed,
                )
                .await;
        }
        // A repetição devolve o resultado guardado sem conferir de novo; o ato novo cobra
        // a cota antes de consultar qualquer CPF.
        self.charge_cpf(&mut tx, tenant, actor.id, checks, exempt)
            .await?;

        let message: String = match &command {
            PartyCommand::CreateParty {
                kind,
                tax_id,
                party,
                ..
            } => {
                let tax = TaxId::parse_for(*kind, tax_id).map_err(identity_error)?;
                let fields = party_fields(party)?;
                let new_id = Uuid::new_v4();
                if !tx
                    .party_insert(
                        tenant,
                        new_id,
                        kind.as_str(),
                        tax.as_str(),
                        &fields,
                        actor.id,
                    )
                    .await?
                {
                    if *kind == PartyKind::Person {
                        return self
                            .refuse_duplicate(
                                tx,
                                CpfRefusal {
                                    tenant,
                                    actor: actor.id,
                                    exempt,
                                    masked: &tax.display(false),
                                    result: "Já cadastrado",
                                    target: "Cliente ou fornecedor",
                                    origin: "Inclusão recusada",
                                },
                                party_exists(),
                            )
                            .await;
                    }
                    return Err(party_exists());
                }
                let stored = tx
                    .party(tenant, new_id, false)
                    .await?
                    .ok_or_else(AuthError::unavailable)?;
                protection::record(
                    &mut tx,
                    tenant,
                    actor.id,
                    AuditDraft::new("party_created", "party", Some(new_id))
                        .versions(None, 1)
                        .after("tipo", kind.label())
                        .after("documento", audit_document(&stored))
                        .after("nome", fields.name.as_str())
                        .after("papel", roles_label(fields.is_client, fields.is_supplier)),
                )
                .await?;
                subject = Some(new_id);
                format!("Cadastro de {} criado.", fields.name)
            }
            PartyCommand::UpdateParty {
                party_id,
                expected_version,
                party,
                ..
            } => {
                let target = tx
                    .party(tenant, id(party_id)?, true)
                    .await?
                    .ok_or_else(unavailable_party)?;
                if target.version != *expected_version {
                    return Err(stale());
                }
                let fields = party_fields(party)?;
                if !tx
                    .party_update(tenant, target.id, target.version, &fields, actor.id)
                    .await?
                {
                    return Err(stale());
                }
                protection::record(
                    &mut tx,
                    tenant,
                    actor.id,
                    party_changes(&target, &fields)
                        .versions(Some(target.version), target.version + 1),
                )
                .await?;
                subject = Some(target.id);
                "Cadastro atualizado. Contratos, comprovantes e registros anteriores não mudam."
                    .into()
            }
            PartyCommand::SetPartyStatus {
                party_id,
                expected_version,
                active,
                reason: why,
                ..
            } => {
                let target = tx
                    .party(tenant, id(party_id)?, true)
                    .await?
                    .ok_or_else(unavailable_party)?;
                if target.version != *expected_version {
                    return Err(stale());
                }
                let why = reason(why)?;
                if (target.status == "active") == *active {
                    return Err(input(if *active {
                        "Este cadastro já está ativo."
                    } else {
                        "Este cadastro já está inativo."
                    }));
                }
                if !tx
                    .party_set_status(
                        tenant,
                        target.id,
                        target.version,
                        (!*active).then_some(why.as_str()),
                        actor.id,
                    )
                    .await?
                {
                    return Err(stale());
                }
                protection::record(
                    &mut tx,
                    tenant,
                    actor.id,
                    AuditDraft::new(
                        if *active {
                            "party_reactivated"
                        } else {
                            "party_inactivated"
                        },
                        "party",
                        Some(target.id),
                    )
                    .versions(Some(target.version), target.version + 1)
                    .reason(&why)
                    .after("documento", audit_document(&target))
                    .after("situacao", if *active { "Ativo" } else { "Inativo" }),
                )
                .await?;
                subject = Some(target.id);
                if *active {
                    "Cadastro reativado.".into()
                } else {
                    "Cadastro inativado. Ele não aparece para novos vínculos; o histórico e os vínculos existentes continuam.".into()
                }
            }
            PartyCommand::AddContact {
                party_id,
                name,
                role_title,
                email,
                phone,
                ..
            } => {
                let target = tx
                    .party(tenant, id(party_id)?, true)
                    .await?
                    .ok_or_else(unavailable_party)?;
                if target.status != "active" {
                    return Err(inactive());
                }
                let name = rules::party_name(name)
                    .ok_or_else(|| input("Informe o nome do contato com 2 a 200 caracteres."))?;
                let email = opt_email(email)?;
                let phone = opt_phone(phone)?;
                if email.is_none() && phone.is_none() {
                    return Err(input("Informe o e-mail ou o telefone do contato."));
                }
                let contact = Uuid::new_v4();
                tx.party_contact_insert(
                    tenant,
                    contact,
                    target.id,
                    &name,
                    optional(
                        role_title,
                        120,
                        "Confira o cargo do contato: até 120 caracteres, sem quebras de linha.",
                    )?
                    .as_deref(),
                    email.as_deref(),
                    phone.as_deref(),
                    actor.id,
                )
                .await?;
                protection::record(
                    &mut tx,
                    tenant,
                    actor.id,
                    AuditDraft::new("party_contact_added", "party_contact", Some(contact))
                        .versions(None, 1)
                        .after("documento", audit_document(&target))
                        .after("contato", name.as_str()),
                )
                .await?;
                subject = Some(target.id);
                format!("Contato {name} acrescentado.")
            }
            PartyCommand::SetContactActive {
                contact_id,
                expected_version,
                active,
                ..
            } => {
                let contact = tx
                    .party_contact(tenant, id(contact_id)?)
                    .await?
                    .ok_or_else(unavailable_party)?;
                if contact.version != *expected_version {
                    return Err(stale());
                }
                if contact.active == *active
                    || !tx
                        .party_contact_set_active(tenant, contact.id, contact.version, *active)
                        .await?
                {
                    return Err(stale());
                }
                protection::record(
                    &mut tx,
                    tenant,
                    actor.id,
                    AuditDraft::new("party_contact_changed", "party_contact", Some(contact.id))
                        .versions(Some(contact.version), contact.version + 1)
                        .after("contato", contact.name.as_str())
                        .after("situacao", if *active { "Ativo" } else { "Inativo" }),
                )
                .await?;
                subject = Some(contact.party_id);
                if *active {
                    "Contato reativado.".into()
                } else {
                    "Contato inativado. Ele continua no histórico.".into()
                }
            }
            PartyCommand::SaveBankAccount {
                party_id,
                account_id,
                expected_revision,
                bank_code,
                branch,
                account_type,
                account_number,
                reason: why,
                ..
            } => {
                let keys = self.party_keys.as_deref().ok_or_else(bank_keys_missing)?;
                let target = tx
                    .party(tenant, id(party_id)?, true)
                    .await?
                    .ok_or_else(unavailable_party)?;
                if target.status != "active" {
                    return Err(inactive());
                }
                let why = reason(why)?;
                let bank = rules::bank_code(bank_code).map_err(identity_error)?;
                let branch = rules::branch(branch).map_err(identity_error)?;
                let number = rules::account_number(account_number).map_err(identity_error)?;
                let mask = rules::account_mask(&number);
                let (account, revision, previous) = match account_id {
                    None => {
                        let account = Uuid::new_v4();
                        tx.party_bank_account_insert(tenant, account, target.id, actor.id)
                            .await?;
                        (account, 1, None)
                    }
                    Some(account_id) => {
                        let account = tx
                            .party_bank_account(tenant, id(account_id)?)
                            .await?
                            .filter(|a| a.party_id == target.id)
                            .ok_or_else(unavailable_party)?;
                        if Some(account.current_revision) != *expected_revision {
                            return Err(stale());
                        }
                        let previous = tx
                            .party_bank_revisions(tenant, account.id)
                            .await?
                            .into_iter()
                            .find(|r| r.revision == account.current_revision);
                        (account.id, account.current_revision + 1, previous)
                    }
                };
                // Revisão anterior ilegível não impede registrar a nova, que usa a chave atual.
                if let Some(previous) = &previous
                    && let Some(old) = bank_number(Some(keys), tenant, account, previous)
                    && previous.bank_code == bank
                    && previous.branch == branch
                    && previous.account_type == account_type.as_str()
                    && old == number
                {
                    return Err(input(
                        "Os dados informados são iguais aos da conta vigente. Nada foi gravado.",
                    ));
                }
                let sealed = keys
                    .seal(&bank_aad(tenant, account, revision), number.as_bytes())
                    .map_err(|_| AuthError::unavailable())?;
                tx.party_bank_revision_insert(&NewBankRevision {
                    tenant,
                    account_id: account,
                    revision,
                    bank_code: &bank,
                    branch: &branch,
                    account_type: account_type.as_str(),
                    account_sealed: &sealed,
                    account_mask: &mask,
                    holder_name: &target.name,
                    holder_tax_id: &target.tax_id,
                    reason: &why,
                    created_by: actor.id,
                })
                .await?;
                if revision > 1
                    && !tx
                        .party_bank_account_advance(tenant, account, revision - 1)
                        .await?
                {
                    return Err(stale());
                }
                let mut draft = AuditDraft::new(
                    if revision == 1 {
                        "bank_account_created"
                    } else {
                        "bank_account_revised"
                    },
                    "party_bank_account",
                    Some(account),
                )
                .versions(previous.as_ref().map(|p| p.revision), revision)
                .reason(&why)
                .after("documento", audit_document(&target))
                .after("banco", bank.as_str())
                .after("agencia", branch.as_str())
                .after("conta", mask.as_str())
                .after("revisao", revision);
                if let Some(previous) = &previous {
                    draft = draft
                        .before("banco", previous.bank_code.as_str())
                        .before("agencia", previous.branch.as_str())
                        .before("conta", previous.account_mask.as_str())
                        .before("revisao", previous.revision);
                }
                let sequence = protection::record(&mut tx, tenant, actor.id, draft).await?;
                for person in bank_watchers(&mut tx, tenant, actor.id).await? {
                    protection::notify(&mut tx, tenant, person, "bank_account_changed", sequence)
                        .await?;
                }
                subject = Some(target.id);
                if revision == 1 {
                    "Conta bancária registrada como revisão 1.".into()
                } else {
                    format!(
                        "Conta bancária alterada para a revisão {revision}. Pagamentos já registrados continuam com a revisão anterior; os próximos usarão a nova conta."
                    )
                }
            }
            PartyCommand::CreateProfessional { professional, .. } => {
                let fields = professional_fields(professional)?;
                let new_id = Uuid::new_v4();
                if !tx
                    .professional_insert(tenant, new_id, &fields, actor.id)
                    .await?
                {
                    if checks > 0 {
                        return self
                            .refuse_duplicate(
                                tx,
                                CpfRefusal {
                                    tenant,
                                    actor: actor.id,
                                    exempt,
                                    masked: &cpf_display(fields.cpf.as_deref(), false),
                                    result: "CPF ou registro já cadastrado",
                                    target: "Profissional",
                                    origin: "Inclusão recusada",
                                },
                                professional_exists(),
                            )
                            .await;
                    }
                    return Err(professional_exists());
                }
                protection::record(
                    &mut tx,
                    tenant,
                    actor.id,
                    AuditDraft::new("professional_created", "professional", Some(new_id))
                        .versions(None, 1)
                        .after("nome", fields.name.as_str())
                        .after("cpf", cpf_display(fields.cpf.as_deref(), false))
                        .after("registro", fields.registration.clone().unwrap_or_default()),
                )
                .await?;
                format!(
                    "Profissional {} cadastrado. O cadastro não dá acesso ao sistema.",
                    fields.name
                )
            }
            PartyCommand::UpdateProfessional {
                professional_id,
                expected_version,
                professional,
                ..
            } => {
                let target = tx
                    .professional(tenant, id(professional_id)?, true)
                    .await?
                    .ok_or_else(unavailable_party)?;
                if target.version != *expected_version {
                    return Err(stale());
                }
                let mut fields = professional_fields(professional)?;
                // Sem permissão de dados pessoais o formulário não traz o CPF: mantém o gravado.
                if fields.cpf.is_none() && !access.caps.personal_data {
                    fields.cpf.clone_from(&target.cpf);
                }
                if fields.cpf.is_none() && fields.registration.is_none() {
                    return Err(input(
                        "Informe o CPF ou o registro no conselho, para identificar o profissional sem duplicidade.",
                    ));
                }
                // Cada identidade é conferida à parte e sem contar o próprio alvo; a
                // violação de unicidade (inclusão concorrente) também é duplicidade.
                let taken = tx
                    .professional_identity_taken(
                        tenant,
                        fields.cpf.as_deref(),
                        fields
                            .council
                            .as_deref()
                            .zip(fields.registration_uf.as_deref())
                            .zip(fields.registration.as_deref())
                            .map(|((a, b), c)| (a, b, c)),
                        Some(target.id),
                    )
                    .await?;
                let outcome = if taken {
                    ProfessionalUpdate::Duplicate
                } else {
                    tx.professional_update(tenant, target.id, target.version, &fields, actor.id)
                        .await?
                };
                match outcome {
                    ProfessionalUpdate::Updated => {}
                    ProfessionalUpdate::Stale => return Err(stale()),
                    ProfessionalUpdate::Duplicate if checks > 0 => {
                        return self
                            .refuse_duplicate(
                                tx,
                                CpfRefusal {
                                    tenant,
                                    actor: actor.id,
                                    exempt,
                                    masked: &cpf_display(fields.cpf.as_deref(), false),
                                    result: "CPF ou registro já cadastrado",
                                    target: "Profissional",
                                    origin: "Alteração recusada",
                                },
                                professional_exists(),
                            )
                            .await;
                    }
                    ProfessionalUpdate::Duplicate => return Err(professional_exists()),
                }
                let mut draft =
                    AuditDraft::new("professional_updated", "professional", Some(target.id))
                        .versions(Some(target.version), target.version + 1);
                if target.name != fields.name {
                    draft = draft
                        .before("nome", target.name.as_str())
                        .after("nome", fields.name.as_str());
                }
                if target.registration != fields.registration {
                    draft = draft
                        .before("registro", target.registration.clone().unwrap_or_default())
                        .after("registro", fields.registration.clone().unwrap_or_default());
                }
                // O CPF conferido fica mascarado no próprio registro da alteração.
                if fields.cpf.is_some() {
                    draft = draft.after("cpf", cpf_display(fields.cpf.as_deref(), false));
                }
                if target.cpf != fields.cpf {
                    draft = draft
                        .before("cpf", cpf_display(target.cpf.as_deref(), false))
                        .after("cpf_alterado", "sim");
                }
                protection::record(&mut tx, tenant, actor.id, draft).await?;
                "Profissional atualizado.".into()
            }
            PartyCommand::SetProfessionalStatus {
                professional_id,
                expected_version,
                active,
                reason: why,
                ..
            } => {
                let target = tx
                    .professional(tenant, id(professional_id)?, true)
                    .await?
                    .ok_or_else(unavailable_party)?;
                if target.version != *expected_version {
                    return Err(stale());
                }
                let why = reason(why)?;
                if (target.status == "active") == *active
                    || !tx
                        .professional_set_status(
                            tenant,
                            target.id,
                            target.version,
                            (!*active).then_some(why.as_str()),
                            actor.id,
                        )
                        .await?
                {
                    return Err(stale());
                }
                protection::record(
                    &mut tx,
                    tenant,
                    actor.id,
                    AuditDraft::new(
                        "professional_status_changed",
                        "professional",
                        Some(target.id),
                    )
                    .versions(Some(target.version), target.version + 1)
                    .reason(&why)
                    .after("nome", target.name.as_str())
                    .after("situacao", if *active { "Ativo" } else { "Inativo" }),
                )
                .await?;
                if *active {
                    "Profissional reativado.".into()
                } else {
                    "Profissional inativado. Designações anteriores continuam no histórico.".into()
                }
            }
            PartyCommand::Designate {
                professional_id,
                scope_id,
                function,
                starts_on,
                ends_on,
                ..
            } => {
                let scope = id(scope_id)?;
                let target_scope = tx
                    .access_scopes(tenant)
                    .await?
                    .into_iter()
                    .find(|s| s.id == scope && (s.kind == "work" || s.kind == "contract"))
                    .ok_or_else(unavailable_party)?;
                if !(access.administrator() && actor.mfa) {
                    let now = tx.now().await?;
                    if !access::permitted(&mut tx, tenant, actor.id, scope, AccessAction::View, now)
                        .await?
                    {
                        return Err(unavailable_party());
                    }
                }
                let professional = tx
                    .professional(tenant, id(professional_id)?, true)
                    .await?
                    .ok_or_else(unavailable_party)?;
                if professional.status != "active" {
                    return Err(inactive());
                }
                if function.requires_registration() && professional.registration.is_none() {
                    return Err(AuthError::new(
                        AuthErrorKind::InvalidInput,
                        "designation_requires_registration",
                        "Para designar responsável técnico, informe antes o conselho, o registro e a UF do profissional. Nada foi gravado.",
                    ));
                }
                let starts = civil(
                    starts_on,
                    "Informe o início da designação como data válida.",
                )?;
                let ends = match ends_on.trim() {
                    "" => None,
                    value => Some(civil(
                        value,
                        "Informe o fim da designação como data válida.",
                    )?),
                };
                if ends.is_some_and(|e| e < starts) {
                    return Err(input(
                        "O fim da designação não pode ser anterior ao início.",
                    ));
                }
                let designation = Uuid::new_v4();
                tx.designation_insert(
                    tenant,
                    designation,
                    scope,
                    professional.id,
                    function.as_str(),
                    starts,
                    ends,
                    actor.id,
                )
                .await?;
                protection::record(
                    &mut tx,
                    tenant,
                    actor.id,
                    AuditDraft::new(
                        "professional_designated",
                        "professional_designation",
                        Some(designation),
                    )
                    .versions(None, 1)
                    .scope(Some(scope))
                    .after("profissional", professional.name.as_str())
                    .after("funcao", function.label())
                    .after("referencia", target_scope.name.as_str())
                    .after("inicio", starts.format("%d/%m/%Y").to_string()),
                )
                .await?;
                format!(
                    "{} designado como {} em {}. A designação não dá acesso ao sistema; para acesso, convide a pessoa e conceda permissões.",
                    professional.name,
                    function.label().to_lowercase(),
                    target_scope.name
                )
            }
            PartyCommand::EndDesignation {
                designation_id,
                expected_version,
                ends_on,
                ..
            } => {
                let designation = tx
                    .designations(tenant, None, Some(id(designation_id)?))
                    .await?
                    .into_iter()
                    .next()
                    .ok_or_else(unavailable_party)?;
                if !(access.administrator() && actor.mfa) {
                    let now = tx.now().await?;
                    if !access::permitted(
                        &mut tx,
                        tenant,
                        actor.id,
                        designation.scope_id,
                        AccessAction::View,
                        now,
                    )
                    .await?
                    {
                        return Err(unavailable_party());
                    }
                }
                let ends = civil(ends_on, "Informe o fim da designação como data válida.")?;
                if designation.version != *expected_version {
                    return Err(stale());
                }
                if ends < designation.starts_on {
                    return Err(input(
                        "O fim da designação não pode ser anterior ao início.",
                    ));
                }
                if !tx
                    .designation_end(tenant, designation.id, designation.version, ends)
                    .await?
                {
                    return Err(stale());
                }
                protection::record(
                    &mut tx,
                    tenant,
                    actor.id,
                    AuditDraft::new(
                        "professional_designation_ended",
                        "professional_designation",
                        Some(designation.id),
                    )
                    .versions(Some(designation.version), designation.version + 1)
                    .scope(Some(designation.scope_id))
                    .after("fim", ends.format("%d/%m/%Y").to_string()),
                )
                .await?;
                "Designação encerrada. Ela continua no histórico da obra.".into()
            }
            PartyCommand::SetCapability {
                user_id,
                capability,
                granted,
                reason: why,
                ..
            } => {
                let why = reason(why)?;
                let user = id(user_id)?;
                let member = tx
                    .org_member(tenant, user)
                    .await?
                    .filter(|m| m.effective)
                    .ok_or_else(denied)?;
                if *granted && tx.quotation_responder_live(tenant, user).await? {
                    return Err(input(
                        "Esta pessoa responde por um fornecedor numa cotação em preparação ou aberta para propostas e não recebe permissão de cadastros agora. A restrição termina quando o recebimento de propostas é encerrado, quando a cotação é cancelada ou quando o convite dela é retirado ou declinado; se a cotação ainda está em preparação, retire o convite ou cancele a cotação.",
                    ));
                }
                let version = if *granted {
                    Some(
                        tx.party_capability_grant(
                            tenant,
                            user,
                            capability.as_str(),
                            &why,
                            actor.id,
                        )
                        .await?,
                    )
                } else {
                    tx.party_capability_revoke(tenant, user, capability.as_str(), &why, actor.id)
                        .await?
                };
                let Some(version) = version else {
                    return Err(input("Esta pessoa não tem essa permissão vigente."));
                };
                protection::record(
                    &mut tx,
                    tenant,
                    actor.id,
                    AuditDraft::new(
                        if *granted {
                            "party_capability_granted"
                        } else {
                            "party_capability_revoked"
                        },
                        "organization_capability",
                        Some(user),
                    )
                    .versions((version > 1).then_some(version - 1), version)
                    .reason(&why)
                    .after("pessoa", member.email.as_str())
                    .after("permissao", capability.label()),
                )
                .await?;
                format!(
                    "Permissão {} {} para {}.",
                    capability.label(),
                    if *granted { "concedida" } else { "retirada" },
                    member.email
                )
            }
            PartyCommand::ImportConfirm {
                text, preview_hash, ..
            } => {
                if !crypto::equal(&import_hash(key, tenant, actor.id, text), preview_hash) {
                    return Err(AuthError::new(
                        AuthErrorKind::Conflict,
                        "import_changed",
                        "O texto mudou desde a prévia. Confira a nova prévia antes de importar. Nada foi gravado.",
                    ));
                }
                // Cada CPF é conferido aqui, com a cota já cobrada por linha de pessoa física
                // e registro mascarado com o resultado. CPF já cadastrado recusa só a linha.
                let (rows, _) = rules::parse_import(text).map_err(input)?;
                let checked = import_check(&mut tx, tenant, rows, true).await?;
                let mut created = 0usize;
                let mut skipped = 0usize;
                let mut refused: Vec<String> = vec![];
                // Quem paga a cota tem um registro por CPF (até 30 por hora); quem é isento,
                // um registro da operação inteira.
                if exempt {
                    record_cpf_batch(
                        &mut tx,
                        tenant,
                        actor.id,
                        "Importação",
                        &checked,
                        preview_hash,
                    )
                    .await?;
                }
                for (row, state) in &checked {
                    let found = *state == Some(true);
                    if row.kind == PartyKind::Person && found {
                        refused.push(row.line.to_string());
                    }
                    if row.kind == PartyKind::Person && !exempt {
                        record_cpf_check(
                            &mut tx,
                            tenant,
                            actor.id,
                            &row.tax_id.display(false),
                            found_label(found),
                            "Cliente ou fornecedor",
                            &format!("Importação, linha {}", row.line),
                        )
                        .await?;
                    }
                    if found {
                        continue;
                    }
                    let new_id = Uuid::new_v4();
                    let fields = import_fields(row);
                    if tx
                        .party_insert(
                            tenant,
                            new_id,
                            row.kind.as_str(),
                            row.tax_id.as_str(),
                            &fields,
                            actor.id,
                        )
                        .await?
                    {
                        created += 1;
                        protection::record(
                            &mut tx,
                            tenant,
                            actor.id,
                            AuditDraft::new("party_created", "party", Some(new_id))
                                .versions(None, 1)
                                .after("tipo", row.kind.label())
                                .after("documento", row.tax_id.display(false))
                                .after("nome", fields.name.as_str())
                                .after("origem", "Importação"),
                        )
                        .await?;
                    } else {
                        // Passou a existir entre a prévia e a confirmação: não é sobrescrito.
                        skipped += 1;
                    }
                }
                protection::record(
                    &mut tx,
                    tenant,
                    actor.id,
                    AuditDraft::new("parties_imported", "party", None)
                        .after("criados", created)
                        .after("ja_existentes", skipped)
                        .after("cpf_conferidos", checks)
                        .after("recusadas_cpf", refused.len()),
                )
                .await?;
                format!(
                    "Importação concluída: {created} cadastros criados. Linhas já cadastradas ou com problema não foram gravadas{}.{}",
                    if skipped > 0 {
                        format!("; {skipped} passaram a existir durante a importação")
                    } else {
                        String::new()
                    },
                    if refused.is_empty() {
                        String::new()
                    } else {
                        format!(
                            " CPF já cadastrado nesta empresa, linha não gravada: {}.",
                            refused.join(", ")
                        )
                    }
                )
            }
            PartyCommand::Lookup { .. }
            | PartyCommand::LookupProfessional { .. }
            | PartyCommand::ImportPreview { .. } => unreachable!("consultas tratadas acima"),
        };
        let result = protection::OperationResult {
            message: message.clone(),
            subject: subject.map(|s| s.to_string()),
            replay_message: None,
            scope_id: None,
        };
        protection::finish_operation(&mut tx, tenant, &operation, &result, None, None, subject)
            .await?;
        if subject.is_some() {
            detail_party = subject.map(|s| s.to_string());
        }
        let query = PartiesQuery {
            party: detail_party,
            ..query.clone()
        };
        self.respond(
            tx,
            &actor,
            token,
            &query,
            &message,
            None,
            None,
            result.subject,
            replayed,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn respond(
        &self,
        mut tx: AuthTransaction,
        actor: &Actor,
        token: &str,
        query: &PartiesQuery,
        message: &str,
        lookup: Option<LookupResult>,
        import: Option<ImportPreview>,
        subject: Option<String>,
        replayed: bool,
    ) -> Result<PartiesResponse, AuthError> {
        let state = parties_state(&mut tx, actor, query, self.party_keys.as_deref()).await?;
        tx.commit().await?;
        Ok(PartiesResponse {
            state,
            csrf: self.csrf(token),
            message: message.into(),
            replayed,
            lookup,
            import,
            subject,
        })
    }

    /// Exportação dos cadastros da empresa com a mesma autorização da lista. Documento
    /// como texto: letras e zeros à esquerda do CNPJ preservados; CPF completo só com a
    /// permissão de dados pessoais; nenhuma informação bancária.
    pub async fn parties_export(
        &self,
        token: &str,
        organization_id: &str,
        context_version: i64,
    ) -> Result<String, AuthError> {
        self.limit("parties-export", token, 12, 60).await?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let access = checked(
            &mut tx,
            &actor,
            &PartiesContext {
                organization_id: organization_id.into(),
                context_version,
            },
            Mode::Read,
        )
        .await?;
        access.view()?;
        let tenant = access.tenant;
        let (rows, total) = tx
            .party_search(tenant, "", None, false, None, true, EXPORT_LIMIT, 0)
            .await?;
        if total > EXPORT_LIMIT {
            return Err(input(
                "A exportação aceita até 10 mil cadastros por arquivo. Fale com o suporte para exportar mais.",
            ));
        }
        let mut output = String::from(
            "Tipo\tDocumento\tNome\tNome fantasia\tCliente\tFornecedor\tSituação\tMunicípio\tUF\tCEP\r\n",
        );
        for p in &rows {
            output.push_str(&format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\r\n",
                kind_of(p).label(),
                tax_of(p)?.export(access.caps.personal_data),
                tsv(&p.name),
                tsv(p.trade_name.as_deref().unwrap_or_default()),
                if p.is_client { "Sim" } else { "Não" },
                if p.is_supplier { "Sim" } else { "Não" },
                if p.status == "active" {
                    "Ativo"
                } else {
                    "Inativo"
                },
                tsv(p.city.as_deref().unwrap_or_default()),
                p.uf.as_deref().unwrap_or_default(),
                p.cep.as_deref().unwrap_or_default(),
            ));
        }
        protection::record(
            &mut tx,
            tenant,
            actor.id,
            AuditDraft::new("parties_exported", "party", None)
                .after("linhas", rows.len())
                .after(
                    "cpf_completo",
                    if access.caps.personal_data {
                        "Sim"
                    } else {
                        "Não"
                    },
                ),
        )
        .await?;
        tx.commit().await?;
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_hash_changes_with_text_company_person_and_key() {
        let (tenant, actor) = (Uuid::new_v4(), Uuid::new_v4());
        let hash = |key: [u8; 32], t: Uuid, a: Uuid, text: &str| import_hash(&key, t, a, text);
        let base = hash([1; 32], tenant, actor, "a");
        assert_eq!(base, hash([1; 32], tenant, actor, "a"));
        assert_ne!(base, hash([1; 32], tenant, actor, "a "));
        assert_ne!(base, hash([1; 32], Uuid::new_v4(), actor, "a"));
        assert_ne!(base, hash([1; 32], tenant, Uuid::new_v4(), "a"));
        assert_ne!(base, hash([2; 32], tenant, actor, "a"));
    }

    #[test]
    fn cpf_commands_are_recognized_for_restriction_and_quota() {
        let context = PartiesContext {
            organization_id: String::new(),
            context_version: 0,
        };
        let lookup = |kind| PartyCommand::Lookup {
            context: context.clone(),
            kind,
            tax_id: String::new(),
        };
        assert!(carries_cpf(&lookup(PartyKind::Person)));
        assert!(!carries_cpf(&lookup(PartyKind::Company)));
        let professional = |cpf: &str| PartyCommand::LookupProfessional {
            context: context.clone(),
            professional: ProfessionalInput {
                cpf: cpf.into(),
                ..ProfessionalInput::default()
            },
        };
        assert!(carries_cpf(&professional("529.982.247-25")));
        assert!(!carries_cpf(&professional(" ")));
        let import = |text: &str| PartyCommand::ImportPreview {
            context: context.clone(),
            text: text.into(),
        };
        assert!(carries_cpf(&import(
            "tipo;documento;nome;nome_fantasia;papel\nPF;00000001910;Pessoa;;cliente"
        )));
        assert!(!carries_cpf(&import(
            "tipo;documento;nome;nome_fantasia;papel\nPJ;11222333000181;Empresa;;cliente"
        )));
    }

    #[test]
    fn party_changes_never_copy_contact_or_address_content() {
        let before = StoredParty {
            id: Uuid::new_v4(),
            kind: "person".into(),
            tax_id: "52998224725".into(),
            name: "Maria Fictícia".into(),
            trade_name: None,
            is_client: true,
            is_supplier: false,
            email: Some("maria@example.invalid".into()),
            phone: None,
            street: Some("Rua Fictícia".into()),
            number: None,
            complement: None,
            district: None,
            city: None,
            uf: None,
            cep: None,
            status: "active".into(),
            status_reason: None,
            version: 1,
            updated_at: Utc::now(),
        };
        let after = PartyFields {
            name: "Maria Fictícia".into(),
            search_key: "maria ficticia".into(),
            is_client: true,
            is_supplier: true,
            email: Some("outra@example.invalid".into()),
            street: Some("Avenida Fictícia".into()),
            ..PartyFields::default()
        };
        let draft = party_changes(&before, &after);
        let text = format!("{:?}{:?}", draft.before, draft.after);
        assert!(!text.contains("example.invalid") && !text.contains("Avenida"));
        assert!(!text.contains("52998224725") && text.contains("***.982.247-**"));
        assert!(text.contains("Cliente e fornecedor"));
    }
}
