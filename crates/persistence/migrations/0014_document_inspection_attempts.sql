-- Revisão 010-fix3 (m6): a leitura do PDF enviado roda num processo filho limitado.
-- Prazo vencido ou falha do processo filho podem vir da carga do servidor, não do
-- arquivo: o envio volta para a quarentena e é inspecionado de novo, com limite de
-- tentativas próprio, separado das tentativas do verificador de segurança.
ALTER TABLE canteiro.document_uploads
    ADD COLUMN inspection_attempts INTEGER NOT NULL DEFAULT 0
    CHECK (inspection_attempts BETWEEN 0 AND 10);
