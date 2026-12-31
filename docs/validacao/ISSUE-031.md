# Validação da issue #31

## Objeto

Medições, competências e sequência cronológica: capa da medição (contrato, obra, número sequencial, período, competência, parcial ou final, cronograma, motivo do atraso, ritmo, percentual físico acumulado e justificativa), última medição elegível e controle de período e versão, registro mensal Sem avanço separado da Medição financeira, rascunho e seleção das evidências existentes, sem liberação de faturamento. Quantitativos e valores do período são da issue 32 (MED05) e não foram implementados; a coluna de valor do período é o ponto de extensão e nenhum teste afirma valores além do zero do Sem avanço.

Testado: ramo `claude/charming-curie-n1nhbt` a partir do commit base `8b30119` ([gates/base-commit.txt](issue-031/local/gates/base-commit.txt)), com as alterações desta issue ainda não integradas; o commit da entrega é o que contém este arquivo. PostgreSQL local 16.15 (a integração contínua usa 17.7 e não foi executada nesta máquina). Bancos de teste descartáveis por teste e o banco de desenvolvimento local. Navegador: Chrome for Testing 156 em `/opt/cft`. Dados fictícios em todos os testes.

Entregas:

- Migração `0059_measurements.sql`: tabelas `measurements` e `measurement_evidence`, funções internas de período, última medição viva e opções de evidência, gatilhos `guard_measurement` e `guard_measurement_evidence`, isolamento por empresa forçado, leitura só com Consultar no contrato, bloqueio de esvaziamento e índices únicos (detalhe em [persistência](../persistencia.md)). Permissões do papel de execução em `migration.rs`, só nas colunas listadas.
- Domínio `crates/domain/src/measurement.rs` (competência, mês civil, cronologia com sobreposição e lacuna, vigência, término formal, paralisação do contrato inteiro, percentual físico exato, textos e escolhas) com 7 testes.
- Persistência `crates/persistence/src/measurements.rs` e teste de banco `measurements_database_tests.rs`.
- Contratos: três comandos novos no comando genérico de contratos (`prepare_measurement`, `save_measurement`, `decide_measurement`) e a seção `measurement` da ficha.
- Aplicação `contract_measurements.rs` (comandos, leitura da seção, auditoria) e 6 eventos novos no histórico (`history.rs`).
- Tela: seção "Medições" na ficha do contrato (`crates/web/src/contracts/measurement.rs`), com atalho "Ir para as medições" no topo.
- Documentação: [decisão 0029](../decisoes/0029-medicoes-capa-cronologia.md) (M1 a M17, pendentes de confirmação), [regras de orçamentos e medições](../regras/orcamentos-medicoes.md) (MED01, MED02, MED03, MED06), [contratos](../contratos.md), [modelo de dados](../modelo-dados.md), [permissões](../permissoes-alcadas.md), [persistência](../persistencia.md), [desenvolvimento](../desenvolvimento.md). A política de cálculo não mudou (os dois tipos já estavam em [cálculos 6](../regras/calculos.md) e a cadeia de reabertura em [cálculos 4](../regras/calculos.md)); por isso não há política nova.

## Critérios de aceite

| Critério | Resultado | Onde |
|---|---|---|
| Período sobreposto ou anterior inconsistente é recusado | Passou. Domínio: primeira medição no início da ordem de início, sobreposição e lacuna com o número e as datas da medição anterior, vigência, término formal, mês civil e fim da parcial. Integração: período sobreposto (`contract_measurement_chronology`, "se sobrepõe à medição nº 1", com as datas), lacuna ("deixa sem medição os dias", com a data), primeira capa fora do início da execução, parcial que termina antes do fim do mês, fim antes do início e período em dois meses. As camadas do banco (cronologia no gatilho e índice da competência) foram exercitadas pela prova P3, desligadas junto com o domínio | `measurement_cover_chronology_and_no_progress` |
| Duas capas concorrentes não recebem mesma sequência nem ultrapassam a última elegível | Passou. Duas preparações simultâneas pela aplicação, duas vezes: uma entra, a outra recebe `contract_measurement_open_draft` ou `contract_measurement_duplicate`; os números ficam 1 e 2. Barreira determinística no banco: a segunda inclusão espera a trava do contrato (conferido em `pg_stat_activity`), e depois da primeira é recusada; números 1, 2 e 3 | `measurement_concurrent_covers_never_share_a_number` |
| Registro zero preserva competência e justificativa sem gerar parcela faturável | Passou. O Sem avanço grava competência, justificativa, valor zero e o percentual da anterior (o digitado é ignorado); `billing_released` é falso e o papel de execução não tem permissão para gravá-lo (instrução direta recusada); a restrição do valor zero foi exercitada pela prova P4; a medição financeira fica com valor nulo e o registro é recusado (`contract_measurement_financial`) | `measurement_cover_chronology_and_no_progress` |
| Alterar contrato/obra de rascunho com itens requer confirmação e validação do contexto | Passou. Com evidências escolhidas, mudar o contrato e a obra sem confirmar é recusado (`contract_measurement_context_confirm`, com a contagem e o texto mantido); sem Registrar execução na obra de destino, `contract_measurement_denied`; confirmado, as evidências são conferidas de novo e as que não servem saem ("1 evidência(s)"); o banco recusa mudar o contexto com evidências antigas e evidência de outra obra; medição já consolidada não muda de contexto (`contract_measurement_context_locked`). Os "itens" desta etapa são as evidências; os quantitativos (issue 32) seguirão a mesma confirmação | `measurement_context_change_needs_confirmation_and_revalidates` |
| Medição com sucessora consolidada não pode ser reaberta; checagem e bloqueio da cadeia na mesma transação | Passou. Reabrir a nº 1 com a nº 2 consolidada: `contract_measurement_successor`, "medição nº 2, consolidada, sucede esta"; a ficha mostra o motivo no lugar do botão. Barreira determinística: a reabertura da nº 2 pelo banco espera a trava do contrato enquanto outra transação grava a nº 3 e, depois, vê a sucessora e é recusada ("medição nº 3, em rascunho, sucede esta"). Pela aplicação, reabrir a última e preparar a próxima ao mesmo tempo: só uma passa | `measurement_reopen_with_successor_is_refused_under_the_lock` |

Experiência: o formulário começa por Tipo, Etapa e período; a ficha explica que Sem avanço registra a competência sem execução, com valor zero e sem parcela faturável, e que a Medição financeira fica em rascunho até os quantitativos; sugere o próximo período da cronologia e, com o período inteiro dentro de paralisação do contrato inteiro, sugere Sem avanço ([captura](issue-031/local/capturas/contracts-medicao-rascunho-1280.png)).

## Regras vinculadas e outras conferências

| Regra | Resultado | Teste |
|---|---|---|
| MED01 | A capa nasce antes de qualquer quantitativo; a obra é do próprio contrato (chave estrangeira); contrato sem ordem de início autorizada ou fora de Em andamento e Paralisado não tem medição | `measurement_cover_chronology_and_no_progress`, `measurement_respects_whole_contract_pause_and_status` |
| MED02 | Cronograma Atrasado exige motivo; fim antes do início recusado; Sem avanço final recusado | `measurement_cover_chronology_and_no_progress` |
| MED03 | Ver critério 3; a financeira não é consolidada nesta versão (aplicação e banco) | idem |
| MED06 | Percentual abaixo do anterior recusado na aplicação e no banco, com mensagem sobre o aditivo inexistente | idem |
| PA-01 | Medição financeira de período inteiro dentro de paralisação do contrato inteiro recusada (`contract_measurement_paused`) e a ficha sugere Sem avanço; contrato Concluído sem nova capa. Paralisação de grupo não bloqueia a capa (M10), sem teste próprio | `measurement_respects_whole_contract_pause_and_status` |
| Segregação | Quem escreveu o rascunho não registra (`contract_measurement_segregation`), também pelo banco | `measurement_cover_chronology_and_no_progress` |
| Data de Brasília | O banco usa a data de Brasília (`contract_today`) para o início até hoje e o registro a partir do último dia do período; os testes de integração usam meses passados e o ensaio do navegador, no mês corrente, mostrou a data a partir da qual o registro é possível. Recusa de período futuro e de registro antes do fim do período sem teste de integração próprio | integração e navegador |

## Testes negativos exigidos

| Caso | Teste e resultado |
|---|---|
| Concorrência | duas capas simultâneas (aplicação e barreira no banco); reabertura simultânea à sucessora (barreira no banco e aplicação) |
| Repetição idempotente | gravar o rascunho com a mesma chave duas vezes devolve a resposta registrada (`replayed`) e a versão avança uma vez; segunda capa com rascunho aberto: `contract_measurement_open_draft` |
| Versão antiga | gravar o rascunho com versão anterior: `version_conflict`, mensagem "continua na tela" |
| Empresa e vínculo errados, troca de ID | membro da empresa sem vínculo no contrato: `contract_unavailable` (a mesma resposta de contrato inexistente) e nenhuma linha visível; obra que não é do contrato: `contract_measurement_input`. Pessoa de outra empresa e ID de medição de outro contrato sem teste próprio nesta issue (a leitura por empresa é forçada no banco, conferida pelo teste de banco) |
| Autorização indevida | sem Registrar execução: `contract_measurement_denied`; sem Conferir medição: `contract_measurement_review_denied` |
| Instrução direta pelo papel de execução | liberação, número escolhido, exclusão, consolidação por quem não confere, mudança da consolidada, segunda capa com rascunho aberto, edição por quem só consulta, evidência de outra obra, mudança de contexto com evidência, reabertura com sucessora (barreira), reaberta virando financeira: todas recusadas pelo banco |
| Funções e tabelas | funções internas fora do PUBLIC e do papel de execução; RLS forçada nas duas tabelas; sem DELETE na capa e sem TRUNCATE; colunas gravadas pelo banco sem UPDATE (`measurement_functions_are_not_public_and_tables_keep_their_records`) |
| HTTP | os três comandos novos sem CSRF, com contrato inexistente e com campo desconhecido (inclusive `period_amount` dentro da capa) são recusados (`crates/api/tests/auth/contracts.rs`) |
| Navegador | recusa da justificativa curta com o texto mantido; leitor sem formulários |

## Regras desligadas

Registro completo em [regras-desligadas.log](issue-031/local/regras-desligadas.log). Cada prova desliga juntas todas as camadas da regra, roda o teste da aplicação contra banco descartável, restaura por cópia (cópia de segurança com o caminho completo no nome) e confere o SHA-256. As 11 provas falharam na asserção do próprio teste, e todos os arquivos voltaram ao SHA-256 original.

| Prova | Regra e camadas desligadas | Resultado |
|---|---|---|
| P1 | Uma capa aberta por contrato: aplicação, gatilho e índice único do rascunho | Falhou na asserção do código: a segunda capa simultânea foi recusada por outra regra (cronologia: a anterior está em rascunho), não pela capa aberta. **A prova mostra que a cronologia é uma segunda defesa na aplicação, não que a duplicidade passaria** |
| P2 | Trava do contrato no gatilho e índices do rascunho e da competência | Falhou na asserção da mensagem: sem a trava, a segunda inclusão esperou só no índice do número e recebeu chave duplicada em `measurements_number`, que não foi desligado; o número único continua como última defesa |
| P3 | Sobreposição e lacuna: domínio, cronologia do banco e índice da competência | Falhou na asserção: o período sobreposto foi aceito |
| P4 | Valor zero do Sem avanço: gatilho e duas restrições | Falhou na asserção: o valor gravado deixou de ser 0 |
| P5 | Confirmação da mudança de contexto: aplicação, gatilho e chave estrangeira da evidência | Falhou na asserção: o banco aceitou o contexto novo com evidência antiga |
| P6 | Sucessora na reabertura: aplicação e gatilho | Falhou na asserção: a nº 1 foi reaberta com a nº 2 consolidada |
| P7 | Trava do contrato na reabertura e índices do rascunho e da competência | Falhou na asserção: a reabertura não esperou a trava |
| P8 | MED06: domínio e gatilho | Falhou na asserção: o percentual abaixo do anterior foi aceito |
| P9 | PA-01: aplicação e banco | Falhou na asserção: a financeira de mês paralisado foi aceita |
| P10 | Segregação: aplicação, gatilho e restrição | Falhou na asserção: quem escreveu registrou |
| P11 | Reaberta continua Sem avanço: aplicação e gatilho | Falhou na asserção: a reaberta virou financeira |

Uma rodada anterior das provas P1 a P10, sobre código que depois mudou só nas mensagens e na regra de P11, teve o mesmo resultado e foi substituída pela rodada final.

## Gates

Registros em [gates](issue-031/local/gates/), todos depois da última mudança de código, numa só rodada, de 00:39 a 01:52 UTC de 31/12/2026 (horários em [horarios.txt](issue-031/local/gates/horarios.txt); comando no início de cada registro; chaves lidas de arquivo fora do repositório e não registradas). SHA-256 dos arquivos de código desta issue no início e no fim da rodada em [codigo-sha256-inicio.txt](issue-031/local/codigo-sha256-inicio.txt) e [codigo-sha256-fim.txt](issue-031/local/codigo-sha256-fim.txt), iguais.

| Gate | Resultado |
|---|---|
| `cargo fmt --all -- --check` | rc=0 |
| `cargo xtask check` | rc=0; repetido depois da última mudança da documentação ([xtask-check-docs.log](issue-031/local/gates/xtask-check-docs.log)) |
| Clippy SSR (`--workspace --all-targets -D warnings`) | rc=0 |
| Clippy WASM (`hydrate`, `wasm32-unknown-unknown`) | rc=0 |
| Testes nativos `cargo test --locked --workspace` | 497 passaram, 0 falharam, 353 ignorados (dependem de banco ou navegador), em 66 resultados; 7 desta issue (domínio da medição) |
| Persistência com PostgreSQL (`--ignored`) | 112 passaram, 0 falharam (1 desta issue; migração do zero reprodutível e lista de versões até a 59) |
| Aplicação com PostgreSQL (`--ignored --test-threads=1`) | 182 passaram, 0 falharam (5 desta issue) |
| HTTP (`canteiro-api --test auth`, banco de desenvolvimento) | 25 passaram, 0 falharam (o de contratos cobre os três comandos novos) |
| `cargo xtask build` e `cargo xtask budget` | rc=0; WASM 1.043.124 de 1.048.576 B (Brotli), JS 9.301 B, CSS 18.088 B. O limite não foi alterado (antes desta issue, 1.035.438 B; acréscimo de 7.686 B; folga de 5.452 B) |
| Verificador de cálculo retirado de `target/site` antes do orçamento e regenerado depois | rc=0 |
| Navegador, todos os arquivos numa rodada, sem filtro (`--no-fail-fast -- --ignored --nocapture`) | 33 passaram, 0 falharam, em 18 arquivos (20 resultados; 1 desta issue, `contract_measurement_works_in_the_browser`) |
| Banco de desenvolvimento | Migrado pelo papel de migração até a 0059, SHA-384 `512540ec...16410097` igual ao do arquivo ([gates/dev-migrate.log](issue-031/local/gates/dev-migrate.log)) |

Limites de tentativa do banco de desenvolvimento limpos antes do HTTP (375 linhas) e do navegador (11 linhas) com `DELETE FROM canteiro_auth.rate_limits;` ([rate-limits-http.log](issue-031/local/gates/rate-limits-http.log), [rate-limits-e2e.log](issue-031/local/gates/rate-limits-e2e.log)).

Capturas a 360 e 1280 px da rodada final, abertas e conferidas: [rascunho Sem avanço](issue-031/local/capturas/contracts-medicao-rascunho-1280.png) ([360](issue-031/local/capturas/contracts-medicao-rascunho-360.png)), [quem confere](issue-031/local/capturas/contracts-medicao-conferencia-1280.png) ([360](issue-031/local/capturas/contracts-medicao-conferencia-360.png)), [quem só consulta](issue-031/local/capturas/contracts-medicao-consulta-1280.png) ([360](issue-031/local/capturas/contracts-medicao-consulta-360.png)); registro do ensaio em [contract-measurement.json](issue-031/local/capturas/contract-measurement.json). Teclado: a recusa e a preparação foram feitas pelo teclado (foco no título da seção, Tab até o botão, Enter). Como o ensaio prepara a capa do mês corrente, o registro do Sem avanço pelo navegador só acontece quando o período já terminou; na rodada final a ficha mostrou "Disponível a partir de" e o registro ficou coberto pelos testes de integração.

## Banco de desenvolvimento

A migração foi aplicada pelo papel de migração, sem superusuário. Depois da primeira aplicação, a 0059 (ainda não integrada) mudou; o migrador retirou os objetos da 0059 e a linha 59 do registro de migrações e aplicou de novo. SHA-384 registrado igual ao do arquivo ([dev-migrate.log](issue-031/local/dev-migrate.log)) e conferido de novo na rodada ([gates/dev-migrate.log](issue-031/local/gates/dev-migrate.log)).

## Revisão adversarial própria

- Concorrência: todo ato trava o contrato (`FOR UPDATE`, os dois em ordem de identificador ao mudar de contrato) e confere a versão da medição; o banco repete com a trava no gatilho e índices únicos de número, rascunho e competência; barreiras determinísticas nos testes.
- Saldo: nenhum valor é gravado além do zero do Sem avanço; a liberação é sempre falsa; o percentual físico é decimal exato em texto e não alimenta cálculo financeiro nesta etapa.
- Empresa errada e troca de ID: leitura por empresa forçada e conferência na aplicação; testes com membro sem vínculo e obra de fora do contrato; outra empresa e ID de outro contrato sem teste próprio nesta issue.
- Versão antiga: os atos conferem a versão da medição; a tela mantém o que foi digitado.
- Duplicidade: chave de operação, uma capa aberta, uma medição viva por competência, número único.
- Comunicação de erro: cada recusa diz o motivo e o que fazer; nenhuma mensagem oferece saída inexistente (a medição financeira em rascunho é orientada a mudar para Sem avanço ou descartar; a reabertura com sucessora consolidada diz que a correção depende de etapa que ainda não existe).

## Limites

- Decisões M1 a M17 da [decisão 0029](../decisoes/0029-medicoes-capa-cronologia.md) aguardam confirmação; as mais sensíveis são M4 (uma capa aberta por contrato), M5 (competência mensal), M7 (financeira sem consolidação nesta versão) e M15 (sem saída para corrigir competência com sucessora consolidada).
- Quantitativos, valores, percentual financeiro, total positivo e liberação são das issues 32 e 36. A "medição financeira" desta versão é só a capa em rascunho.
- Redução do percentual físico e medição depois do término formal dependem do aditivo (issue 40).
- A lista de evidências da tela é a do período gravado ou sugerido; ao mudar as datas, a lista atualiza depois de gravar.
- O segundo fator é conferido pela aplicação; o banco confere vínculo, autoria e segregação.
- Mover o rascunho mais recente para outro contrato faz o próximo número do contrato de origem voltar a ser o dele.
- PostgreSQL local 16.15; a integração contínua usa 17.7 e não foi executada nesta máquina.
- Revisão independente fica para o revisor da etapa.
