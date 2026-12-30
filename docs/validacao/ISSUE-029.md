# Validação da issue #29

## Objeto

Qualidade, advertências e ações corretivas: não conformidade (NC) com requisito, constatação, responsável, prazo, evidência, correção, devolução com novo ciclo e encerramento com aceite segregado e definitivo; advertência em contrato formalizado em que a empresa contrata, com fatos, referências (serviço, projeto, folha do diário, NC), anexos (fotos e documentos), destinatário Fornecedor do contrato, emissão por outro gestor, revisão definitiva com comprovante (SHA-256 do conteúdo, destinatário e data), envio pela fila de comunicações existente com falha visível e reenvio, e resposta do destinatário. Nenhuma multa ou sanção automática. Escolhas do produto na decisão [0027](../decisoes/0027-qualidade-advertencias.md), pendentes de confirmação, com a opção mais restritiva; origem em OP15 (Adaptada, [regras de operação](../regras/operacao.md), fonte SIC-028 pp.1-4); guia em [qualidade.md](../qualidade.md).

Testado: ramo `claude/charming-curie-n1nhbt` a partir do commit base `29dea3b` ([gates/base-commit.txt](issue-029/local/gates/base-commit.txt)), com as alterações desta issue ainda não integradas; o commit da entrega é o que contém este arquivo. PostgreSQL local 16.15 (a integração contínua usa 17.7 e não foi executada nesta máquina). Bancos de teste descartáveis por teste e o banco de desenvolvimento local. Dados fictícios em todos os testes; imagens e PDFs gerados no próprio teste.

Entregas:

- Migração `0055_quality.sql`: oito tabelas, gatilhos de guarda, duas verificações adiadas, políticas restritivas de leitura, funções de leitura e o tipo `quality_warning` na saída transacional (detalhe em [persistência](../persistencia.md)). Permissões do papel de execução em `crates/persistence/src/migration.rs`; lista de versões até a 55 em `database_tests.rs`.
- Domínio `crates/domain/src/quality.rs` (limites, estados, prazo, destaque, segregação do aceite, imagem sem localização); persistência `crates/persistence/src/quality.rs`; serviço `crates/application/src/auth/organizations/quality.rs` (tela descrita pelo servidor, comandos, arquivos, idempotência e auditoria); entrega pela fila em `crates/application/src/jobs.rs` (tipo `quality_warning`, destinatário que perdeu o vínculo vira falha visível); contratos `crates/contracts/src/quality.rs`; rotas `GET /api/qualidade/contexto`, `GET /api/qualidade/arquivo` e `POST /api/qualidade/comando` (CSRF, origem, chave de operação, 64 KiB) em `crates/api/src/quality.rs`.
- Histórico: os 13 eventos novos têm rótulo, entidade, campos, papel de revisão e máscara do motivo em `crates/application/src/auth/organizations/history.rs` (é ali que ficam os rótulos do histórico; `crates/persistence/src/history.rs` só guarda a fila e não precisou mudar). A comunicação de advertência aparece como "Advertência de qualidade", com texto próprio para destinatário sem vínculo.
- Tela `/qualidade` (`crates/web/src/quality.rs`), item "Qualidade" na navegação, estilos em `style/quality.css` (copiado pelo `xtask build`). O ensaio da ordem de início ganhou `ready_as(h, perspectiva)`; `ready` continua igual (receita).

## Critérios de aceite

| Critério | Verificação |
|---|---|
| Alterar advertência enviada cria revisão e mantém comprovante anterior | Aplicação `quality_warning_change_after_sending_creates_revision_and_keeps_previous_proof`: depois da emissão e da entrega, gravar é recusado (`quality_state`, "abra nova revisão com motivo"); motivo curto recusado; nova revisão copia conteúdo e anexo; emitida a revisão 2, o SHA-256 da revisão 1 é o mesmo de antes, a ficha mostra a revisão 1 com os fatos originais, o resumo, o anexo e "Envio 1 ... entregue" (destinatário e data). Banco, pelo papel de execução: UPDATE do conteúdo emitido, DELETE de anexo e de envio e UPDATE do envio recusados. Navegador: emissão e ficha com envio entregue e resumo. Prova P2. |
| NC só encerra com evidência e aceite competente | Aplicação `quality_nc_closes_only_with_current_evidence_and_competent_acceptance`: sem evidência da correção, informar é recusado (`quality_evidence_required`); outro executor não é o responsável; quem só registra não encerra; devolução abre o ciclo 2 e a evidência do ciclo 1 não conta; quem informou a correção (e confere) não encerra (`quality_segregation`); outra pessoa que confere encerra; encerrada é definitiva. Banco: correção sem evidência, encerramento pelo próprio corretor, salto de Aberta para Encerrada, mudança da encerrada, apagar evidência e mudar o histórico recusados. Navegador: correção, aceite e ficha sem formulários. Prova P1. |
| E-mail repetido pela fila não cria uma nova advertência | Aplicação `quality_queue_repetition_does_not_create_new_warning_and_failure_is_visible`: emissão repetida com a mesma chave devolve a resposta registrada; a mesma chave de deduplicação na fila é recusada (23505); entrega feita antes da queda e repetida pela fila gera um aviso; duas rodadas da fila não mudam nada; contagens de advertência, revisões, envios e mensagens iguais. Reenvio de envio entregue ou pendente recusado ("depois de falha"); com o serviço fora, a ficha mostra "Falha de comunicação" e o reenvio cria a tentativa 2, que é entregue; destinatário que perdeu o vínculo gera falha visível sem aviso. Banco: tentativa sem falha anterior recusada. A expressão "e-mail" do critério corresponde, nesta versão, ao aviso na caixa de avisos (e-mail externo é limite da decisão 0027, D9). Prova P3. |
| Fornecedor restrito não vê ocorrência de outra obra nem anexo fora do escopo | Aplicação `quality_restricted_supplier_sees_neither_other_work_nor_attachment_out_of_scope`: o fornecedor do contrato A não vê obras, recebe só a advertência do seu contrato, sem a revisão em rascunho; a advertência e a NC da obra B, por qualquer combinação de identificadores, dão `quality_unavailable`; o próprio anexo sai sem localização; anexo da obra B, anexo do rascunho, evidência da NC e troca de anexo entre advertências dão `quality_unavailable`; fornecedor de outro contrato não é aceito como destinatário; arquivo da obra A não entra na advertência da obra B; o fornecedor A não responde à advertência B (aplicação e banco). Banco, pelo papel de execução: zero linhas de B e do rascunho em todas as tabelas; função interna sem permissão; leitura da entrega só sem pessoa na transação. Navegador: fornecedor vê só "Advertências recebidas". Prova P4. |

Experiência: a lista da obra põe primeiro o que está vencido ou perto do prazo, com aviso em texto e prazo; a ficha mostra bloqueios com o motivo e a saída real (por exemplo, "Envie o arquivo em Documentos e volte a esta ficha"); a resposta do destinatário é um campo de texto na própria ficha. Recusa por versão antiga mantém o texto digitado (navegador: outra sessão altera a NC pela API enquanto a correção está digitada; a recusa diz "continua no formulário", o campo mantém o texto, o aviso "O formulário mantém o que você digitou" aparece e o reenvio grava).

## Testes negativos exigidos

| Cenário | Onde |
|---|---|
| Empresa errada | Aplicação `quality_wrong_company_and_wrong_work_get_the_same_answer`: pessoa de outra empresa recebe `quality_unavailable` em consulta e comandos; contexto de outra empresa, `context_changed`; banco: zero linhas. HTTP: obra e NC de outra empresa com o mesmo texto da inexistente (404), comandos 404. |
| Obra errada e troca de ID | NC da obra A citada com a obra B, folha do diário inexistente, documento de outra obra (aplicação e inserção direta no banco), anexo de advertência trocado, evidência inexistente pela rota de arquivo (HTTP 404). |
| Versão antiga e concorrência | `quality_old_version_keeps_typed_text_and_concurrent_acceptance_has_one_winner`: versão antiga com `version_conflict` e a mensagem do formulário mantido; encerrar e devolver ao mesmo tempo na mesma versão (duas pessoas que conferem): um vence, o outro recebe `version_conflict`, histórico com 5 passos; rascunho alterado por outro gestor. HTTP: 409 com a mesma mensagem. Banco: avanço de versão fora de um recusado. |
| Duplicidade e repetição | Mesma chave com o mesmo pedido devolve a resposta (`replayed`); com outro pedido, `operation_key_reused`; evidência repetida `quality_duplicate`; fila acima. |
| Sem permissão e segregação | Abrir NC sem Conferir medição; corrigir sem ser o responsável; preparar advertência sem ser gestor (`quality_manager_denied`); receita recusada (aplicação e banco); quem escreveu não emite (aplicação e banco); responder sem ser destinatário (`quality_recipient_denied`). Banco: em nome de outra pessoa, responsável sem Registrar execução, prazo fora do limite, colunas permanentes e lista de quem escreveu sem permissão do papel de execução, `TRUNCATE` recusado (`quality_database_guards_refuse_direct_instructions`). |
| Entrada inválida | Ação inexistente, campos demais, sem chave de operação (`operation_key_required`); HTTP: sem CSRF 403, sem chave 400, campo desconhecido 400, acima de 64 KiB 413, consultas e alvos de arquivo malformados 400. |
| Comunicação de erro | Mensagens com motivo e saída real, terminando em "Nada foi gravado." quando nada mudou; teste unitário confere que os textos não citam banco, tabela nem travessão. |
| Sanção e contratação pública | A ficha diz que o sistema não calcula multa, desconto nem sanção (conferido no teste e no navegador). Nenhuma obrigação de contratação pública. |

## Regras desligadas

Cada prova desliga juntas as camadas da mesma regra (aplicação e banco), roda o teste contra o banco descartável e restaura por cópia com SHA-256 conferido. Registro completo, com trechos, SHA-256 antes, desligado e restaurado e as linhas da falha, em [regras-desligadas.log](issue-029/local/regras-desligadas.log). Em todas, o ato passou a ser aceito e o teste falhou na asserção da própria regra ("o ato devia ser recusado" ou "rascunho escondido"). Uma primeira rodada (antes de `cargo fmt`) foi descartada e está explicada no registro: em P2 o ramo de emissão do gatilho ainda recusava a mudança com outro código, e a prova passou a desligar também essa camada.

| ID | Regra desligada (camadas) | Falha |
|---|---|---|
| P1 | Correção só com evidência da correção do ciclo (aplicação e `guard_quality_nc`) | informar a correção sem evidência foi aceito |
| P2 | Revisão emitida é definitiva (aplicação `draft_only` e bloco da emitida em `guard_quality_warning_revision`, que também protege o ramo de emissão) | gravar a revisão emitida foi aceito |
| P3 | Nova tentativa só depois de falha (aplicação e `guard_quality_warning_send`) | reenvio de envio entregue foi aceito |
| P4 | Rascunho só para gestor (filtro da aplicação e `quality_revision_reader`) | o fornecedor viu a revisão 2 em rascunho |

## Gates

Registros em [gates](issue-029/local/gates/), todos depois da última mudança de código, numa só rodada (horários em [horarios.txt](issue-029/local/gates/horarios.txt); comando no início de cada registro; chaves lidas de arquivo fora do repositório e não registradas). SHA-256 dos arquivos de código desta issue no início e no fim da rodada em [codigo-sha256-inicio.txt](issue-029/local/codigo-sha256-inicio.txt) e [codigo-sha256-fim.txt](issue-029/local/codigo-sha256-fim.txt). Uma rodada anterior foi interrompida por disco cheio (o cache incremental de compilação ocupava 23 GB) e um aviso do clippy no arquivo de testes; o cache foi apagado, o aviso corrigido e a rodada inteira refeita com `CARGO_INCREMENTAL=0` (não muda as flags de compilação). As provas de regra desligada rodaram antes da rodada, com o mesmo código da aplicação e da migração.

| Gate | Resultado |
|---|---|
| `cargo fmt --all -- --check` | rc=0 |
| `cargo xtask check` | rc=0; repetido depois da última mudança da documentação ([xtask-check-docs.log](issue-029/local/gates/xtask-check-docs.log)) |
| Clippy SSR (`--workspace --all-targets -D warnings`) | rc=0 |
| Clippy WASM (`hydrate`, `wasm32-unknown-unknown`) | rc=0 |
| Testes nativos `cargo test --locked --workspace` | 480 passaram, 0 falharam, 331 ignorados (dependem de banco ou navegador), em 66 resultados; 6 desta issue (5 do domínio, 1 das mensagens) |
| Persistência com PostgreSQL (`--ignored`) | 108 passaram, 0 falharam (lista de versões até a 55, papel de execução sem DDL) |
| Aplicação com PostgreSQL (`--ignored --test-threads=1`) | 166 passaram, 0 falharam (7 desta issue), 09:41 a 10:07 UTC |
| HTTP (`canteiro-api --test auth`, banco de desenvolvimento) | 25 passaram, 0 falharam (1 desta issue) |
| `cargo xtask build` e `cargo xtask budget` | rc=0; WASM 1.024.307 de 1.048.576 B (Brotli), JS 9.296 B, CSS 18.027 B. O limite não foi alterado (antes desta issue, 1.010.438 B; acréscimo de 13.869 B; folga de 24.269 B) |
| Verificador de cálculo retirado de `target/site` antes do orçamento e regenerado depois | rc=0 (o diretório não existia antes do orçamento; regenerado depois) |
| Navegador, todos os arquivos numa rodada, sem filtro (`--no-fail-fast -- --ignored --nocapture`) | 31 passaram, 0 falharam, em 18 arquivos (20 resultados; 1 desta issue, `quality_works_in_the_browser`; os ensaios que usam a preparação da ordem de início, agora `ready_as`, também passaram), 10:24 a 10:45 UTC |
| Banco de desenvolvimento | Migrado pelo papel de migração até a 0055, sem superusuário, SHA-384 `66bc33e4...f4a9da6` registrado e igual ao do arquivo ([dev-migrate.log](issue-029/local/dev-migrate.log)); conferido de novo na rodada |

Limites de tentativa do banco de desenvolvimento limpos antes do HTTP (0 linhas) e do navegador (375 linhas) com `DELETE FROM canteiro_auth.rate_limits;` ([rate-limits-http.log](issue-029/local/gates/rate-limits-http.log), [rate-limits-e2e.log](issue-029/local/gates/rate-limits-e2e.log)).

Capturas a 360 e 1280 px da rodada final, abertas e conferidas: [NC aberta pelo teclado](issue-029/local/capturas/quality-nc-aberta-1280.png) ([360](issue-029/local/capturas/quality-nc-aberta-360.png)), [versão antiga com o texto mantido](issue-029/local/capturas/quality-versao-antiga-1280.png) ([360](issue-029/local/capturas/quality-versao-antiga-360.png)), [NC encerrada](issue-029/local/capturas/quality-nc-encerrada-1280.png) ([360](issue-029/local/capturas/quality-nc-encerrada-360.png)), [advertência em rascunho](issue-029/local/capturas/quality-advertencia-rascunho-1280.png) ([360](issue-029/local/capturas/quality-advertencia-rascunho-360.png)), [advertência emitida e entregue](issue-029/local/capturas/quality-advertencia-emitida-1280.png) ([360](issue-029/local/capturas/quality-advertencia-emitida-360.png)) e [fornecedor](issue-029/local/capturas/quality-fornecedor-1280.png) ([360](issue-029/local/capturas/quality-fornecedor-360.png)). Teclado: abrir a NC, encerrar e emitir foram feitos com Tab a partir do título e Enter (asserções do ensaio). A página não rola na horizontal, todo campo tem rótulo e não há ids repetidos (asserções do ensaio). SHA-256 em [SHA256SUMS](issue-029/local/SHA256SUMS), gerado depois do último registro; manifesto em [manifest.txt](issue-029/local/manifest.txt).

## Revisão adversarial própria

- Concorrência: aceite e devolução simultâneos na mesma versão; a NC e a advertência têm versão própria, conferida por todos os comandos e pelo banco.
- Saldo: não se aplica (sem valor financeiro).
- Empresa e obra erradas, troca de ID: cobertas em aplicação, banco e HTTP; o rascunho dependia só do banco para ficar fora do alcance do fornecedor, e a aplicação passou a repetir o filtro (prova P4 desliga as duas camadas).
- Versão antiga: a tela não substitui o formulário em nenhuma recarga; os valores digitados ficam guardados por ação e campo e só são limpos depois de uma gravação aceita.
- Duplicidade: chave de operação, chave de deduplicação da fila, entrega idempotente pela origem e reenvio só depois de falha.
- Comunicação de erro: PDF sem cópia segura e imagem que não pôde ser limpa recebem mensagem com a saída real (nova versão em Documentos); a falha de entrega aparece como "Falha de comunicação" na ficha e no histórico.
- Arquivos: PDF é entregue pela cópia segura (a primeira versão entregava o original; corrigido antes da rodada).

## Limites

- E-mail externo não é enviado; a comunicação é o aviso na caixa de avisos do destinatário (decisão 0027, D9).
- Não há arquivo de relatório da advertência para baixar; a ficha reúne revisões, anexos, resumo, envios e respostas. OP15 cita "relatório"; esta versão não gera documento próprio.
- Gestores e destinatário veem os e-mails uns dos outros na ficha da advertência.
- Sem aviso na caixa de pendências ao responsável quando a NC é aberta ou devolvida.
- O envio de arquivo é feito na tela Documentos; a ficha de qualidade só escolhe arquivos já aceitos.
- Não há teste próprio de que o administrador da empresa sem vínculo na obra não vê as NCs; a regra é a mesma conferência de Consultar na obra testada com quem não tem vínculo.
- A integração contínua (PostgreSQL 17.7) não foi executada nesta máquina.
- Não há aprovação comercial nem aceite do responsável pelo produto; as decisões da 0027 estão pendentes de confirmação.
