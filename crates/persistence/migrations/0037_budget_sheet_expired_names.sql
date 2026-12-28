-- Correção dos menores da revisão da correção da issue 20 (revisão 020-fix, M3).
-- Decisão 0018, R14: o prazo de 30 dias dos lotes de importação conta do envio.
--
-- A 0034 encerrava o lote aberto vencido sem apagar o nome do arquivo; esse nome só saía
-- 30 dias depois do encerramento, no segundo bloco da manutenção. A 0036 passou a apagar
-- no próprio encerramento, mas os lotes que a 0034 já tinha encerrado continuavam com o
-- nome do arquivo e o da aba até 60 dias depois do envio. Esta migração apaga os dois
-- agora. A mudança passa pelo ramo de manutenção da guarda dos lotes (dono do esquema):
-- só nome do arquivo, marca de expurgo, títulos e nome da aba mudam.
UPDATE canteiro.budget_sheet_imports
    SET file_name = 'arquivo.' || file_kind, name_purged = true, titles = NULL, sheet_name = NULL
    WHERE status = 'failed' AND failure_code = 'expired' AND NOT name_purged;
