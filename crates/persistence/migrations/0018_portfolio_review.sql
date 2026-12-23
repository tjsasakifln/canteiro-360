-- Correção da revisão da issue 12: defesa em profundidade da carteira no banco.
-- 1. Revisões de trechos e de rateio só recebem linhas na transação que as abriu.
--    A obra guarda a transação em que cada revisão foi aberta (preenchida pelo próprio
--    banco ao avançar a revisão); linha de rateio, cabeçalho de rateio ou trecho de uma
--    revisão antiga, ou da revisão vigente em outra transação, é recusada no fim da
--    transação. A soma do rateio também é conferida quando só linhas são incluídas.
-- 2. Trecho só em obra linear, subtrecho de um trecho da mesma revisão, no máximo dois
--    níveis.
-- 3. Vínculo de contrato não repete o contrato cuja obra principal é a própria obra.
-- 4. Editar cadastro da obra só em concessão de gestor sobre obra.

ALTER TABLE canteiro.works ADD COLUMN segments_xact xid8, ADD COLUMN allocation_xact xid8;

CREATE FUNCTION canteiro.track_portfolio_revision() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        NEW.segments_xact := CASE WHEN NEW.segments_revision > 0 THEN pg_current_xact_id() END;
        NEW.allocation_xact := CASE WHEN NEW.allocation_revision > 0 THEN pg_current_xact_id() END;
        RETURN NEW;
    END IF;
    IF NEW.segments_revision IS DISTINCT FROM OLD.segments_revision THEN
        IF NEW.segments_revision <> OLD.segments_revision + 1 THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A revisão de trechos avança de uma em uma.';
        END IF;
        NEW.segments_xact := pg_current_xact_id();
    ELSE
        NEW.segments_xact := OLD.segments_xact;
    END IF;
    IF NEW.allocation_revision IS DISTINCT FROM OLD.allocation_revision THEN
        IF NEW.allocation_revision <> OLD.allocation_revision + 1 THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A revisão do rateio avança de uma em uma.';
        END IF;
        NEW.allocation_xact := pg_current_xact_id();
    ELSE
        NEW.allocation_xact := OLD.allocation_xact;
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.track_portfolio_revision() FROM PUBLIC;
CREATE TRIGGER works_track_revision BEFORE INSERT OR UPDATE ON canteiro.works
    FOR EACH ROW EXECUTE FUNCTION canteiro.track_portfolio_revision();

-- Revisão de rateio: cabeçalho e linhas só na transação que abriu a revisão vigente; a
-- soma é conferida também quando a transação só inclui linhas.
CREATE FUNCTION canteiro.check_allocation_revision_open() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM canteiro.works w
        WHERE w.tenant_id = NEW.tenant_id AND w.id = NEW.work_id
          AND w.allocation_revision = NEW.revision AND w.allocation_xact = pg_current_xact_id()) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Revisão de rateio já gravada não recebe linhas; grave uma nova revisão.';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_allocation_revision_open() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER check_allocation_header_open AFTER INSERT ON canteiro.work_allocations
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION canteiro.check_allocation_revision_open();
CREATE CONSTRAINT TRIGGER check_allocation_line_open AFTER INSERT ON canteiro.work_allocation_lines
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION canteiro.check_allocation_revision_open();
CREATE CONSTRAINT TRIGGER check_work_allocation_lines AFTER INSERT ON canteiro.work_allocation_lines
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION canteiro.check_work_allocation();

-- Trechos: revisão aberta nesta transação, obra linear, subtrecho de um trecho da mesma
-- revisão que não seja outro subtrecho.
CREATE FUNCTION canteiro.check_work_segment() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM canteiro.works w
        WHERE w.tenant_id = NEW.tenant_id AND w.id = NEW.work_id
          AND w.segments_revision = NEW.revision AND w.segments_xact = pg_current_xact_id()) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Revisão de trechos já gravada não recebe linhas; grave uma nova revisão.';
    END IF;
    IF NOT EXISTS (SELECT 1 FROM canteiro.works w
        WHERE w.tenant_id = NEW.tenant_id AND w.id = NEW.work_id AND w.nature = 'linear') THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Trechos só se aplicam a obra linear.';
    END IF;
    IF NEW.parent_code IS NOT NULL AND NOT EXISTS (SELECT 1 FROM canteiro.work_segments p
        WHERE p.tenant_id = NEW.tenant_id AND p.work_id = NEW.work_id AND p.revision = NEW.revision
          AND p.code = NEW.parent_code AND p.parent_code IS NULL) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O subtrecho exige um trecho da mesma revisão; são no máximo dois níveis.';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_work_segment() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER check_work_segment AFTER INSERT ON canteiro.work_segments
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION canteiro.check_work_segment();

-- Vínculo de contrato: referência de contrato da mesma empresa e que não pertença à
-- própria obra como obra principal.
CREATE OR REPLACE FUNCTION canteiro.check_work_link() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF NEW.kind = 'contract' AND NOT EXISTS (SELECT 1 FROM canteiro.access_scopes
        WHERE tenant_id = NEW.tenant_id AND id = NEW.target_id AND kind = 'contract') THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O vínculo de contrato exige uma referência de contrato da mesma empresa.';
    END IF;
    IF NEW.kind = 'contract' AND EXISTS (SELECT 1 FROM canteiro.access_scopes
        WHERE tenant_id = NEW.tenant_id AND id = NEW.target_id AND parent_id = NEW.work_id) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O contrato já pertence a esta obra como obra principal.';
    END IF;
    RETURN NEW;
END $$;

-- Editar cadastro da obra: só o papel gestor e só em referência de obra.
CREATE FUNCTION canteiro.check_edit_work_grant() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF 'edit_work' = ANY(NEW.actions) AND (NEW.role <> 'manager' OR NOT EXISTS (
        SELECT 1 FROM canteiro.access_scopes WHERE tenant_id = NEW.tenant_id AND id = NEW.scope_id AND kind = 'work')) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Editar cadastro da obra só pode ser concedido ao gestor, em uma obra.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_edit_work_grant() FROM PUBLIC;
CREATE TRIGGER check_edit_work_grant BEFORE INSERT OR UPDATE ON canteiro.access_grants
    FOR EACH ROW EXECUTE FUNCTION canteiro.check_edit_work_grant();
