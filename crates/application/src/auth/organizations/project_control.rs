//! #55 e #57. Revisões, solicitações, riscos, problemas e mudanças do projeto.
use super::{
    authorized_requests::entity,
    contract_start::today,
    documents::DocumentDownload,
    projects::{
        RecordAccess, operation_id, reason, record_conflict, record_denied, repeated_conflict,
    },
    *,
};
use canteiro_contracts::{maintenance::Target, project_control::*, reliability::ReliabilityScope};
use canteiro_domain::{
    CivilDate, EntityId,
    access::AccessAction,
    measurement_review::{EvidenceDocument, VerifiedDocument},
    project_control::*,
};
use canteiro_persistence::{notifications::NewNotice, project_control::ControlWrite};
use serde::de::DeserializeOwned;
use std::collections::BTreeSet;

fn failure(e: impl std::fmt::Display) -> AuthError {
    invalid(e.to_string())
}
fn read<T: DeserializeOwned>(raw: &str) -> Result<T, AuthError> {
    serde_json::from_str(raw).map_err(|_| AuthError::unavailable())
}
fn read_all<T: DeserializeOwned>(rows: Vec<String>) -> Result<Vec<T>, AuthError> {
    rows.iter().map(|r| read(r)).collect()
}
fn json<T: serde::Serialize>(value: &T) -> Result<String, AuthError> {
    serde_json::to_string(value).map_err(|_| AuthError::unavailable())
}
fn body<T: DeserializeOwned>(r: &ControlRecord) -> Result<T, AuthError> {
    r.read().ok_or_else(AuthError::unavailable)
}

/// Quem a pessoa é neste projeto. Uma concessão abre só o que ela cobre.
struct Standing {
    staff: bool,
    edits: bool,
    approves: bool,
    grants: Vec<GrantInput>,
}

impl Standing {
    async fn load(
        tx: &mut AuthTransaction,
        a: &RecordAccess,
        project: Uuid,
        records: &[ControlRecord],
    ) -> Result<Self, AuthError> {
        let now = tx.now().await?;
        let day = today(now)?;
        let staff = a.permits(project, AccessAction::View, now);
        let grants = if a.member_until.is_some_and(|end| end <= now) {
            vec![]
        } else {
            records
                .iter()
                .filter(|r| {
                    r.kind == RecordKind::Grant
                        && r.state == RecordState::Active
                        && r.holder.is_some_and(|h| h.as_uuid() == a.actor.id)
                        && r.due_on.is_some_and(|end| end >= day)
                })
                .map(body)
                .collect::<Result<_, _>>()?
        };
        Ok(Self {
            staff,
            edits: staff && a.permits(project, AccessAction::EditProject, now),
            approves: staff && a.permits(project, AccessAction::ApproveProjectScope, now),
            grants,
        })
    }

    /// Registros que esta pessoa pode ver.
    fn visible(
        &self,
        me: Uuid,
        records: Vec<ControlRecord>,
    ) -> Result<Vec<ControlRecord>, AuthError> {
        if self.staff {
            return Ok(records);
        }
        let mut designs = BTreeSet::new();
        for r in records.iter().filter(|r| r.kind == RecordKind::Design) {
            let input: DesignInput = body(r)?;
            if self
                .grants
                .iter()
                .any(|g| g.covers(r.id, &input.discipline))
            {
                designs.insert(r.id);
            }
        }
        let revisions = records
            .iter()
            .filter(|r| {
                r.kind == RecordKind::Revision
                    && matches!(r.state, RecordState::Issued | RecordState::Superseded)
                    && r.parent.is_some_and(|p| designs.contains(&p))
            })
            .map(|r| r.id)
            .collect::<BTreeSet<_>>();
        let mine = |r: &ControlRecord| {
            r.author.as_uuid() == me || r.holder.is_some_and(|h| h.as_uuid() == me)
        };
        Ok(records
            .into_iter()
            .filter(|r| match r.kind {
                RecordKind::Design => designs.contains(&r.id),
                RecordKind::Revision => revisions.contains(&r.id),
                RecordKind::Distribution => {
                    mine(r) && r.parent.is_some_and(|p| revisions.contains(&p))
                }
                RecordKind::Rfi => mine(r),
                _ => false,
            })
            .collect())
    }
}

struct Act<'a> {
    a: &'a RecordAccess,
    project: Uuid,
    operation: Uuid,
    fingerprint: &'a [u8],
    why: &'a str,
}

#[derive(Default)]
struct Fields {
    parent: Option<Uuid>,
    holder: Option<Uuid>,
    due_on: Option<CivilDate>,
    document: Option<VerifiedDocument>,
}

impl Act<'_> {
    async fn create(
        &self,
        tx: &mut AuthTransaction,
        kind: RecordKind,
        state: RecordState,
        fields: Fields,
        payload: &str,
    ) -> Result<Uuid, AuthError> {
        let id = Uuid::new_v4();
        let sequence = tx
            .project_next_sequence(self.a.tenant, self.project, kind.key())
            .await?;
        self.write(
            tx,
            id,
            1,
            kind,
            sequence,
            state,
            self.a.actor.id,
            fields,
            payload,
        )
        .await?;
        Ok(id)
    }

    /// Nova versão com os mesmos vínculos, salvo os campos informados.
    async fn advance(
        &self,
        tx: &mut AuthTransaction,
        r: &ControlRecord,
        state: RecordState,
        fields: Fields,
        payload: Option<String>,
    ) -> Result<Uuid, AuthError> {
        let id = r.id.as_uuid();
        let payload = match payload {
            Some(p) => p,
            None => json(&r.body)?,
        };
        let fields = Fields {
            parent: r.parent.map(|p| p.as_uuid()),
            holder: fields.holder.or(r.holder.map(|h| h.as_uuid())),
            due_on: fields.due_on.or(r.due_on),
            document: fields.document.or_else(|| r.document.clone()),
        };
        self.write(
            tx,
            id,
            r.version + 1,
            r.kind,
            r.sequence,
            state,
            r.author.as_uuid(),
            fields,
            &payload,
        )
        .await?;
        Ok(id)
    }

    #[allow(clippy::too_many_arguments)]
    async fn write(
        &self,
        tx: &mut AuthTransaction,
        id: Uuid,
        version: i64,
        kind: RecordKind,
        sequence: i64,
        state: RecordState,
        author: Uuid,
        fields: Fields,
        payload: &str,
    ) -> Result<(), AuthError> {
        tx.project_record_insert(&ControlWrite {
            tenant: self.a.tenant,
            project: self.project,
            id,
            version,
            kind: kind.key(),
            sequence,
            state: state.key(),
            parent: fields.parent,
            author,
            holder: fields.holder,
            due_on: fields.due_on.map(CivilDate::as_naive_date),
            document: fields.document.map(|d| {
                (
                    d.reference.id.as_uuid(),
                    d.reference.version.get(),
                    d.sha256,
                )
            }),
            payload,
            actor: self.a.actor.id,
            operation: self.operation,
            fingerprint: self.fingerprint,
            reason: self.why,
        })
        .await?;
        Ok(())
    }

    async fn file(
        &self,
        tx: &mut AuthTransaction,
        reference: EvidenceDocument,
    ) -> Result<VerifiedDocument, AuthError> {
        read_all::<VerifiedDocument>(tx.scope_files(self.a.tenant, self.project).await?)?
            .into_iter()
            .find(|d| d.reference == reference)
            .ok_or_else(|| invalid("Selecione um arquivo guardado neste projeto, em Documentos."))
    }
}

fn at(
    records: &[ControlRecord],
    kind: RecordKind,
    target: Target,
) -> Result<&ControlRecord, AuthError> {
    let r = one(records, kind, target.id)?;
    if r.version != target.expected_version {
        return Err(record_conflict());
    }
    Ok(r)
}
fn one(
    records: &[ControlRecord],
    kind: RecordKind,
    id: EntityId,
) -> Result<&ControlRecord, AuthError> {
    records
        .iter()
        .find(|r| r.id == id && r.kind == kind)
        .ok_or_else(record_denied)
}
fn passage(r: &ControlRecord, allowed: bool) -> Result<(), AuthError> {
    if allowed {
        Ok(())
    } else {
        Err(invalid(format!(
            "{} está em \"{}\" e não aceita esta ação.",
            r.kind.label(),
            r.state.label()
        )))
    }
}
fn allow(ok: bool) -> Result<(), AuthError> {
    if ok { Ok(()) } else { Err(record_denied()) }
}

struct Outcome {
    id: Uuid,
    note: String,
    notify: Vec<(Uuid, Option<CivilDate>)>,
}

impl AuthService {
    pub async fn control_execute(
        &self,
        token: &str,
        command: ControlCommand,
    ) -> Result<ControlReceipt, AuthError> {
        self.limit("project-control", token, 60, 60).await?;
        let operation = operation_id(&command.operation_key)?;
        let why = reason(&command.reason)?;
        let fingerprint = crypto::hash("project-control-v1", &json(&command)?);
        let (mut tx, a) = self.record_access(token, Some(&command.context)).await?;
        let a = a.ok_or_else(record_denied)?;
        let project = command.project.as_uuid();
        tx.project_record_lock(a.tenant, project).await?;
        let records = read_all::<ControlRecord>(tx.project_records(a.tenant, project).await?)?;
        let who = Standing::load(&mut tx, &a, project, &records).await?;
        allow(who.staff || !who.grants.is_empty())?;
        if let Some((actor, print, id)) = tx.project_record_operation(a.tenant, operation).await? {
            if actor != a.actor.id || print != fingerprint {
                return Err(repeated_conflict());
            }
            tx.commit().await?;
            return Ok(ControlReceipt {
                id: entity(id)?,
                repeated: true,
            });
        }
        let records = who.visible(a.actor.id, records)?;
        let act = Act {
            a: &a,
            project,
            operation,
            fingerprint: &fingerprint,
            why,
        };
        let done = record(&mut tx, &act, &who, &records, &command.change).await?;
        self.locked(&mut tx, token).await?;
        let mut told = BTreeSet::from([a.actor.id]);
        for (person, due) in done.notify {
            if told.insert(person) {
                tx.user_notice_send(&NewNotice {
                    tenant: a.tenant,
                    recipient: person,
                    event: Uuid::new_v4(),
                    kind: "project_record",
                    scope: project,
                    target: done.id,
                    due: due.map(CivilDate::as_naive_date),
                    essential: true,
                })
                .await?;
            }
        }
        tx.org_audit(
            a.tenant,
            a.actor.id,
            "projeto_registrado",
            Some(done.id),
            &done.note,
        )
        .await?;
        tx.commit().await?;
        Ok(ControlReceipt {
            id: entity(done.id)?,
            repeated: false,
        })
    }

    pub async fn control_page(
        &self,
        token: &str,
        context: Option<&ReliabilityScope>,
        selected: Option<(EntityId, Option<EntityId>)>,
    ) -> Result<ControlPage, AuthError> {
        self.limit("project-control-page", token, 120, 60).await?;
        let (mut tx, access) = self.record_access(token, context).await?;
        let mut page = ControlPage {
            context: None,
            csrf: self.csrf(token),
            organization: String::new(),
            projects: vec![],
            detail: None,
        };
        let Some(a) = access else {
            if selected.is_some() {
                return Err(record_denied());
            }
            tx.commit().await?;
            return Ok(page);
        };
        page.context = Some(a.context.clone());
        page.organization.clone_from(&a.organization_name);
        let now = tx.now().await?;
        let mut projects = a
            .snapshot
            .scopes
            .iter()
            .filter(|s| s.kind == "project" && a.permits(s.id, AccessAction::View, now))
            .map(|s| (s.id, s.name.clone()))
            .collect::<Vec<_>>();
        for shared in tx.project_shared_with(a.tenant, a.actor.id).await? {
            if !projects.iter().any(|p| p.0 == shared.0) {
                projects.push(shared);
            }
        }
        for (id, name) in projects {
            page.projects.push((entity(id)?, name));
        }
        if let Some((project, record)) = selected {
            let label = page
                .projects
                .iter()
                .find(|p| p.0 == project)
                .map(|p| p.1.clone())
                .ok_or_else(record_denied)?;
            page.detail = Some(detail(&mut tx, &a, project, label, record).await?);
        }
        tx.commit().await?;
        Ok(page)
    }

    /// Arquivo exato da revisão, para quem a consulta agora. O vínculo não gera
    /// endereço público: cada abertura confere a sessão e a concessão.
    pub async fn control_file(
        &self,
        token: &str,
        project: EntityId,
        revision: EntityId,
    ) -> Result<DocumentDownload, AuthError> {
        self.limit("project-file", token, 60, 60).await?;
        let (mut tx, a) = self.record_access(token, None).await?;
        let a = a.ok_or_else(record_denied)?;
        let records =
            read_all::<ControlRecord>(tx.project_records(a.tenant, project.as_uuid()).await?)?;
        let who = Standing::load(&mut tx, &a, project.as_uuid(), &records).await?;
        let records = who.visible(a.actor.id, records)?;
        let r = one(&records, RecordKind::Revision, revision)?;
        let file = r.document.as_ref().ok_or_else(record_denied)?;
        let row = tx
            .document_version(
                a.tenant,
                file.reference.id.as_uuid(),
                file.reference.version.get(),
            )
            .await?
            .filter(|d| d.sha256 == file.sha256)
            .ok_or_else(record_denied)?;
        tx.org_audit(
            a.tenant,
            a.actor.id,
            "revisao_consultada",
            Some(revision.as_uuid()),
            "Arquivo da revisão aberto.",
        )
        .await?;
        tx.commit().await?;
        Ok(DocumentDownload {
            content: row.content,
            sha256: row.sha256,
            content_type: row.content_type,
            file_name: row.file_name,
            preview: false,
        })
    }
}

#[allow(clippy::too_many_lines)]
async fn record(
    tx: &mut AuthTransaction,
    act: &Act<'_>,
    who: &Standing,
    records: &[ControlRecord],
    change: &ControlChange,
) -> Result<Outcome, AuthError> {
    use RecordState as S;
    let day = today(tx.now().await?)?;
    let me = act.a.actor.id;
    let quiet = |id, note: String| Outcome {
        id,
        note,
        notify: vec![],
    };
    let member = |person: EntityId, now| {
        act.a.snapshot.permits(
            person.as_uuid(),
            act.project,
            AccessAction::View,
            super::access::zero(),
            now,
        )
    };
    let now = tx.now().await?;
    // Responsável precisa enxergar o projeto para cumprir a tarefa.
    let responsible = |person: EntityId| {
        if member(person, now) {
            Ok(person.as_uuid())
        } else {
            Err(invalid(
                "Escolha um responsável que já consulta este projeto.",
            ))
        }
    };
    let holds = |r: &ControlRecord| r.holder.is_some_and(|h| h.as_uuid() == me);
    Ok(match change {
        ControlChange::Design { design, input } => {
            allow(who.edits)?;
            input.validate().map_err(failure)?;
            let taken = records.iter().any(|r| {
                r.kind == RecordKind::Design
                    && Some(r.id) != design.map(|d| d.id)
                    && r.read::<DesignInput>().is_some_and(|d| {
                        d.code.trim().to_lowercase() == input.code.trim().to_lowercase()
                    })
            });
            if taken {
                return Err(invalid(
                    "Já existe um documento com este código no projeto.",
                ));
            }
            let id = match design {
                Some(target) => {
                    let r = at(records, RecordKind::Design, *target)?;
                    act.advance(tx, r, S::Active, Fields::default(), Some(json(input)?))
                        .await?
                }
                None => {
                    act.create(
                        tx,
                        RecordKind::Design,
                        S::Active,
                        Fields::default(),
                        &json(input)?,
                    )
                    .await?
                }
            };
            quiet(id, format!("Documento {} registrado.", input.code.trim()))
        }
        ControlChange::Revision {
            design,
            revision,
            input,
            file,
        } => {
            allow(who.edits)?;
            input.validate().map_err(failure)?;
            one(records, RecordKind::Design, *design)?;
            let document = Some(act.file(tx, *file).await?);
            let same = records.iter().any(|r| {
                r.kind == RecordKind::Revision
                    && r.parent == Some(*design)
                    && Some(r.id) != revision.map(|t| t.id)
                    && r.read::<RevisionInput>().is_some_and(|v| {
                        v.label.trim().to_lowercase() == input.label.trim().to_lowercase()
                    })
            });
            if same {
                return Err(invalid(
                    "Este documento já tem uma revisão com esta identificação.",
                ));
            }
            let id = match revision {
                Some(target) => {
                    let r = at(records, RecordKind::Revision, *target)?;
                    passage(
                        r,
                        matches!(r.state, S::Drafting | S::Returned) && r.author.as_uuid() == me,
                    )?;
                    act.advance(
                        tx,
                        r,
                        S::Drafting,
                        Fields {
                            document,
                            ..Fields::default()
                        },
                        Some(json(input)?),
                    )
                    .await?
                }
                None => {
                    act.create(
                        tx,
                        RecordKind::Revision,
                        S::Drafting,
                        Fields {
                            parent: Some(design.as_uuid()),
                            document,
                            ..Fields::default()
                        },
                        &json(input)?,
                    )
                    .await?
                }
            };
            quiet(id, format!("Revisão {} em elaboração.", input.label.trim()))
        }
        ControlChange::MoveRevision { revision, to } => {
            let decides = matches!(to, S::Approved | S::Returned);
            if decides {
                require_mfa(&act.a.actor)?;
                allow(who.approves)?;
            } else {
                allow(who.edits)?;
            }
            let r = at(records, RecordKind::Revision, *revision)?;
            passage(
                r,
                matches!(
                    (r.state, to),
                    (S::Drafting, S::Reviewing)
                        | (S::Reviewing, S::Approved | S::Returned)
                        | (S::Approved, S::Issued)
                ),
            )?;
            if *to == S::Approved && r.author.as_uuid() == me {
                return Err(invalid("Quem elaborou a revisão não a aprova."));
            }
            let mut notify = vec![];
            if *to == S::Issued {
                // Quem usa a revisão anterior precisa saber que ela foi substituída.
                for old in records.iter().filter(|o| {
                    o.kind == RecordKind::Revision && o.parent == r.parent && o.state == S::Issued
                }) {
                    act.advance(tx, old, S::Superseded, Fields::default(), None)
                        .await?;
                    notify.extend(
                        records
                            .iter()
                            .filter(|d| {
                                d.kind == RecordKind::Distribution && d.parent == Some(old.id)
                            })
                            .filter_map(|d| d.holder.map(|h| (h.as_uuid(), None))),
                    );
                }
            } else if decides {
                notify.push((r.author.as_uuid(), None));
            }
            let id = act.advance(tx, r, *to, Fields::default(), None).await?;
            Outcome {
                id,
                note: format!("Revisão: {}.", to.label()),
                notify,
            }
        }
        ControlChange::Distribute {
            revision,
            recipients,
        } => {
            allow(who.edits)?;
            let r = one(records, RecordKind::Revision, *revision)?;
            passage(r, r.state == S::Issued)?;
            let design = one(
                records,
                RecordKind::Design,
                r.parent.ok_or_else(AuthError::unavailable)?,
            )?;
            let discipline = body::<DesignInput>(design)?.discipline;
            let people = recipients.iter().copied().collect::<BTreeSet<_>>();
            if people.is_empty() || people.len() > 100 {
                return Err(invalid(
                    "Escolha de uma a 100 pessoas para receber a revisão.",
                ));
            }
            let mut notify = vec![];
            let mut last = r.id.as_uuid();
            for person in people {
                let granted = records.iter().any(|g| {
                    g.kind == RecordKind::Grant
                        && g.state == S::Active
                        && g.holder == Some(person)
                        && g.due_on.is_some_and(|end| end >= day)
                        && g.read::<GrantInput>()
                            .is_some_and(|i| i.covers(design.id, &discipline))
                });
                if !granted && !member(person, now) {
                    return Err(invalid(
                        "Conceda antes a consulta desta disciplina ou documento a quem não participa do projeto.",
                    ));
                }
                if records.iter().any(|d| {
                    d.kind == RecordKind::Distribution
                        && d.parent == Some(r.id)
                        && d.holder == Some(person)
                }) {
                    continue;
                }
                last = act
                    .create(
                        tx,
                        RecordKind::Distribution,
                        S::Sent,
                        Fields {
                            parent: Some(r.id.as_uuid()),
                            holder: Some(person.as_uuid()),
                            document: r.document.clone(),
                            ..Fields::default()
                        },
                        "{}",
                    )
                    .await?;
                notify.push((person.as_uuid(), None));
            }
            if notify.is_empty() {
                return Err(invalid("Estas pessoas já receberam esta revisão."));
            }
            Outcome {
                id: last,
                note: format!("Revisão distribuída a {} pessoa(s).", notify.len()),
                notify,
            }
        }
        ControlChange::Acknowledge { distribution } => {
            let r = at(records, RecordKind::Distribution, *distribution)?;
            allow(holds(r))?;
            passage(r, r.state == S::Sent)?;
            let id = act
                .advance(tx, r, S::Acknowledged, Fields::default(), None)
                .await?;
            quiet(id, "Recebimento da revisão confirmado.".into())
        }
        ControlChange::Grant { user, until, input } => {
            require_mfa(&act.a.actor)?;
            allow(who.edits)?;
            input.validate(*until, day).map_err(failure)?;
            for design in &input.designs {
                one(records, RecordKind::Design, *design)?;
            }
            let id = act
                .create(
                    tx,
                    RecordKind::Grant,
                    S::Active,
                    Fields {
                        holder: Some(user.as_uuid()),
                        due_on: Some(*until),
                        ..Fields::default()
                    },
                    &json(input)?,
                )
                .await?;
            Outcome {
                id,
                note: format!("Consulta limitada concedida até {until}."),
                notify: vec![(user.as_uuid(), Some(*until))],
            }
        }
        ControlChange::Revoke { grant } => {
            require_mfa(&act.a.actor)?;
            allow(who.edits)?;
            let r = at(records, RecordKind::Grant, *grant)?;
            passage(r, r.state == S::Active)?;
            let id = act
                .advance(tx, r, S::Revoked, Fields::default(), None)
                .await?;
            quiet(id, "Concessão revogada.".into())
        }
        ControlChange::Rfi {
            responsible: person,
            due_on,
            input,
        } => {
            input.validate(*due_on, day).map_err(failure)?;
            if let Some(revision) = input.revision {
                one(records, RecordKind::Revision, revision)?;
            }
            let holder = if who.staff {
                responsible(*person)?
            } else {
                // Quem consulta por concessão pergunta a quem elaborou a revisão.
                let author = input
                    .revision
                    .and_then(|id| records.iter().find(|r| r.id == id))
                    .map(|r| r.author)
                    .ok_or_else(|| invalid("Indique a revisão sobre a qual é a dúvida."))?;
                if author != *person {
                    return Err(invalid("Encaminhe a pergunta a quem elaborou a revisão."));
                }
                person.as_uuid()
            };
            let id = act
                .create(
                    tx,
                    RecordKind::Rfi,
                    S::Open,
                    Fields {
                        holder: Some(holder),
                        due_on: Some(*due_on),
                        ..Fields::default()
                    },
                    &json(input)?,
                )
                .await?;
            Outcome {
                id,
                note: format!("Solicitação técnica aberta, com prazo em {due_on}."),
                notify: vec![(holder, Some(*due_on))],
            }
        }
        ControlChange::Answer {
            rfi,
            answer,
            affects_scope,
        } => {
            validate_answer(answer).map_err(failure)?;
            let r = at(records, RecordKind::Rfi, *rfi)?;
            allow(holds(r) || who.edits)?;
            passage(r, r.state == S::Open)?;
            let mut input: RfiInput = body(r)?;
            input.answer = Some(answer.trim().to_owned());
            input.change = None;
            if *affects_scope {
                allow(who.staff)?;
                let opened = ChangeInput {
                    title: format!("Decisão da solicitação {}", r.sequence),
                    motive: input.question.trim().chars().take(2_000).collect(),
                    scope_effect: answer.trim().chars().take(2_000).collect(),
                    days: 0,
                    cost: None,
                    documents_effect: String::new(),
                    origin: Some(r.id),
                    proposal: None,
                };
                let id = act
                    .create(
                        tx,
                        RecordKind::Change,
                        S::Draft,
                        Fields::default(),
                        &json(&opened)?,
                    )
                    .await?;
                input.change = Some(entity(id)?);
            }
            let id = act
                .advance(tx, r, S::Answered, Fields::default(), Some(json(&input)?))
                .await?;
            Outcome {
                id,
                note: if *affects_scope {
                    "Solicitação respondida. Uma mudança foi aberta para decisão; o contrato não mudou."
                } else {
                    "Solicitação respondida."
                }
                .into(),
                notify: vec![(r.author.as_uuid(), None)],
            }
        }
        ControlChange::MoveRfi { rfi, to } => {
            let r = at(records, RecordKind::Rfi, *rfi)?;
            allow(r.author.as_uuid() == me || who.edits)?;
            passage(
                r,
                matches!((r.state, to), (S::Answered, S::Open | S::Closed)),
            )?;
            let id = act.advance(tx, r, *to, Fields::default(), None).await?;
            Outcome {
                id,
                note: format!("Solicitação técnica: {}.", to.label()),
                notify: if *to == S::Open {
                    r.holder
                        .map(|h| (h.as_uuid(), r.due_on))
                        .into_iter()
                        .collect()
                } else {
                    vec![]
                },
            }
        }
        ControlChange::LinkRevision {
            revision,
            kind,
            target,
        } => {
            allow(who.edits)?;
            let r = one(records, RecordKind::Revision, *revision)?;
            let usable = usable(tx, act.a, act.project, None).await?;
            allow(
                usable
                    .iter()
                    .any(|u| u.kind == *kind && u.target == *target),
            )?;
            if !tx
                .project_link_insert(
                    act.a.tenant,
                    r.id.as_uuid(),
                    kind.key(),
                    target.as_uuid(),
                    me,
                    act.operation,
                )
                .await?
            {
                return Err(record_conflict());
            }
            quiet(
                r.id.as_uuid(),
                format!("Revisão vinculada a {}.", kind.label()),
            )
        }
        ControlChange::Risk {
            risk,
            responsible: person,
            due_on,
            input,
        } => {
            allow(who.edits)?;
            input.validate().map_err(failure)?;
            let holder = responsible(*person)?;
            let fields = Fields {
                holder: Some(holder),
                due_on: Some(*due_on),
                ..Fields::default()
            };
            let id = match risk {
                Some(target) => {
                    let r = at(records, RecordKind::Risk, *target)?;
                    passage(r, r.state == S::Open)?;
                    act.advance(tx, r, S::Open, fields, Some(json(input)?))
                        .await?
                }
                None => {
                    act.create(tx, RecordKind::Risk, S::Open, fields, &json(input)?)
                        .await?
                }
            };
            Outcome {
                id,
                note: "Risco registrado. A avaliação não gera custo realizado.".into(),
                notify: vec![(holder, Some(*due_on))],
            }
        }
        ControlChange::MoveRisk { risk, to } => {
            let r = at(records, RecordKind::Risk, *risk)?;
            allow(who.edits || (who.staff && holds(r)))?;
            passage(
                r,
                r.state == S::Open && matches!(to, S::Occurred | S::Closed),
            )?;
            let id = act.advance(tx, r, *to, Fields::default(), None).await?;
            quiet(id, format!("Risco: {}.", to.label()))
        }
        ControlChange::Issue {
            issue,
            responsible: person,
            due_on,
            input,
        } => {
            allow(who.edits)?;
            input.validate(day).map_err(failure)?;
            if let Some(risk) = input.risk {
                one(records, RecordKind::Risk, risk)?;
            }
            let holder = responsible(*person)?;
            let fields = Fields {
                holder: Some(holder),
                due_on: Some(*due_on),
                ..Fields::default()
            };
            let id = match issue {
                Some(target) => {
                    let r = at(records, RecordKind::Issue, *target)?;
                    passage(r, r.state == S::Open)?;
                    act.advance(tx, r, S::Open, fields, Some(json(input)?))
                        .await?
                }
                None => {
                    act.create(tx, RecordKind::Issue, S::Open, fields, &json(input)?)
                        .await?
                }
            };
            Outcome {
                id,
                note: "Problema registrado com ação e responsável.".into(),
                notify: vec![(holder, Some(*due_on))],
            }
        }
        ControlChange::MoveIssue {
            issue,
            to,
            evidence,
        } => {
            let r = at(records, RecordKind::Issue, *issue)?;
            allow(who.edits || (who.staff && holds(r)))?;
            passage(
                r,
                matches!(
                    (r.state, to),
                    (S::Open, S::Resolved) | (S::Resolved, S::Open)
                ),
            )?;
            let document = proof(tx, act, RecordKind::Issue, *to, *evidence).await?;
            let id = act
                .advance(
                    tx,
                    r,
                    *to,
                    Fields {
                        document,
                        ..Fields::default()
                    },
                    None,
                )
                .await?;
            quiet(id, format!("Problema: {}.", to.label()))
        }
        ControlChange::Change { change, input } => {
            allow(who.edits)?;
            input.validate().map_err(failure)?;
            if let Some(origin) = input.origin
                && !records.iter().any(|r| {
                    r.id == origin
                        && matches!(
                            r.kind,
                            RecordKind::Rfi | RecordKind::Risk | RecordKind::Issue
                        )
                })
            {
                return Err(record_denied());
            }
            if input.proposal.is_some() {
                return Err(invalid(
                    "Informe a proposta contratual ao implantar a mudança aprovada.",
                ));
            }
            let id = match change {
                Some(target) => {
                    let r = at(records, RecordKind::Change, *target)?;
                    passage(
                        r,
                        matches!(r.state, S::Draft | S::Returned) && r.author.as_uuid() == me,
                    )?;
                    act.advance(tx, r, S::Draft, Fields::default(), Some(json(input)?))
                        .await?
                }
                None => {
                    act.create(
                        tx,
                        RecordKind::Change,
                        S::Draft,
                        Fields::default(),
                        &json(input)?,
                    )
                    .await?
                }
            };
            quiet(id, "Mudança em rascunho.".into())
        }
        ControlChange::MoveChange {
            change,
            to,
            evidence,
            proposal,
        } => {
            let decides = matches!(to, S::Approved | S::Rejected | S::Returned);
            if decides {
                require_mfa(&act.a.actor)?;
                allow(who.approves)?;
            } else {
                allow(who.edits)?;
            }
            let r = at(records, RecordKind::Change, *change)?;
            passage(
                r,
                matches!(
                    (r.state, to),
                    (S::Draft, S::Submitted)
                        | (S::Submitted, S::Approved | S::Rejected | S::Returned)
                        | (S::Approved, S::Implemented)
                ),
            )?;
            if decides && r.author.as_uuid() == me {
                return Err(invalid("Quem propôs a mudança não a decide."));
            }
            let document = proof(tx, act, RecordKind::Change, *to, *evidence).await?;
            let mut payload = None;
            if *to == S::Implemented {
                let mut input: ChangeInput = body(r)?;
                input.proposal = *proposal;
                let formal = match proposal {
                    Some(p) => tx
                        .project_proposal_formalized(act.a.tenant, act.project, p.as_uuid())
                        .await?
                        .ok_or_else(record_denied)?,
                    None => false,
                };
                if input.needs_instrument() && !formal {
                    return Err(invalid(
                        "Esta mudança tem efeito em prazo ou custo. Formalize o aditivo e indique a proposta antes de implantar.",
                    ));
                }
                payload = Some(json(&input)?);
            }
            let id = act
                .advance(
                    tx,
                    r,
                    *to,
                    Fields {
                        document,
                        ..Fields::default()
                    },
                    payload,
                )
                .await?;
            Outcome {
                id,
                note: format!(
                    "Mudança de projeto: {}. Contrato, prazo e valor seguem o próprio aditivo.",
                    to.label()
                ),
                notify: if decides {
                    vec![(r.author.as_uuid(), None)]
                } else {
                    vec![]
                },
            }
        }
    })
}

async fn proof(
    tx: &mut AuthTransaction,
    act: &Act<'_>,
    kind: RecordKind,
    to: RecordState,
    evidence: Evidence,
) -> Result<Option<VerifiedDocument>, AuthError> {
    match evidence {
        Some(reference) => act.file(tx, reference).await.map(Some),
        None if evidence_required(kind, to) => Err(invalid(
            "Anexe a evidência guardada neste projeto antes de concluir.",
        )),
        None => Ok(None),
    }
}

async fn usable(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    project: Uuid,
    revision: Option<Uuid>,
) -> Result<Vec<RevisionLinkView>, AuthError> {
    let now = tx.now().await?;
    let works = a
        .snapshot
        .scopes
        .iter()
        .filter(|s| s.kind == "work" && a.permits(s.id, AccessAction::View, now))
        .map(|s| s.id)
        .collect::<Vec<_>>();
    read_all(
        tx.project_usable(a.tenant, project, &works, revision)
            .await?,
    )
}

/// Retira a avaliação financeira de quem não participa da gestão do projeto.
fn hide_values(records: &mut [ControlRecord]) {
    for r in records {
        let field = match r.kind {
            RecordKind::Risk => "exposure",
            RecordKind::Change => "cost",
            _ => continue,
        };
        if let Some(map) = r.body.as_object_mut() {
            map.insert(field.into(), serde_json::Value::Null);
        }
    }
}

async fn detail(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    project: EntityId,
    label: String,
    selected: Option<EntityId>,
) -> Result<ControlDetail, AuthError> {
    let id = project.as_uuid();
    let records = read_all::<ControlRecord>(tx.project_records(a.tenant, id).await?)?;
    let who = Standing::load(tx, a, id, &records).await?;
    allow(who.staff || !who.grants.is_empty())?;
    let mut records = who.visible(a.actor.id, records)?;
    let now = tx.now().await?;
    let sees_values = who.edits || who.approves;
    if !sees_values {
        hide_values(&mut records);
    }
    let mut steps = vec![];
    let mut links = vec![];
    if let Some(record) = selected {
        let r = records
            .iter()
            .find(|r| r.id == record)
            .ok_or_else(record_denied)?;
        if who.staff {
            steps = read_all(tx.project_record_steps(a.tenant, record.as_uuid()).await?)?;
            if r.kind == RecordKind::Revision {
                links = usable(tx, a, id, Some(record.as_uuid())).await?;
            }
        }
    }
    let people = if who.staff {
        tx.member_choices(a.tenant).await?
    } else {
        vec![]
    };
    let mut choices = Vec::new();
    for (person, email) in people {
        let sees = a
            .snapshot
            .permits(person, id, AccessAction::View, super::access::zero(), now);
        // Para conceder consulta, quem edita escolhe qualquer pessoa da empresa.
        if sees || who.edits {
            choices.push((entity(person)?, email));
        }
    }
    if !who.staff {
        for r in records.iter().filter(|r| r.kind == RecordKind::Revision) {
            if !choices.iter().any(|c| c.0 == r.author) {
                choices.push((r.author, r.author_email.clone()));
            }
        }
    }
    Ok(ControlDetail {
        project,
        label,
        today: today(now)?,
        me: entity(a.actor.id)?,
        external: !who.staff,
        may_edit: who.edits,
        may_approve: who.approves && a.actor.mfa,
        sees_values,
        records,
        selected,
        steps,
        links,
        usable: if who.edits {
            usable(tx, a, id, None).await?
        } else {
            vec![]
        },
        people: choices,
        files: if who.staff {
            read_all(tx.scope_files(a.tenant, id).await?)?
        } else {
            vec![]
        },
    })
}
