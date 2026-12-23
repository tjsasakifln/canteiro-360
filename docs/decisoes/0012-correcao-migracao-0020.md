# Decisão 0012: correção da própria migração 0020 (exceção à regra de não editar migração aplicada)

Data: 23/12/2026. Escopo: issue 10, rodada 8 (revisão 010-fix7, I1). Situação: exceção adotada na implementação por diretriz do responsável pela condução da issue; registrar aqui qualquer ambiente que tenha aplicado a 0020 antiga antes de publicar a versão corrigida.

## Regra geral

Migração aplicada não é editada: a correção vai para a próxima versão ([persistência](../persistencia.md#2-aplicar-migrações)). O SQLx guarda o resumo (checksum) de cada migração aplicada, e o servidor recusa conectar quando o resumo gravado difere do embutido no binário.

## Problema

A primeira redação de `0020_document_inspection_hold.sql` criava a restrição `document_uploads_inspection_hold_deadline` (prazo obrigatório para envio suspenso) no mesmo `ALTER TABLE` que criava a coluna, antes do `UPDATE` que preenche o prazo dos envios já suspensos pela 0017. O PostgreSQL valida a restrição contra as linhas existentes: em qualquer base com um envio suspenso, a 0020 falha com "check constraint ... is violated by some row", é desfeita inteira e a atualização para. Uma migração nova (0023) não resolve: ela só roda depois da 0020, que é justamente a que falha.

## Decisão

Corrigir a própria 0020: criar a coluna, preencher o prazo dos suspensos e só então criar a restrição. O resultado final do esquema é o mesmo da redação antiga (mesma coluna, mesma restrição, validada), então uma base que aplicou a 0020 antiga sem suspensos fica idêntica a uma que aplicou a nova.

Condição da exceção: nenhum ambiente além das bases locais de desenvolvimento e de teste aplicou a 0020. O branch da issue 10 nunca foi implantado em homologação, piloto ou produção. As 0021 e 0022, posteriores, não foram alteradas.

## Procedimento para bases que já aplicaram a 0020 antiga

Só a base local de desenvolvimento (`canteiro_development`) tinha a 0020 aplicada; ela não tinha envio suspenso, então o esquema já era o da versão corrigida. O resumo gravado foi atualizado para o novo conteúdo com o superusuário local, conferindo o valor antigo na mesma instrução:

```sql
UPDATE public._sqlx_migrations
SET checksum = decode('<SHA-384 do novo arquivo>', 'hex')
WHERE version = 20 AND checksum = decode('<SHA-384 do arquivo antigo>', 'hex');
```

Os valores usados estão no registro da rodada 8 em `docs/validacao/issue-010/local/`. As bases de teste são criadas e apagadas por teste e não guardam o resumo antigo; bases de teste que sobraram de execuções interrompidas são descartáveis e não precisam de atualização. Qualquer outra base que tenha aplicado a 0020 antiga precisa, antes da versão nova: conferir que não há envio com `inspection_held_at` preenchido e `inspection_hold_deadline` nulo, e atualizar o resumo como acima. Se a 0020 antiga tiver falhado, nada foi aplicado e a versão nova roda normalmente.

## Verificação

O teste de persistência `hold_migration_applies_over_uploads_already_held` aplica as migrações 0001 a 0019, grava dois envios suspensos como a 0017 os deixava (há 8 dias e há 1 dia), aplica a 0020 e as seguintes, confere o prazo e a fila de cada um e a restrição validada, e encerra o vencido. Com a 0020 antiga o teste falha na migração (registro da rodada 8).
