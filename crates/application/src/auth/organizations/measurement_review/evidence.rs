//! A documentação é conferida no próprio escopo, não pela disponibilidade de um ID.
use super::*;
use canteiro_domain::{
    contracts::{ContractKind, ContractRegime},
    obligations::{ObligationKind, ObligationSpec, TechnicalActivity},
    parties::{PartyInput, PartyRole},
    work_diary::DiaryPhoto,
};
use canteiro_persistence::{
    commercial::CommercialKind,
    measurement_review::{StoredReviewDocument, StoredReviewPhoto},
    obligations::StoredObligationVersion,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct StoredInstrument {
    contract: Contract,
}

pub(super) async fn instrument(
    tx: &mut AuthTransaction,
    s: ReviewScope,
    version: i64,
) -> Result<Contract, AuthError> {
    let row = tx
        .commercial_version(
            s.tenant,
            CommercialKind::Contract,
            s.contract,
            s.contract,
            version,
        )
        .await?
        .ok_or_else(record_denied)?;
    let saved: StoredInstrument = decode(&row.payload)?;
    if saved.contract.tenant().as_uuid() != s.tenant
        || saved.contract.id().as_uuid() != s.contract
        || saved.contract.instrument_state() != InstrumentState::Formalized
    {
        return Err(record_denied());
    }
    // Designações acompanham a vigência aditada.
    super::super::formal_amendments::amended_contract(tx, saved.contract).await
}

pub(in crate::auth::organizations) fn direct(contract: &Contract) -> bool {
    contract.draft().regime == ContractRegime::DirectAdministration
}

pub(in crate::auth::organizations) fn contract_needs_consultant(contract: &Contract) -> bool {
    // Nessa modalidade há representante próprio. Nos demais contratos, a
    // presença de consultoria pode ser declarada com designação comprovada.
    contract.draft().kind == ContractKind::Supervision
}

pub(in crate::auth::organizations) fn verified_document(
    doc: StoredReviewDocument,
) -> Result<VerifiedDocument, AuthError> {
    Ok(VerifiedDocument {
        reference: EvidenceDocument {
            id: entity_id(doc.id)?,
            version: version(doc.version)?,
        },
        name: doc.name,
        sha256: doc.sha256,
    })
}

pub(super) async fn exact_document(
    tx: &mut AuthTransaction,
    scope: ReviewScope,
    reference: EvidenceDocument,
) -> Result<VerifiedDocument, AuthError> {
    let doc = tx
        .measurement_review_document(scope, reference.id.as_uuid(), reference.version.get())
        .await?
        .ok_or_else(|| {
            invalid("Escolha uma versão PDF do documento técnico da própria obra ou contrato.")
        })?;
    verified_document(doc)
}

pub(super) fn photo(row: StoredReviewPhoto) -> Result<ReviewPhoto, AuthError> {
    let original: DiaryPhoto = decode(&row.payload)?;
    if original.document_id.as_uuid() != row.document_id
        || original.document_version.get() != row.document_version
        || original.sha256 != row.sha256
    {
        return Err(AuthError::unavailable());
    }
    Ok(ReviewPhoto {
        reference: ReviewPhotoRef {
            diary: entity_id(row.diary_id)?,
            diary_version: version(row.diary_version)?,
            document: EvidenceDocument {
                id: original.document_id,
                version: original.document_version,
            },
        },
        captured_on: original.details.captured_on,
        diary_day: CivilDate::from_naive_date(row.diary_day)
            .map_err(|_| AuthError::unavailable())?,
        group: original.details.group,
        name: original.file_name,
        sha256: original.sha256,
    })
}

fn supports_role(activity: TechnicalActivity, role: CommissionRole) -> bool {
    match role {
        CommissionRole::Oversight => activity == TechnicalActivity::Inspection,
        CommissionRole::Consultant => matches!(
            activity,
            TechnicalActivity::Inspection | TechnicalActivity::Other
        ),
        CommissionRole::Contractor | CommissionRole::DirectExecution => {
            activity == TechnicalActivity::Execution
        }
    }
}

async fn professional(
    tx: &mut AuthTransaction,
    scope: ReviewScope,
    id: EntityId,
) -> Result<PartyInput, AuthError> {
    let row = tx
        .party_get(scope.tenant, id.as_uuid())
        .await?
        .ok_or_else(|| {
            invalid("O profissional da comissão deixou de estar cadastrado nesta empresa.")
        })?;
    let party: PartyInput = decode(&row.data)?;
    if !party.active
        || !party.roles.contains(&PartyRole::Professional)
        || party.professional.is_none()
    {
        return Err(invalid(
            "Vincule a responsabilidade a um profissional ativo e cadastrado.",
        ));
    }
    Ok(party)
}

fn confirmed_art(
    row: &StoredObligationVersion,
    scope: ReviewScope,
) -> Result<ObligationSpec, AuthError> {
    if !row.confirmed || row.scope_id != scope.work || row.replaced_by.is_some() {
        return Err(invalid(
            "Selecione responsabilidade confirmada, vigente e pertencente à obra.",
        ));
    }
    let spec: ObligationSpec = decode(&row.payload)?;
    if !matches!(spec.kind, ObligationKind::Art | ObligationKind::Rrt) {
        return Err(invalid(
            "Vincule a ART ou o RRT da função que será exercida nesta obra.",
        ));
    }
    spec.validate(true).map_err(|e| invalid(e.to_string()))?;
    Ok(spec)
}

pub(in crate::auth::organizations) async fn member(
    tx: &mut AuthTransaction,
    scope: ReviewScope,
    contract: &Contract,
    assignment: CommissionAssignment,
) -> Result<CommissionMember, AuthError> {
    let row = tx
        .obligation_current(scope.tenant, assignment.responsibility.as_uuid())
        .await?
        .ok_or_else(record_denied)?;
    if row.version != assignment.responsibility_version.get() {
        return Err(record_conflict());
    }
    let spec = confirmed_art(&row, scope)?;
    let dates = contract.draft().dates;
    let signed = dates.signed_on.ok_or_else(AuthError::unavailable)?;
    if !supports_role(spec.activity, assignment.role)
        || assignment.starts_on < dates.valid_from
        || assignment.ends_on > dates.valid_to
        || assignment.starts_on > assignment.ends_on
        || spec.valid_from > assignment.starts_on
        || spec.valid_until.is_some_and(|end| end < assignment.ends_on)
        || (spec.valid_from < signed && spec.exception.is_none())
    {
        return Err(invalid(
            "A responsabilidade precisa corresponder à função e cobrir toda a designação dentro da vigência contratual. Confira também a data de assinatura.",
        ));
    }
    let professional_id = spec.professional_id.ok_or_else(AuthError::unavailable)?;
    let party = professional(tx, scope, professional_id).await?;
    if !party.professional.as_ref().is_some_and(|p| {
        let council = p.council.trim().to_ascii_uppercase();
        p.effective_on(assignment.starts_on)
            && p.effective_on(assignment.ends_on)
            && match spec.kind {
                ObligationKind::Art => council.starts_with("CREA"),
                ObligationKind::Rrt => council.starts_with("CAU"),
                _ => false,
            }
    }) {
        return Err(invalid(
            "A habilitação do profissional não cobre a função e o período da designação.",
        ));
    }
    if let Some(account) = assignment.account {
        let email = tx
            .measurement_review_verified_email(scope.tenant, account.as_uuid())
            .await?
            .ok_or_else(|| invalid("Selecione a conta ativa e verificada da pessoa designada."))?;
        if !party
            .contacts
            .iter()
            .any(|c| c.email.trim().eq_ignore_ascii_case(email.trim()))
        {
            return Err(invalid(
                "A conta escolhida não corresponde aos contatos disponíveis no cadastro do profissional.",
            ));
        }
    }
    let responsibility_id = spec.document_id.ok_or_else(AuthError::unavailable)?;
    let responsibility_version =
        version(spec.document_version.ok_or_else(AuthError::unavailable)?)?;
    let document = tx
        .commercial_document_reference(
            scope.tenant,
            responsibility_id.as_uuid(),
            responsibility_version.get(),
        )
        .await?
        .ok_or_else(record_denied)?;
    if document.scope_id != scope.work
        || row.document_sha256.as_deref() != Some(document.sha256.as_str())
    {
        return Err(record_denied());
    }
    let appointment = exact_document(tx, scope, assignment.appointment).await?;
    if appointment.reference.id == responsibility_id {
        return Err(invalid(
            "Separe a designação da própria ART ou RRT na documentação da comissão.",
        ));
    }
    Ok(CommissionMember {
        professional: professional_id,
        name: party.name,
        responsibility_number: spec.number.clone(),
        responsibility_document: VerifiedDocument {
            reference: EvidenceDocument {
                id: responsibility_id,
                version: responsibility_version,
            },
            name: format!("{} {}", spec.kind.label(), spec.number),
            sha256: document.sha256,
        },
        assignment,
        appointment,
    })
}

pub(in crate::auth::organizations) async fn check_commission(
    tx: &mut AuthTransaction,
    s: ReviewScope,
    contract: &Contract,
    commission: &Commission,
    dates: (CivilDate, CivilDate, CivilDate),
) -> Result<(), AuthError> {
    if !commission.covers(dates.0, dates.1, dates.2) {
        return Err(invalid(ReviewError::Expired.to_string()));
    }
    for saved in &commission.members {
        let current = member(tx, s, contract, saved.assignment.clone()).await?;
        if current.professional != saved.professional
            || current.responsibility_document != saved.responsibility_document
            || current.appointment != saved.appointment
        {
            return Err(record_conflict());
        }
    }
    Ok(())
}

pub(in crate::auth::organizations) async fn responsibility_choices(
    tx: &mut AuthTransaction,
    s: ReviewScope,
    day: CivilDate,
) -> Result<Vec<ResponsibilityChoice>, AuthError> {
    let records = tx.obligation_list(s.tenant, &[s.work]).await?;
    let mut result = Vec::new();
    for row in records {
        let Ok(spec) = confirmed_art(&row, s) else {
            continue;
        };
        if !matches!(
            spec.activity,
            TechnicalActivity::Inspection | TechnicalActivity::Execution | TechnicalActivity::Other
        ) || day < spec.valid_from
            || spec.valid_until.is_some_and(|until| until < day)
        {
            continue;
        }
        let Some(id) = spec.professional_id else {
            continue;
        };
        let Ok(person) = professional(tx, s, id).await else {
            continue;
        };
        if !person.professional.is_some_and(|p| p.effective_on(day)) {
            continue;
        }
        result.push(ResponsibilityChoice {
            id: entity_id(row.obligation_id)?,
            version: version(row.version)?,
            name: person.name,
            activity: spec.activity,
            number: spec.number,
        });
    }
    Ok(result)
}
