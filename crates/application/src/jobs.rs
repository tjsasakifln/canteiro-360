//! Consumidor da saída transacional. Cada mensagem é processada no contexto da sua
//! empresa, com reserva por prazo, tentativas limitadas e entrega deduplicada no destino.
//!
//! Garantias para os próximos módulos:
//! - o fato e a mensagem são gravados na mesma transação (`protection::notify` ou
//!   `AuthTransaction::outbox_enqueue`); se o envio falhar, a mensagem continua pendente;
//! - a entrega usa a identificação da mensagem como chave no destino, então reexecutar
//!   após uma queda entre entregar e confirmar não duplica o aviso;
//! - falhas temporárias voltam para a fila com espera crescente; esgotadas as tentativas,
//!   a mensagem fica como não entregue e a falha é auditada separadamente do fato.
use crate::auth::organizations::{InboxGate, notice_body, notice_title, sweep_tenant};
use canteiro_persistence::{
    auth::{AuthStoreError, AuthTransaction},
    history::{ClaimedMessage, OutboxWorker},
};
use serde::Deserialize;
use std::future::Future;
use uuid::Uuid;

/// Tentativas antes de marcar a comunicação como não entregue.
pub const MAX_ATTEMPTS: i32 = 5;
/// Prazo de reserva de uma mensagem por um consumidor.
pub const LEASE_SECONDS: i32 = 60;

#[derive(Clone, Copy, Debug)]
pub struct DispatcherConfig {
    pub batch: i32,
    pub lease_seconds: i32,
    pub max_attempts: i32,
    /// Empresas por página na varredura da caixa de pendências.
    pub sweep_page: i32,
}
impl Default for DispatcherConfig {
    fn default() -> Self {
        Self {
            batch: 50,
            lease_seconds: LEASE_SECONDS,
            max_attempts: MAX_ATTEMPTS,
            sweep_page: 200,
        }
    }
}

/// Aviso pronto para entrega, já com texto em português.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub tenant: Uuid,
    pub message_id: Uuid,
    pub recipient: Uuid,
    pub title: String,
    pub body: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeliveryFailure {
    /// O destino não respondeu; tentar de novo mais tarde.
    Unavailable,
    /// O destino recusou o conteúdo; repetir não resolve.
    Rejected,
}

/// Destino de entrega. Implementações devem ser idempotentes por `message_id`.
pub trait Courier: Send + Sync {
    fn deliver(&self, notice: &Notice) -> impl Future<Output = Result<(), DeliveryFailure>> + Send;
}

/// Destino interno: avisos exibidos ao destinatário na própria aplicação.
#[derive(Clone)]
pub struct InternalCourier {
    worker: OutboxWorker,
}
impl InternalCourier {
    pub fn new(worker: OutboxWorker) -> Self {
        Self { worker }
    }
}
impl Courier for InternalCourier {
    async fn deliver(&self, notice: &Notice) -> Result<(), DeliveryFailure> {
        // `false` indica entrega anterior com a mesma origem: sucesso sem duplicar.
        self.worker
            .deliver_notice(
                notice.tenant,
                notice.message_id,
                notice.recipient,
                &notice.title,
                &notice.body,
            )
            .await
            .map(|_| ())
            .map_err(|_| DeliveryFailure::Unavailable)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RunSummary {
    pub delivered: u32,
    pub retrying: u32,
    pub failed: u32,
    /// Reservadas por outro consumidor ou com reserva perdida antes da confirmação.
    pub skipped: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SweepSummary {
    pub reminders: u32,
    pub withdrawn: u32,
    /// Empresas cuja varredura falhou neste ciclo; as demais seguiram.
    pub failed: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InboxNotice {
    recipient_id: Uuid,
    item_id: Uuid,
    stage: String,
}

/// Situação de um aviso da caixa de pendências no momento do envio.
enum InboxCheck {
    Send(Notice),
    /// Item resolvido, retirado ou de pessoa que perdeu o acesso: não é entregue.
    NotPending,
    Malformed,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QualityNotice {
    send_id: Uuid,
}

/// Situação de um envio de advertência no momento da entrega.
enum QualityCheck {
    Send(Notice),
    /// Não entregue, com o código gravado como resultado da tentativa.
    Refuse(&'static str),
}

/// Texto do aviso de advertência: só números e o contrato, sem o conteúdo. O mesmo texto
/// vai na cópia por e-mail.
pub fn quality_notice_text(
    organization: &str,
    contract: &str,
    warning: i32,
    revision: i32,
) -> (String, String) {
    (
        format!("Advertência do contrato {contract}"),
        format!(
            "{organization} emitiu a advertência nº {warning}, revisão {revision}, no contrato {contract}. Abra Qualidade para ler os fatos, os anexos e responder."
        ),
    )
}

fn quality_notice(
    tenant: Uuid,
    message: Uuid,
    organization: &str,
    d: &canteiro_persistence::quality::QualityDelivery,
) -> Notice {
    let (title, body) = quality_notice_text(
        organization,
        &d.contract_code,
        d.warning_number,
        d.revision_number,
    );
    Notice {
        tenant,
        message_id: message,
        recipient: d.recipient_id,
        title,
        body,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MemberNotice {
    recipient_id: Uuid,
    topic: String,
}

/// Título curto do assunto, também usado na tela de comunicações.
pub fn topic_title(topic: &str) -> &'static str {
    match topic {
        "member_changed" => "Seu vínculo foi alterado",
        "access_approved" => "Seu pedido de acesso foi aprovado",
        "access_granted" => "Você recebeu um novo acesso",
        "access_delegated" => "Você recebeu um acesso delegado",
        "access_revoked" => "Um acesso seu foi encerrado",
        "document_accepted" | "document_pdf_accepted" => "Seu documento foi registrado",
        "document_rejected" => "Seu documento não foi aceito",
        "document_inspection_expired" => "Não foi possível inspecionar seu documento",
        "document_inspection_resumed" => "A inspeção do seu documento recomeçou",
        "bank_account_changed" => "Conta bancária de cadastro alterada",
        "technical_exception_decided" => "Seu pedido de exceção técnica foi decidido",
        "budget_review_decided" => "Uma revisão de orçamento que você alterou foi decidida",
        _ => "Aviso da empresa",
    }
}

fn body(topic: &str, organization: &str) -> Option<String> {
    let text = match topic {
        "member_changed" => format!(
            "O papel ou a validade do seu vínculo com {organization} mudou. Confira em Empresas o que vale a partir de agora."
        ),
        "access_approved" => format!(
            "Seu pedido de acesso a {organization} foi aprovado. Selecione a empresa em Empresas para começar."
        ),
        "access_granted" => format!(
            "Em {organization}, você recebeu acesso a uma obra, contrato ou orçamento. Confira em Permissões os atos e o limite de valor."
        ),
        "access_delegated" => format!(
            "Em {organization}, alguém delegou a você parte do próprio acesso, com prazo definido. Confira em Permissões."
        ),
        "access_revoked" => format!(
            "Em {organization}, um acesso seu foi encerrado. Se precisar dele, fale com o administrador da empresa."
        ),
        "document_accepted" => format!(
            "Em {organization}, um arquivo que você enviou passou pela verificação de segurança e foi registrado. Confira em Documentos."
        ),
        "document_pdf_accepted" => format!(
            "Em {organization}, um PDF que você enviou passou pela verificação de segurança e foi registrado como cópia segura, sem scripts, anexos, marcações nem assinaturas digitais embutidas. Confira em Documentos."
        ),
        "document_rejected" => format!(
            "Em {organization}, um arquivo que você enviou não foi aceito na verificação de segurança. Confira o motivo em Documentos e envie outro arquivo."
        ),
        "document_inspection_expired" => format!(
            "Em {organization}, não foi possível inspecionar um PDF que você enviou: o leitor de PDF do servidor falhou repetidamente com ele e a inspeção ficou suspensa até o fim do prazo. O arquivo não foi considerado defeituoso nem registrado. Envie o arquivo de novo em Documentos."
        ),
        "document_inspection_resumed" => format!(
            "Em {organization}, a equipe de operação retomou a inspeção de um PDF que você enviou e que estava suspensa. O envio continua em quarentena até o resultado, que aparece em Documentos. Se o leitor voltar a falhar com ele, o envio é suspenso de novo e o prazo de encerramento continua o mesmo."
        ),
        "bank_account_changed" => format!(
            "Em {organization}, a conta bancária de um cliente ou fornecedor foi alterada. Confira em Cadastros quem alterou, o motivo e a revisão; se não reconhecer a alteração, avise o administrador antes de qualquer pagamento."
        ),
        "technical_exception_decided" => format!(
            "Em {organization}, um pedido de exceção técnica que você fez foi aprovado ou recusado. Confira a decisão e o motivo em Obrigações técnicas."
        ),
        "budget_review_decided" => format!(
            "Em {organization}, uma revisão de orçamento que você alterou foi aprovada, devolvida para ajuste ou desaprovada. Confira a situação e o motivo em Orçamentos."
        ),
        _ => return None,
    };
    Some(text)
}

/// Espera antes da próxima tentativa: 30 s, 60 s, 120 s... até 1 hora.
pub fn backoff_seconds(attempts: i32) -> i32 {
    let exponent = attempts.saturating_sub(1).clamp(0, 7) as u32;
    (30_i32 << exponent).min(3_600)
}

pub struct Dispatcher<C: Courier> {
    worker: OutboxWorker,
    courier: C,
    config: DispatcherConfig,
}

impl<C: Courier> Dispatcher<C> {
    pub fn new(worker: OutboxWorker, courier: C, config: DispatcherConfig) -> Self {
        Self {
            worker,
            courier,
            config,
        }
    }

    /// Processa um lote de mensagens prontas e devolve o resumo, sem conteúdo.
    pub async fn run_once(&self) -> Result<RunSummary, AuthStoreError> {
        let mut summary = RunSummary::default();
        for (tenant, id) in self.worker.ready(self.config.batch).await? {
            let Some(message) = self
                .worker
                .claim(tenant, id, self.config.lease_seconds)
                .await?
            else {
                summary.skipped += 1;
                continue;
            };
            self.process(message, &mut summary).await?;
        }
        Ok(summary)
    }

    async fn process(
        &self,
        message: ClaimedMessage,
        summary: &mut RunSummary,
    ) -> Result<(), AuthStoreError> {
        let (tenant, id, lease) = (message.tenant_id, message.id, message.lease_id);
        if message.kind == "quality_warning" {
            // Revisão 029-fix, m-1: a conferência da revisão superada e a entrega ficam sob
            // a trava compartilhada da advertência, mantida até o fim desta transação. A
            // emissão de nova revisão trava a advertência para atualização e espera.
            let mut guard = self.worker.transaction(tenant).await?;
            let result = match self.quality_check(&message, &mut guard).await? {
                QualityCheck::Send(notice) => self.deliver(&message, notice, summary).await,
                QualityCheck::Refuse(code) => self.refuse(&message, code, summary).await,
            };
            guard.commit().await?;
            return result;
        }
        if message.kind == "inbox_notice" {
            return match self.inbox_check(&message).await? {
                InboxCheck::Send(notice) => self.deliver(&message, notice, summary).await,
                InboxCheck::NotPending => self.refuse(&message, "not_pending", summary).await,
                InboxCheck::Malformed => self.refuse(&message, "rejected", summary).await,
            };
        }
        let parsed = (message.kind == "member_notice")
            .then(|| serde_json::from_str::<MemberNotice>(&message.payload).ok())
            .flatten();
        let organization = self.worker.organization_name(tenant).await?;
        let notice = parsed.and_then(|p| {
            body(&p.topic, organization.as_deref()?).map(|text| Notice {
                tenant,
                message_id: id,
                recipient: p.recipient_id,
                title: topic_title(&p.topic).into(),
                body: text,
            })
        });
        let Some(notice) = notice else {
            if self
                .worker
                .fail(tenant, id, lease, "rejected", None)
                .await?
            {
                summary.failed += 1;
            } else {
                summary.skipped += 1;
            }
            return Ok(());
        };
        if !self
            .worker
            .recipient_active(tenant, notice.recipient)
            .await?
        {
            if self
                .worker
                .fail(tenant, id, lease, "recipient_missing", None)
                .await?
            {
                summary.failed += 1;
            } else {
                summary.skipped += 1;
            }
            return Ok(());
        }
        self.deliver(&message, notice, summary).await
    }

    /// Advertência de qualidade (issue 29): revalida, no contexto da empresa, que o envio
    /// existe e que o destinatário ainda tem o vínculo de Fornecedor no contrato. A entrega
    /// usa a identificação da mensagem como origem: repetir não cria novo aviso nem nova
    /// advertência.
    ///
    /// Revisão 029: revisão anterior não é entregue depois de outra emitida (`superseded`);
    /// se o aviso desta mensagem já está na caixa (entrega feita antes de uma queda), a
    /// entrega é confirmada em vez de virar falha (M2).
    async fn quality_check(
        &self,
        message: &ClaimedMessage,
        guard: &mut AuthTransaction,
    ) -> Result<QualityCheck, AuthStoreError> {
        let tenant = message.tenant_id;
        let Ok(payload) = serde_json::from_str::<QualityNotice>(&message.payload) else {
            return Ok(QualityCheck::Refuse("rejected"));
        };
        let Some(organization) = self.worker.organization_name(tenant).await? else {
            return Ok(QualityCheck::Refuse("rejected"));
        };
        let delivery = guard
            .quality_delivery_locked(tenant, payload.send_id)
            .await?;
        let Some(d) = delivery else {
            return Ok(QualityCheck::Refuse("rejected"));
        };
        let notice = quality_notice(tenant, message.id, &organization, &d);
        if self.worker.notice_exists(tenant, message.id).await? {
            return Ok(QualityCheck::Send(notice));
        }
        if d.superseded {
            return Ok(QualityCheck::Refuse("superseded"));
        }
        if !d.deliverable || !self.worker.recipient_active(tenant, d.recipient_id).await? {
            return Ok(QualityCheck::Refuse("recipient_missing"));
        }
        Ok(QualityCheck::Send(notice))
    }

    /// Revalida o item da caixa no contexto da empresa antes de comunicar.
    async fn inbox_check(&self, message: &ClaimedMessage) -> Result<InboxCheck, AuthStoreError> {
        let tenant = message.tenant_id;
        let Ok(payload) = serde_json::from_str::<InboxNotice>(&message.payload) else {
            return Ok(InboxCheck::Malformed);
        };
        let Some(organization) = self.worker.organization_name(tenant).await? else {
            return Ok(InboxCheck::Malformed);
        };
        let mut tx = self.worker.transaction(tenant).await?;
        let item = tx.inbox_item(tenant, payload.item_id, false).await?;
        let gate = InboxGate::load(&mut tx, tenant)
            .await
            .map_err(|_| AuthStoreError)?;
        tx.commit().await?;
        let Some(item) = item.filter(|i| i.recipient_id == payload.recipient_id) else {
            return Ok(InboxCheck::NotPending);
        };
        if !gate.deliverable(&item) {
            return Ok(InboxCheck::NotPending);
        }
        Ok(InboxCheck::Send(Notice {
            tenant,
            message_id: message.id,
            recipient: item.recipient_id,
            title: notice_title(&item.category, &payload.stage).into(),
            body: notice_body(&organization, &item.category),
        }))
    }

    async fn refuse(
        &self,
        message: &ClaimedMessage,
        code: &str,
        summary: &mut RunSummary,
    ) -> Result<(), AuthStoreError> {
        if self
            .worker
            .fail(message.tenant_id, message.id, message.lease_id, code, None)
            .await?
        {
            // A cópia por e-mail só sai com o aviso entregue. Descartada depois da falha
            // gravada com a reserva própria, e nunca se já foi liberada (revisão 029-fix,
            // m-2).
            if message.kind == "quality_warning" {
                self.worker
                    .discard_mail(message.tenant_id, message.id)
                    .await?;
            }
            summary.failed += 1;
        } else {
            summary.skipped += 1;
        }
        Ok(())
    }

    async fn deliver(
        &self,
        message: &ClaimedMessage,
        notice: Notice,
        summary: &mut RunSummary,
    ) -> Result<(), AuthStoreError> {
        let (tenant, id, lease) = (message.tenant_id, message.id, message.lease_id);
        let outcome = self.courier.deliver(&notice).await;
        let quality = message.kind == "quality_warning";
        if quality && outcome.is_ok() {
            // Liberada antes de confirmar: uma queda entre os dois passos só repete a
            // liberação, que não muda nada na segunda vez.
            self.worker.release_mail(tenant, id).await?;
        }
        let final_failure = matches!(outcome, Err(DeliveryFailure::Rejected))
            || (matches!(outcome, Err(DeliveryFailure::Unavailable))
                && message.attempts >= self.config.max_attempts);
        let changed = match outcome {
            Ok(()) => {
                let done = self.worker.complete(tenant, id, lease).await?;
                if done {
                    summary.delivered += 1;
                }
                done
            }
            Err(DeliveryFailure::Rejected) => {
                let done = self
                    .worker
                    .fail(tenant, id, lease, "rejected", None)
                    .await?;
                if done {
                    summary.failed += 1;
                }
                done
            }
            Err(DeliveryFailure::Unavailable) => {
                let last = message.attempts >= self.config.max_attempts;
                let retry = (!last).then(|| backoff_seconds(message.attempts));
                let done = self
                    .worker
                    .fail(tenant, id, lease, "unavailable", retry)
                    .await?;
                if done {
                    if last {
                        summary.failed += 1;
                    } else {
                        summary.retrying += 1;
                    }
                }
                done
            }
        };
        if changed && quality && final_failure {
            // Revisão 029-fix, m-2: só depois da falha definitiva gravada com a própria reserva.
            self.worker.discard_mail(tenant, id).await?;
        }
        if !changed {
            // A reserva venceu antes da confirmação; outra execução decide, sem duplicar.
            summary.skipped += 1;
        }
        Ok(())
    }

    /// Varredura da caixa de pendências: retira itens que deixaram de valer e grava os
    /// lembretes do dia. Repetir no mesmo dia não grava de novo.
    ///
    /// Revisão 015, M-1: percorre todas as empresas em páginas pelo identificador; a falha
    /// de uma empresa é registrada e não impede as seguintes. Só a falha ao listar as
    /// empresas interrompe o ciclo.
    pub async fn sweep_inbox(&self) -> Result<SweepSummary, AuthStoreError> {
        let mut out = SweepSummary::default();
        let page = self.config.sweep_page.clamp(1, 1_000);
        let mut after = None;
        loop {
            let tenants = self.worker.inbox_tenants(after, page).await?;
            let Some(last) = tenants.last().copied() else {
                break;
            };
            for tenant in &tenants {
                match self.sweep_one(*tenant).await {
                    Ok((reminders, withdrawn)) => {
                        out.reminders += reminders;
                        out.withdrawn += withdrawn;
                    }
                    Err(_) => {
                        out.failed += 1;
                        tracing::warn!(tenant = %tenant, "varredura de pendências desta empresa adiada para o próximo ciclo");
                    }
                }
            }
            if tenants.len() < usize::try_from(page).unwrap_or(usize::MAX) {
                break;
            }
            after = Some(last);
        }
        Ok(out)
    }

    async fn sweep_one(&self, tenant: Uuid) -> Result<(u32, u32), AuthStoreError> {
        let mut tx = self.worker.transaction(tenant).await?;
        let counts = sweep_tenant(&mut tx, tenant)
            .await
            .map_err(|_| AuthStoreError)?;
        tx.commit().await?;
        Ok(counts)
    }

    /// Descarta respostas guardadas vencidas das chaves de operação.
    pub async fn purge_results(&self) -> Result<i64, AuthStoreError> {
        self.worker.purge_results().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_grows_and_is_capped() {
        assert_eq!(backoff_seconds(1), 30);
        assert_eq!(backoff_seconds(2), 60);
        assert_eq!(backoff_seconds(4), 240);
        assert_eq!(backoff_seconds(20), 3_600);
        assert_eq!(backoff_seconds(0), 30);
    }

    #[test]
    fn every_notice_topic_has_text_and_unknown_topics_are_rejected() {
        for topic in crate::auth::protection::NOTICE_TOPICS {
            assert_ne!(topic_title(topic), "Aviso da empresa");
            let text = body(topic, "Construtora Fictícia").unwrap();
            assert!(text.contains("Construtora Fictícia"));
            assert!(!text.contains('—') && !text.contains('–'));
        }
        assert!(body("other", "X").is_none());
        // Revisão 010-fix3 (m5): o aviso de cópia segura de PDF não aparece para imagens.
        assert!(!body("document_accepted", "X").unwrap().contains("PDF"));
        assert!(
            body("document_pdf_accepted", "X")
                .unwrap()
                .contains("cópia segura")
        );
    }
}
