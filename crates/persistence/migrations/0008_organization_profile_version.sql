-- Correções da revisão da issue 9: versão própria do cadastro da empresa.
-- A versão geral da empresa muda a cada ato de equipe, convite, pedido de acesso ou
-- permissão. A edição protegida do nome passa a comparar somente a versão do cadastro,
-- que muda apenas quando o nome é alterado. A versão geral continua serializando os atos.
ALTER TABLE canteiro.organizations ADD COLUMN profile_version BIGINT NOT NULL DEFAULT 1
    CHECK (profile_version > 0);

-- Empresas existentes recebem a contagem das alterações de nome já auditadas, para que o
-- número exibido corresponda ao histórico. A trilha de auditoria não é alterada.
ALTER TABLE canteiro.organizations NO FORCE ROW LEVEL SECURITY;
UPDATE canteiro.organizations o SET profile_version = 1 + (
    SELECT count(*) FROM canteiro.audit_events e
    WHERE e.tenant_id = o.tenant_id AND e.action = 'organization_renamed');
ALTER TABLE canteiro.organizations FORCE ROW LEVEL SECURITY;
