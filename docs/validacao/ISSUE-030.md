# Validação da issue #30

## Objeto

Paralisação, retomada e registro de ajuste de prazo: ordem de paralisação do contrato inteiro ou de um grupo do cronograma aprovado, com termo assinado próprio, causa, justificativa, responsável, percentual físico exato, evidência de comunicação, fotos históricas e autorização segregada; ordem de retomada com data, justificativa, documento e autorização; registro privado de ajuste de prazo (equivalente ao apostilamento) com memória, aprovação, cronograma compatível e aplicação uma única vez, sem alterar a vigência; recusa de sobreposição na mesma frente; projeção separada do prazo formal; bloqueio da execução no escopo parado (diário) com ocorrência de execução irregular que não libera cobrança; contenção pela vigência até existir o aditivo (issue 40).

Testado: ramo `claude/charming-curie-n1nhbt` a partir do commit base `82a1825` ([gates/base-commit.txt](issue-030/local/gates/base-commit.txt)), com as alterações desta issue ainda não integradas; o commit da entrega é o que contém este arquivo. PostgreSQL local 16.15 (a integração contínua usa 17.7 e não foi executada nesta máquina). Bancos de teste descartáveis por teste e o banco de desenvolvimento local. Dados fictícios em todos os testes; imagens e documentos gerados no próprio teste.

Entregas:

- Migração `0057_contract_pauses.sql`: cinco tabelas, gatilhos de guarda e de transição, funções internas e uma de leitura, substituição de `guard_contract`, `guard_contract_status_event`, `guard_contract_schedule_start` e das funções de conteúdo do diário, e o gatilho novo `guard_field_diary_pause` (detalhe em [persistência](../persistencia.md)). Permissões do papel de execução em `crates/persistence/src/migration.rs`; lista de versões até a 57 em `database_tests.rs`.
- Domínio `crates/domain/src/pause.rs` (dias, intervalos semiabertos por frente, conflito, conteúdo e limites, percentual exato) com 7 testes; política `C360-PARALISACAO-1` em [cálculos 9.3](../regras/calculos.md).
- Aplicação `contract_pauses.rs` (cinco comandos no comando genérico de contratos, leitura da seção, caixa de pendências, histórico com 11 eventos novos em `history.rs`) e o bloqueio do diário em `field_diaries.rs`.
- Tela: seção "Paralisação" na ficha do contrato (`crates/web/src/contracts/pause.rs`), com atalho no topo.
- Documentação: [decisão 0028](../decisoes/0028-paralisacao-retomada.md) (P1 a P17, pendentes de confirmação), [contratos](../contratos.md), [modelo de dados](../modelo-dados.md), [permissões](../permissoes-alcadas.md), [persistência](../persistencia.md), [diário](../diario-obra.md), [desenvolvimento](../desenvolvimento.md).

## Critérios de aceite

| Critério | Resultado | Onde |
|---|---|---|
| Parada 10/03 e retomada 13/03 apuram 3 dias; registro aprovado aplica 3 dias à execução uma vez e mantém a vigência | Passou. Domínio: 10/03 a 13/03 e 01/07 a 04/07 são 3 dias. Integração: paralisação de 3 dias, retomada, registro de ajuste aprovado por quem tem Aprovar alteração, aplicação recusada antes do cronograma compatível, duas aplicações simultâneas (uma aplica), repetição recusada com `contract_adjustment_applied`; prazo formal = término da ordem de início + 3 e vigência igual à original | `pause::tests::criterion_dates_count_three_days`; `pause_resume_and_adjustment_count_once_and_keep_the_validity`; prova P2 |
| Intervalo sobreposto na mesma frente é recusado com indicação do conflito | Passou. Duas ordens sobrepostas simultâneas: uma entra; a outra recebe `contract_pause_overlap`, `contract_pause_open` ou `version_conflict` e só uma linha existe. Sobreposição com ordem em preparação e entre grupo e contrato inteiro recusada com número, frente e datas da outra, na aplicação e no banco | os dois testes de integração; prova P1 |
| Paralisação parcial não prorroga todo o contrato sem instrumento próprio | Passou. A parcial não muda a situação do contrato; só a frente acumula dias; depois da aplicação, o prazo formal do contrato inteiro continua o término da ordem de início e o do grupo vai ao fim da vigência | `pause_front_validity_company_swap_and_database_guards` |
| Contrato parado mantém saldos, documentos e atos administrativos; novas execuções não são autorizadas; ocorrência irregular registrada sem liberar cobrança | Passou na extensão desta etapa. Diário recusa o serviço parado ao gravar, anexar foto, enviar e confirmar (aplicação e banco) e não o oferece no dia; dia anterior ao início segue livre; ocorrência registrada; o banco recusa ocorrência com `billing_released = true`. Lista de atos abaixo | testes de integração; prova P4 |
| Projeção além da vigência bloqueia consolidação e retomada com esse prazo; requer aditivo (issue 40), sem contorno | Passou. Frente com projeção além da vigência mostra a contenção; retomada de 3 dias recusada com `contract_pause_beyond_validity` e pelo banco; retomada de 2 dias aceita; ajuste termina no fim da vigência. A mensagem diz que ampliar a vigência depende de aditivo que ainda não existe e não oferece outra saída | `pause_front_validity_company_swap_and_database_guards`; `pause_functions_are_not_public_and_tables_keep_their_records`; prova P3 |

Experiência: a linha do tempo de cada frente separa dias de paralisação, prazo formal, dias ainda não consolidados, paralisação em aberto com a contagem provisória e o que falta para retomar (ordem, documento, quem prepara e quem autoriza), projeção e vigência "sem alteração pela paralisação" ([captura](issue-030/local/capturas/contracts-paralisacao-ajuste-1280.png)).

## Atos durante a paralisação

Bloqueados no escopo parado (contrato inteiro ou grupo, no intervalo `[início, retomada)`):

| Ato | Aplicação | Banco |
|---|---|---|
| Gravar folha do diário com serviço da frente parada no dia | `field_diary_service_paused` | `guard_field_diary_content` |
| Anexar foto ligada a serviço da frente parada | `field_diary_service_paused` | `guard_field_diary_content` (fotos) |
| Enviar para conferência e confirmar revisão com esse serviço (também rascunho gravado antes da autorização) | `field_diary_service_paused` | `guard_field_diary_pause` |
| Escolher o serviço parado na folha do dia | não é oferecido | `field_diary_paused` informa a ficha |
| Preparar outra paralisação sobreposta na mesma frente, ou qualquer uma com o contrato inteiro paralisado | `contract_pause_overlap`, `contract_pause_status` | `guard_contract_pause`, índice `contract_pauses_open` |
| Passar a situação manualmente para Paralisado ou de volta para Em andamento, ou corrigir esses eventos | recusado (`OwnRecord`) | `guard_contract`, `guard_contract_status_event` |
| Registrar ocorrência irregular com cobrança liberada | não existe na tela | restrição `billing_released = false` |

Permitidos (atos administrativos e de gestão; nenhum deles é tocado pela paralisação):

- Ficha do contrato: consultar, gestores (incluir, inativar), pendência administrativa e seus eventos, histórico e caixa de pendências.
- Documentos e assinaturas da referência do contrato e da obra; fotos da categoria Fotografia.
- Cronograma: preparar e aprovar reprogramação (inclusive com o novo término do registro de ajuste aprovado).
- Paralisação: preparar, autorizar e descartar retomada; preparar, aprovar, aplicar e descartar registro de ajuste; registrar ocorrência de execução irregular; descartar paralisação em preparação.
- Qualidade: não conformidades e advertências.
- Diário: folhas de outros serviços e de dias fora do intervalo; impedimentos, equipes e observações do dia.
- Medição, faturamento e pagamento ainda não existem nesta versão; quando existirem, a etapa própria decide como tratar o escopo parado.

## Testes negativos exigidos

| Caso | Teste e resultado |
|---|---|
| Concorrência de duas ordens sobrepostas | `pause_resume_and_adjustment...`: duas preparações simultâneas; uma vence, a outra recebe código de sobreposição, de frente aberta ou de versão, e o banco tem uma linha |
| Repetição idempotente | autorização da paralisação com a mesma chave duas vezes ao mesmo tempo: um efeito, a mesma resposta; autorização da retomada repetida com a mesma chave devolve a resposta registrada e, com outra chave, é recusada (`contract_pause_missing`); nova retomada da paralisação já retomada: `contract_pause_resumed` |
| Aplicação dupla do registro de ajuste | duas aplicações simultâneas: uma aplica; a terceira recebe `contract_adjustment_applied` ("não soma os dias") |
| Versão antiga | autorização e retomada com versão anterior: `version_conflict`, mensagem "continua na tela" |
| Empresa e obra erradas, troca de ID | pessoa de outra empresa: `contract_pause_missing` e `context_changed`/`contract_unavailable`; ato com ID de outro registro: `contract_pause_missing` |
| Autorização indevida | gestor e pessoa sem Formalizar: `contract_pause_denied`; sem Aprovar alteração: `contract_adjustment_denied` |
| Instrução direta pelo papel de execução | inclusão por quem não é gestor, antes do início da execução, com o instrumento do contrato, sobreposta, autoautorização, retomada além da vigência, ocorrência com cobrança liberada e exclusão: todas recusadas pelo banco |
| Funções e tabelas | funções internas fora do PUBLIC e do papel de execução; RLS forçada nas cinco tabelas; sem DELETE e TRUNCATE; colunas gravadas pelo banco sem UPDATE |
| HTTP | os cinco comandos novos sem CSRF, com contrato inexistente e com campo desconhecido são recusados (`crates/api/tests/auth/contracts.rs`) |
| Navegador | recusa sem foto com o texto mantido; leitor sem formulários |

## Regras desligadas

Registro completo em [regras-desligadas.log](issue-030/local/regras-desligadas.log). Cada prova desliga juntas todas as camadas da regra, roda o teste da aplicação contra banco descartável, restaura por cópia e confere o SHA-256.

| Prova | Regra e camadas desligadas | Resultado |
|---|---|---|
| P1 | Sobreposição na mesma frente: conflito na aplicação, consulta de sobreposição no gatilho e índice único de frente aberta | Falhou na asserção: as duas preparações simultâneas foram aceitas (2 em vez de 1) |
| P2 | Aplicação única do registro de ajuste: estado na aplicação, condição da atualização na persistência e estado no gatilho | Falhou na asserção: a terceira aplicação recebeu outro código (`contract_adjustment_changed`); a soma dupla continua impedida pela conferência do término anterior, regra distinta que não foi desligada |
| P3 | Projeção além da vigência: quatro pontos da aplicação, dois gatilhos de retomada, gatilho do ajuste e as duas restrições das tabelas | Falhou na asserção: a retomada de 3 dias foi aceita |
| P4 | Execução no escopo parado: lista do dia e conferência dos atos na aplicação e os dois gatilhos do diário | Falhou na asserção: o serviço parado voltou a aparecer na folha do dia |

Duas rodadas anteriores foram descartadas e estão descritas no registro: na primeira, a cópia de segurança do roteiro usava só o nome do arquivo e os dois `contract_pauses.rs` colidiram (o arquivo da aplicação foi reconstruído e conferido pelo SHA-256 original); a segunda, com os mesmos resultados, foi anterior à mudança dos comandos em caixa. A segregação de quem autoriza não tem prova (ver Limites).

## Gates

Registros em [gates](issue-030/local/gates/), todos depois da última mudança de código, numa só rodada de 18:00 a 19:09 UTC (horários em [horarios.txt](issue-030/local/gates/horarios.txt); comando no início de cada registro; chaves lidas de arquivo fora do repositório e não registradas). SHA-256 dos arquivos de código desta issue no início e no fim da rodada em [codigo-sha256-inicio.txt](issue-030/local/codigo-sha256-inicio.txt) e [codigo-sha256-fim.txt](issue-030/local/codigo-sha256-fim.txt), iguais. Uma rodada anterior (16:56) parou no teste da aplicação por estouro de pilha (seção abaixo) e foi descartada.

| Gate | Resultado |
|---|---|
| `cargo fmt --all -- --check` | rc=0 |
| `cargo xtask check` | rc=0; repetido depois da última mudança da documentação ([xtask-check-docs.log](issue-030/local/gates/xtask-check-docs.log)) |
| Clippy SSR (`--workspace --all-targets -D warnings`) | rc=0 |
| Clippy WASM (`hydrate`, `wasm32-unknown-unknown`) | rc=0 |
| Testes nativos `cargo test --locked --workspace` | 488 passaram, 0 falharam, 343 ignorados (dependem de banco ou navegador), em 66 resultados; 7 desta issue (domínio da paralisação) |
| Persistência com PostgreSQL (`--ignored`) | 111 passaram, 0 falharam (1 desta issue; migração do zero reprodutível, papel de execução sem DDL, lista de versões até a 57) |
| Aplicação com PostgreSQL (`--ignored --test-threads=1`) | 174 passaram, 0 falharam (2 desta issue), 18:07 a 18:35 UTC |
| HTTP (`canteiro-api --test auth`, banco de desenvolvimento) | 25 passaram, 0 falharam (o de contratos cobre os cinco comandos novos) |
| `cargo xtask build` e `cargo xtask budget` | rc=0; WASM 1.035.438 de 1.048.576 B (Brotli), JS 9.295 B, CSS 18.027 B. O limite não foi alterado (antes desta issue, 1.026.073 B; acréscimo de 9.365 B; folga de 13.138 B) |
| Verificador de cálculo retirado de `target/site` antes do orçamento e regenerado depois | rc=0 |
| Navegador, todos os arquivos numa rodada, sem filtro (`--no-fail-fast -- --ignored --nocapture`) | 32 passaram, 0 falharam, em 18 arquivos (20 resultados; 1 desta issue, `contract_pause_works_in_the_browser`), 18:50 a 19:09 UTC |
| Banco de desenvolvimento | Migrado pelo papel de migração até a 0057, sem superusuário, SHA-384 `1b7751b3...36e67f1c` registrado e igual ao do arquivo ([dev-migrate.log](issue-030/local/dev-migrate.log)); conferido de novo na rodada ([gates/dev-migrate.log](issue-030/local/gates/dev-migrate.log)) |

Limites de tentativa do banco de desenvolvimento limpos antes do HTTP (375 linhas) e do navegador (375 linhas) com `DELETE FROM canteiro_auth.rate_limits;` ([rate-limits-http.log](issue-030/local/gates/rate-limits-http.log), [rate-limits-e2e.log](issue-030/local/gates/rate-limits-e2e.log)).

Capturas a 360 e 1280 px da rodada final, abertas e conferidas: [paralisação preparada](issue-030/local/capturas/contracts-paralisacao-preparada-1280.png) ([360](issue-030/local/capturas/contracts-paralisacao-preparada-360.png)), [autorizada, contrato Paralisado](issue-030/local/capturas/contracts-paralisacao-autorizada-1280.png) ([360](issue-030/local/capturas/contracts-paralisacao-autorizada-360.png)), [retomada e registro de ajuste preparado](issue-030/local/capturas/contracts-paralisacao-ajuste-1280.png) ([360](issue-030/local/capturas/contracts-paralisacao-ajuste-360.png)), [quem só consulta, sem formulários](issue-030/local/capturas/contracts-paralisacao-consulta-1280.png) ([360](issue-030/local/capturas/contracts-paralisacao-consulta-360.png)). Teclado: abrir a ordem, preparar, autorizar, preparar e autorizar a retomada e preparar o registro de ajuste sem mouse; a recusa sem foto mantém a justificativa digitada ([contract-pause.json](issue-030/local/capturas/contract-pause.json)). Somas em [SHA256SUMS](issue-030/local/SHA256SUMS).

## Pilha dos testes

A primeira rodada de gates parou num teste anterior (`contract_draft_values_formalization_segregation_and_status_follow_the_rules`, issue 23) por estouro da pilha de 2 MiB do teste em compilação de depuração. Os comandos novos aumentavam `ContractCommand` de 184 para 328 bytes; o conteúdo da ordem de paralisação e o da retomada passaram para estruturas próprias em caixa (`pause` e `resume` no JSON), e o comando voltou a 184 bytes. Como o teste continuou no limite (a ficha do contrato ganhou 8 bytes com a seção de paralisação), a segunda metade do seu corpo passou a rodar em futuro próprio (`Box::pin(async { ... })`), sem mudar nenhuma asserção. As provas de regra desligada foram repetidas depois dessas mudanças.

## Revisão adversarial própria

- Concorrência: preparações, autorizações e aplicações travam o contrato (`FOR UPDATE`) e conferem a versão; o banco repete com índice único de frente aberta e com a guarda; testes com duas operações simultâneas.
- Saldo: a paralisação não grava valores nem serviços; o percentual físico é decimal exato em texto e não alimenta cálculo financeiro nesta etapa.
- Empresa e obra erradas, troca de ID: leitura por empresa forçada nas cinco tabelas e conferência na aplicação; testes com outra empresa e com ID de outro registro.
- Versão antiga: todos os atos conferem a versão do contrato e do registro; a tela mantém o que foi digitado.
- Duplicidade: chave de operação, um documento por ato vivo, um registro de ajuste vivo por paralisação, aplicação uma única vez.
- Comunicação de erro: cada recusa diz o motivo e o que fazer; a contenção pela vigência não oferece saída inexistente.

## Limites

- Decisões P1 a P17 da [decisão 0028](../decisoes/0028-paralisacao-retomada.md) aguardam confirmação; a mais sensível é P8 (a retomada também fica bloqueada quando a projeção passa da vigência).
- Ampliação da vigência depende do aditivo (issue 40), que ainda não existe; não há contorno.
- Medição, faturamento e pagamento não existem; "mantém saldos" vale porque nenhum ato da paralisação grava valores, sem teste de saldo próprio.
- A segregação de quem autoriza (P4) é conferida pelo banco e pela aplicação e coberta por testes de recusa, mas não tem prova de regra desligada nesta rodada: os testes não têm pessoa com Formalizar contrato que também seja gestora, então desligar só a segregação não muda o resultado deles.
- O segundo fator é conferido pela aplicação; o banco confere vínculo, alçada e segregação.
- Paralisação de item isolado e de vários grupos na mesma ordem não existe.
- PostgreSQL local 16.15; a integração contínua usa 17.7 e não foi executada nesta máquina.
- Revisão independente fica para o revisor da etapa.
