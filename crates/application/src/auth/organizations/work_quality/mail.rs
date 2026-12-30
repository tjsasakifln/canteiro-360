use super::*;
use crate::auth::MailDelivery;
use canteiro_persistence::work_quality::QualityMailLease;

impl AuthService {
    /// Envia somente um aviso mínimo. Nenhum fato, parte ou anexo sai do Canteiro.
    pub async fn work_quality_pending_mail(
        &self,
    ) -> Result<Option<(QualityMailLease, MailDelivery)>, AuthError> {
        let mut tx = self.store.begin().await?;
        let next = tx.quality_claim_mail().await?;
        tx.commit().await?;
        let Some(lease) = next else {
            return Ok(None);
        };
        let mut tx = self.store.begin().await?;
        let tenant = lease.job_tenant;
        tx.org_set_tenant(tenant).await?;
        let Some(d) = tx
            .quality_dispatch_by_id(tenant, lease.job_dispatch)
            .await?
        else {
            return Err(AuthError::unavailable());
        };
        // A mesma trava que protege as concessões mantém autorização estável até
        // preparar a entrega. O provedor não é chamado de dentro da transação.
        if tx.org_get(tenant, true).await?.is_none() {
            return Err(AuthError::unavailable());
        }
        let snapshot = Snapshot::load_permissions(&mut tx, tenant).await?;
        let scope = WorkQualityScope {
            tenant,
            work: d.work_id,
            contract: d.contract_id,
        };
        let contract = started_contract(&mut tx, scope).await?;
        let now = tx.now().await?;
        let valid = can_send(&snapshot, d.sender_id, scope, now)
            && tx
                .org_member(tenant, d.sender_id)
                .await?
                .is_some_and(|m| m.effective)
            && valid_recipient(
                &mut tx,
                &snapshot,
                scope,
                &contract,
                d.recipient_id,
                &d.recipient_email,
            )
            .await?;
        if !valid {
            tx.quality_finish_mail(lease, "cancelled", None).await?;
            tx.commit().await?;
            return Ok(None);
        }
        let ready = tx.quality_mail_ready(lease).await?;
        tx.commit().await?;
        if !ready {
            return Ok(None);
        }
        Ok(Some((
            lease,
            MailDelivery {
                id: format!("{}:{}", lease.job_dispatch, lease.job_lease),
                email: d.recipient_email,
                kind: "work_quality_warning".into(),
                token: d.version.to_string(),
                expires_at: String::new(),
            },
        )))
    }

    pub async fn work_quality_mail_result(
        &self,
        lease: QualityMailLease,
        receipt: Option<&str>,
    ) -> Result<bool, AuthError> {
        let mut tx = self.store.begin().await?;
        let receipt = receipt
            .filter(|v| !v.is_empty() && v.len() <= 256 && v.bytes().all(|b| b.is_ascii_graphic()));
        let event = if receipt.is_some() {
            "provider_accepted"
        } else {
            "unconfirmed"
        };
        let stored = tx.quality_finish_mail(lease, event, receipt).await?;
        tx.commit().await?;
        Ok(stored)
    }
}
