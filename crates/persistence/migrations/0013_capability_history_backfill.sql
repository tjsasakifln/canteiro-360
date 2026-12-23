-- Revisão da correção da issue 11.
--
-- 1. A cópia da 0011 das concessões já existentes para o histórico rodou com a segurança
-- por linha forçada e sem empresa definida: não leu nenhuma linha. A cópia é refeita aqui
-- com a segurança desligada só durante a cópia, como na 0008, e religada em seguida.
-- Idempotente: a versão que já está no histórico (copiada pelo gatilho da 0011) não é
-- duplicada nem alterada. A situação atual entra como a primeira linha conhecida; versões
-- anteriores à 0011 não ficaram registradas em lugar nenhum e não são inventadas.
ALTER TABLE canteiro.organization_capabilities NO FORCE ROW LEVEL SECURITY;
ALTER TABLE canteiro.organization_capability_history NO FORCE ROW LEVEL SECURITY;
INSERT INTO canteiro.organization_capability_history(tenant_id, user_id, capability, version, event, reason, actor_id, recorded_at)
SELECT tenant_id, user_id, capability, version,
       CASE WHEN revoked_at IS NULL THEN 'granted' ELSE 'revoked' END, reason,
       coalesce(revoked_by, granted_by), coalesce(revoked_at, granted_at)
FROM canteiro.organization_capabilities
ON CONFLICT (tenant_id, user_id, capability, version) DO NOTHING;
ALTER TABLE canteiro.organization_capability_history FORCE ROW LEVEL SECURITY;
ALTER TABLE canteiro.organization_capabilities FORCE ROW LEVEL SECURITY;

-- 2. O histórico só é gravado pelo gatilho da concessão, que copia o autor já conferido
-- pela política da 0011. O gatilho passa a rodar com o dono da tabela, e o usuário de
-- execução perde a inserção direta (retirada em migration.rs e conferida ao conectar):
-- ninguém grava linha com outro autor nem ocupa antes a próxima versão.
ALTER FUNCTION canteiro.record_capability_history() SECURITY DEFINER;
REVOKE ALL ON FUNCTION canteiro.record_capability_history() FROM PUBLIC;
