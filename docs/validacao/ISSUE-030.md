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
| Parada 10/03 e retomada 13/03 apuram 3 dias; registro aprovado aplica 3 dias à execução uma vez e mantém a vigência | Passou. Domínio: 10/03 a 13/03 e 01/07 a 04/07 são 3 dias. Integração: paralisação de 3 dias, retomada, registro de ajuste aprovado por quem tem Aprovar alteração, aplicação recusada antes do cronograma compatível, duas aplicações simultâneas (uma aplica), repetição recusada com `contract_adjustment_applied`; prazo formal = término da ordem de início + 3 e vigência igual à original | `pause::tests::criterion_dates_count_three_days`; `pause_resume_and_adjustment_count_once_and_keep_the_validity`; prova C2 da correção (a P2 provava só o código da mensagem, ver Regras desligadas); datas literais em `pause_literal_dates_and_new_pause_on_the_resume_day` |
| Intervalo sobreposto na mesma frente é recusado com indicação do conflito | Passou. Duas ordens sobrepostas simultâneas: uma entra; a outra recebe `contract_pause_overlap`, `contract_pause_open` ou `version_conflict` e só uma linha existe. Sobreposição com ordem em preparação e entre grupo e contrato inteiro recusada com número, frente e datas da outra, na aplicação e no banco | os dois testes de integração; prova P1 |
| Paralisação parcial não prorroga todo o contrato sem instrumento próprio | Passou. A parcial não muda a situação do contrato; só a frente acumula dias; depois da aplicação, o prazo formal do contrato inteiro continua o término da ordem de início e o do grupo vai ao fim da vigência | `pause_front_validity_company_swap_and_database_guards` |
| Contrato parado mantém saldos, documentos e atos administrativos; novas execuções não são autorizadas; ocorrência irregular registrada sem liberar cobrança | Passou na extensão desta etapa. Diário recusa o serviço parado ao gravar, anexar foto, enviar e confirmar (aplicação e banco) e não o oferece no dia; dia anterior ao início segue livre; ocorrência registrada; o banco recusa ocorrência com `billing_released = true`. Lista de atos abaixo | testes de integração; prova P4 |
| Projeção além da vigência bloqueia consolidação e retomada com esse prazo; requer aditivo (issue 40), sem contorno | Passou só para a frente da própria paralisação; a revisão 030 (B1) mostrou que o ajuste do contrato inteiro podia levar o prazo de um grupo além da vigência, conforme a ordem dos atos. Corrigido na 0058 (seção da correção). Frente com projeção além da vigência mostra a contenção; retomada de 3 dias recusada com `contract_pause_beyond_validity` e pelo banco; retomada de 2 dias aceita; ajuste termina no fim da vigência. A mensagem diz que ampliar a vigência depende de aditivo que ainda não existe e não oferece outra saída | `pause_front_validity_company_swap_and_database_guards`; `pause_functions_are_not_public_and_tables_keep_their_records`; prova P3 |

Experiência: a linha do tempo de cada frente separa dias de paralisação, prazo formal, dias ainda não consolidados, paralisação em aberto com a contagem provisória e o que falta para retomar (ordem, documento, quem prepara e quem autoriza), projeção e vigência "sem alteração pela paralisação" ([captura](issue-030/local/capturas/contracts-paralisacao-ajuste-1280.png)).

## Atos durante a paralisação

Bloqueados no escopo parado (contrato inteiro ou grupo, no intervalo `[início, retomada)`):

| Ato | Aplicação | Banco |
|---|---|---|
| Gravar folha do diário com serviço da frente parada no dia | `field_diary_service_paused` | `guard_field_diary_content` |
| Anexar foto ligada a serviço da frente parada | `field_diary_service_paused` | `guard_field_diary_content` (fotos) |
| Enviar para conferência e confirmar revisão com esse serviço (também rascunho gravado antes da autorização) | `field_diary_service_paused` | `guard_field_diary_pause`. Até a 0057 a confirmação ao mesmo tempo que a autorização da paralisação podia passar (revisão 030, I2); desde a 0058 as duas são serializadas pela trava do contrato |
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
| Autorização indevida | gestor e pessoa sem Formalizar: `contract_pause_denied`; sem Aprovar alteração: `contract_adjustment_denied`. Esses testes recusam pela falta do vínculo, não pela segregação (revisão 030, I5); a segregação passou a ter teste próprio e prova na correção |
| Instrução direta pelo papel de execução | inclusão por quem não é gestor, antes do início da execução, com o instrumento do contrato, sobreposta, autoautorização, retomada além da vigência, ocorrência com cobrança liberada e exclusão: todas recusadas pelo banco |
| Funções e tabelas | funções internas fora do PUBLIC e do papel de execução; RLS forçada nas cinco tabelas; sem DELETE e TRUNCATE; colunas gravadas pelo banco sem UPDATE |
| HTTP | os cinco comandos novos sem CSRF, com contrato inexistente e com campo desconhecido são recusados (`crates/api/tests/auth/contracts.rs`) |
| Navegador | recusa sem foto com o texto mantido; leitor sem formulários |

## Regras desligadas

Registro completo em [regras-desligadas.log](issue-030/local/regras-desligadas.log). Cada prova desliga juntas todas as camadas da regra, roda o teste da aplicação contra banco descartável, restaura por cópia e confere o SHA-256.

| Prova | Regra e camadas desligadas | Resultado |
|---|---|---|
| P1 | Sobreposição na mesma frente: conflito na aplicação, consulta de sobreposição no gatilho e índice único de frente aberta | Falhou na asserção: as duas preparações simultâneas foram aceitas (2 em vez de 1) |
| P2 | Aplicação única do registro de ajuste: estado na aplicação, condição da atualização na persistência e estado no gatilho | Falhou na asserção: a terceira aplicação recebeu outro código (`contract_adjustment_changed`); a soma dupla continua impedida pela conferência do término anterior, regra distinta que não foi desligada. **Esta prova mostra só o código da mensagem, não que o teste detecta a aplicação dupla** (revisão 030, I4); refeita como C2 na correção, com as duas defesas desligadas e a contagem de aplicações na auditoria |
| P3 | Projeção além da vigência: quatro pontos da aplicação, dois gatilhos de retomada, gatilho do ajuste e as duas restrições das tabelas | Falhou na asserção: a retomada de 3 dias foi aceita |
| P4 | Execução no escopo parado: lista do dia e conferência dos atos na aplicação e os dois gatilhos do diário | Falhou na asserção: o serviço parado voltou a aparecer na folha do dia |

Duas rodadas anteriores foram descartadas e estão descritas no registro: na primeira, a cópia de segurança do roteiro usava só o nome do arquivo e os dois `contract_pauses.rs` colidiram (o arquivo da aplicação foi reconstruído; o SHA-256 de antes do acidente não ficou registrado no repositório, então a conferência com o original não é verificável; o arquivo do commit é o mesmo dos gates e das provas e a leitura da revisão 030 não achou incoerência); a segunda, com os mesmos resultados, foi anterior à mudança dos comandos em caixa. A segregação de quem autoriza não tem prova (ver Limites).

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
- A segregação de quem autoriza (P4) é conferida pelo banco e pela aplicação. Na entrega, os testes de recusa não a exercitavam (recusavam pela falta do vínculo) e não havia prova de regra desligada; a correção acrescentou o teste e a prova (C3).
- O segundo fator é conferido pela aplicação; o banco confere vínculo, alçada e segregação.
- Paralisação de item isolado e de vários grupos na mesma ordem não existe.
- PostgreSQL local 16.15; a integração contínua usa 17.7 e não foi executada nesta máquina.
- Revisão independente fica para o revisor da etapa.

## Correção das revisões 029-fix e 030

Objeto testado: ramo `claude/charming-curie-n1nhbt` a partir do commit `3daab56`, com as alterações desta correção; o commit da correção é o que contém esta seção. Revisões corrigidas: 029-fix (sobre a correção da issue 29, commit `82a1825`) e 030 (sobre a entrega da issue 30, commit `3daab56`). Migração nova `0058_pause_and_quality_review.sql`; as anteriores não foram alteradas. Evidências em [correcao](issue-030/local/correcao/). PostgreSQL local 16.15; a integração contínua (17.7) não foi executada nesta máquina.

### Achados da revisão 030

| Achado | Conferido no código | Correção | Teste | Prova |
|---|---|---|---|---|
| B1: ajuste do contrato inteiro levava o prazo de um grupo além da vigência, conforme a ordem dos atos | Sim: a retomada e o ajuste conferiam só a frente da própria paralisação, e o prazo formal do grupo soma os ajustes do contrato inteiro | Retomada (preparação e autorização) e registro de ajuste (preparação, aprovação e aplicação) conferem o maior término entre as frentes alcançadas: o contrato inteiro alcança o contrato inteiro e cada grupo do cronograma aprovado vigente ou com paralisação. Na aplicação (`Pauses::reach`) e no banco (`contract_front_reach` nos gatilhos da retomada e do ajuste); a recusa nomeia o grupo. Política `C360-PARALISACAO-2` ([cálculos 9.3](../regras/calculos.md)) | Ordem "grupo primeiro": `pause_front_validity_company_swap_and_database_guards` (grupo ajustado até o fim da vigência; retomar o contrato inteiro com 1 dia é recusado na aplicação e por instrução direta, com "do grupo"). Ordem "contrato inteiro primeiro": `pause_reach_whole_first_segregation_and_used_adjustment` (o grupo herda o dia aplicado ao contrato inteiro; 2 dias no grupo recusados, 1 dia aceito) | C1 |
| I1: a frente "Contrato inteiro" mostrava a paralisação de um grupo | Sim (`reaches`/`covers` servem ao conflito, não ao alcance) | `Interval::affects` no domínio, usado na linha do tempo | Durante e depois da paralisação do grupo, a frente do contrato inteiro fica "Em execução", sem contenção, sem paralisação em aberto e com 0 dias retomados | Coberta pelo teste (exibição) |
| I2: corrida entre confirmar o diário e autorizar a paralisação | Sim | `guard_field_diary_pause` trava em modo compartilhado, em ordem de id, os contratos dos serviços da revisão antes de conferir a paralisação; a autorização já trava o contrato para atualização. A recusa própria do banco no envio e na confirmação do diário chega com o motivo | `pause_execution_check_database_reason_and_diary_race`: confirmação e autorização ao mesmo tempo (`tokio::join!`), exatamente uma vence e a outra é recusada com o motivo | Sem prova determinística (ver Limites) |
| I3 e M5: contrato sem saída com P8; "Para retomar" oferecido; emissão retroativa sem limite | Sim | Com a projeção além da vigência, a linha "Para retomar" dá lugar à contenção, que diz que a saída depende de aditivo ainda não registrado por esta versão e que virá em etapa posterior (issue 40). Emissão da paralisação não antecede o início da execução; emissão da retomada fica entre o início da paralisação e hoje (aplicação, domínio e banco). P7 e P8 seguem pendentes na [decisão 0028](../decisoes/0028-paralisacao-retomada.md), com o motivo de não exigir emissão depois da autorização | `pause_front_validity_company_swap_and_database_guards` (sem "Para retomar", texto sem siglas internas); `pause_reach_whole_first_segregation_and_used_adjustment` (as duas datas recusadas na aplicação e no banco) | C6, C7 |
| I4: a P2 não provava a aplicação única | Sim: a P2 falhou pelo código, com a soma dupla ainda impedida pelo término anterior | O teste confere a contagem de aplicações na auditoria antes do código da recusa | `pause_resume_and_adjustment_count_once_and_keep_the_validity` | C2: estado e término anterior na aplicação, condição da persistência e as duas defesas do gatilho desligados juntos; a contagem chegou a 2 |
| I5: a segregação não tinha teste efetivo | Sim | Sem mudança de regra | `pause_reach_whole_first_segregation_and_used_adjustment`: quem gere e formaliza, quem já geriu (Gerir contrato revogado), o gestor que delegou e a pessoa que recebeu Formalizar contrato dele recebem `contract_pause_conflict`; quem já geriu também não autoriza a retomada; o banco recusa por instrução direta com o vínculo vigente da pessoa delegada e da que já geriu | C3: conferência prévia, impedidos da aplicação e decisor do banco desligados juntos |
| I6: recusa do banco genérica e sem saída | Sim | A recusa própria do banco (`contract_refuse`, agora com dica fixa) chega à mensagem com o motivo. A aplicação lê o último serviço executado em diário confirmado de cada frente e o confere na preparação (com a data e o início possível) e nas pendências da autorização (o botão fica desabilitado com o motivo) | `pause_execution_check_database_reason_and_diary_race`: preparação recusada com a data e a saída; folha confirmada depois da preparação vira pendência e recusa da autorização com a data; o banco recusa com a mesma data; responsável sem vínculo recusado | C4 |
| M1: cronograma do grupo e descarte do aprovado | Em parte. O cronograma não guarda término por grupo (justificado em P10). O descarte do aprovado depois da reprogramação **não era possível**: a restrição dos campos de aprovação da 0057 impedia todo descarte do aprovado, ao contrário de P14, e a ficha oferecia o descarte com recusa genérica (mostrado pela rodada descartada de C5) | A 0058 troca a restrição: o aprovado ainda não usado é descartado com motivo; o que sustentou reprogramação aprovada com o seu novo término não é descartado (aplicação e banco), e a saída é aplicá-lo | `pause_reach_whole_first_segregation_and_used_adjustment` (recusa com `contract_adjustment_used`, também por instrução direta); `pause_literal_dates_and_new_pause_on_the_resume_day` (descarte do aprovado não usado) | C5 |
| M2: preparação sem o responsável na auditoria | Sim | Campo `responsavel_paralisacao` (e-mail; mascarado no histórico para quem não lê pessoas) | `pause_reach_whole_first_segregation_and_used_adjustment` | Não se aplica |
| M3: texto do percentual | Sim | [Cálculos 9.3](../regras/calculos.md): 42,50 vira `42.5` | Domínio já testado | Não se aplica |
| M4: datas literais e adjacência sem integração | Sim | Sem mudança de regra | `pause_literal_dates_and_new_pause_on_the_resume_day`: execução iniciada em 02/03/2026, paralisação em 10/03/2026, retomada em 13/03/2026, 3 dias gravados; nova paralisação no dia da retomada no grupo e no contrato inteiro; diário de 13/03/2026 enviado antes da autorização e recusado na confirmação depois dela | Não se aplica |
| M6: correção de NC durante a paralisação | Sim | Justificado em P12: registra o que foi feito e a evidência, não autoriza nem mede serviço; a execução da correção na frente parada continua bloqueada no diário | Não se aplica | Não se aplica |
| M7: SHA-256 da reconstrução, pendência de aplicar e uma foto por ato | Sim | Texto da reconstrução corrigido acima (não verificável); a aprovação do registro de ajuste cria pendência de aplicar para a gestão ativa, encerrada na aplicação ou no descarte; o limite de uma foto por ato na tela ficou registrado na 0028 | `pause_reach_whole_first_segregation_and_used_adjustment` e `pause_literal_dates_and_new_pause_on_the_resume_day` (pendência aberta e encerrada) | Não se aplica |

### Achados da revisão 029-fix

| Achado | Conferido no código | Correção | Teste | Prova |
|---|---|---|---|---|
| I-1: cópias de advertência disputavam a fila com os códigos de acesso | Sim | Códigos de acesso saem antes (`ORDER BY` pelo tipo); cópia liberada com até 5 tentativas (restrição `mail_outbox_copy_attempts` no banco) e 24 horas; depois, descartada sem conteúdo, e a ficha diz que o e-mail não pôde ser enviado e que o aviso está na caixa | `quality_old_revision_is_not_delivered_and_mail_follows_the_notice_once`: código pedido depois de 30 cópias liberadas sai primeiro; cópia com 5 tentativas e cópia liberada há 25 horas descartadas; o banco recusa a 6.ª tentativa | C8, C9 |
| I-2: a troca apagava o responsável anterior | Sim | `quality_nc_steps.previous_responsible` e `responsible`, gravados pelo gatilho (a abertura guarda o primeiro), com restrição para os passos novos; auditoria com o anterior e o novo; a ficha mostra "De ... para ..." com a regra de D22 | `quality_refusals_have_a_real_exit`: troca dupla; ficha de quem confere com as funções (sem identificador), da própria pessoa com o e-mail; passo e auditoria com os dois responsáveis | C10 |
| m-1: janela entre "superada" e o aviso | Sim | Conferência e aviso na mesma transação, com `quality_warning_delivery_locked` (trava compartilhada da advertência) | Os testes da fila (`quality_old_revision_is_not_delivered_and_mail_follows_the_notice_once` e `quality_queue_repetition_does_not_create_new_warning_and_failure_is_visible`) continuam passando, inclusive as duas entregas ao mesmo tempo (`tokio::join!`), que não garantem cair na janela | Sem prova determinística |
| m-2: descarte sem reserva e situação falsa | Sim | Descarte da cópia só depois de a falha ser gravada com a reserva vigente e só enquanto não liberada; situação própria para a cópia liberada e não enviada | `quality_old_revision_is_not_delivered_and_mail_follows_the_notice_once` (cópia da revisão superada como não enviada porque o aviso não foi entregue) | Não se aplica |
| m-3: R2 e R6 pararam em outra restrição | Sim | Instruções que nenhuma outra restrição barra; R2 e R6 refeitas | Os dois testes da issue 29 | C12, C13 |
| m-4: removedor por lista de exclusão | Sim | Lista de inclusão no JPEG e no PNG; enchimento e marcadores isolados pulados como no envio | `metadata_outside_the_allowlist_is_removed` com APP11/C2PA, comentário, APP2 que não é perfil de cor, enchimento, marcador isolado, `caBX` e bloco privado fictícios | C11 |
| m-5: mensagens sem saída real | Sim | Foto com outra leitura: enviar como novo documento na categoria Fotografia (nova versão é recusada como idêntica); imagem que não pode ser limpa: pedir a quem envia arquivos neste local o envio de novo em PNG ou JPEG comum | `field_diary_company_version_retries_and_concurrency`; `documents::unit::unclean_image_refusal_names_a_real_exit` | Não se aplica |
| m-6: D11 | Sim | D11 reescrita na [0027](../decisoes/0027-qualidade-advertencias.md) | Não se aplica | Não se aplica |
| m-7: codificação do resumo não registrada | Sim | `quality_warning_revisions.summary_ruleset`, gravada pelo banco na emissão e permanente; as emitidas antes da 0056 ficaram com `C360-QUALIDADE-1`; a ficha mostra a codificação ao lado do resumo | `quality_old_revision_is_not_delivered_and_mail_follows_the_notice_once` | Não se aplica |

Correções no lugar: os trechos falsos de [ISSUE-029](ISSUE-029.md) (D17 sem a janela, R2 e R6, saída da foto, e-mail do critério 3) e desta validação (P2, segregação, reconstrução, critério 5, corrida do diário) foram corrigidos onde estavam, com referência a esta seção.

### Regras desligadas

Registro em [regras-desligadas.log](issue-030/local/correcao/regras-desligadas.log): SHA-256 dos testes no início da rodada; para cada prova, os trechos, o SHA-256 de cada arquivo antes, desligado e restaurado por cópia (caminho completo), o comando e a falha. Todas as camadas da mesma regra desligadas juntas. A primeira rodada foi descartada (explicação no registro); a vigente é a segunda, com o código final.

| ID | Regra (camadas desligadas) | Falha na asserção própria |
|---|---|---|
| C1 | Maior término entre as frentes, ordem "grupo primeiro" (aplicação e banco) | a retomada do contrato inteiro foi aceita |
| C2 | Aplicação única do ajuste (estado e término anterior na aplicação, persistência, as duas defesas do gatilho) | duas aplicações na auditoria |
| C3 | Segregação (conferência prévia, impedidos e decisor do banco) | quem gere e formaliza autorizou |
| C4 | Serviço executado no intervalo (aplicação e os dois pontos do gatilho) | a preparação foi aceita |
| C5 | Aprovado usado na reprogramação não é descartado (aplicação e banco) | o descarte foi aceito |
| C6 | Emissão da retomada a partir do início da paralisação (domínio e banco) | a retomada foi aceita |
| C7 | Emissão da paralisação a partir do início da execução (aplicação e banco) | a preparação foi aceita |
| C8 | Códigos de acesso antes das cópias (fila de e-mail, camada única) | saiu uma cópia antes do código |
| C9 | 5 tentativas por cópia (fila e restrição do banco) | a cópia com 5 tentativas foi pega de novo |
| C10 | Responsável anterior e novo no passo (gatilho e restrição) | a ficha não mostrou "De ... para ..." |
| C11 | Lista de inclusão na imagem servida (domínio, camada única) | APP11 e comentário ficaram |
| C12 | Refaz R2: resultado só de inclusão (gatilhos e privilégio) | a alteração do resultado passou |
| C13 | Refaz R6: envio registrado não muda (gatilho e privilégio) | a reescrita do destinatário passou |

### Gates

Rodada única depois da última alteração de código, em [gates](issue-030/local/correcao/gates/) (horários em `horarios.txt`; SHA-256 do código no início e no fim, iguais):

| Etapa | Resultado |
|---|---|
| `cargo fmt --all -- --check`, `cargo xtask check` | aprovados (72 issues, 192 regras; política sem lógica JS/TS própria nem credenciais) |
| `clippy` servidor e WebAssembly com `-D warnings` | aprovados |
| `cargo test --locked --workspace` | 490 aprovados, 0 falhas (os de banco ficam para as etapas abaixo) |
| Persistência com banco (`--ignored`) | 111 aprovados, 0 falhas |
| Aplicação com banco (`--ignored --test-threads=1`) | 177 aprovados, 0 falhas |
| HTTP (`canteiro-api --test auth`) | 25 aprovados, 0 falhas; antes, limpeza dos limites de tentativa do banco de desenvolvimento (`DELETE 965`, registrada) |
| `cargo xtask build`; verificador removido; `cargo xtask budget`; verificador gerado de novo em `target/site` | WASM 1.035.438 de 1.048.576 bytes, JS 9.295 de 81.920, CSS 18.027 de 61.440; limite não alterado |
| Navegador (`canteiro-e2e`, todos os arquivos, sem filtro) | 32 aprovados em 20 arquivos, 0 falhas |
| Migração de desenvolvimento | 0058 aplicada pelo papel de migração; SHA-384 `e092b52bd3dbb287961c193146c49c2a61c0f9e6b81f93d0cd5010f758a5860244ab380deb36c05aef33d7a1147fa2bf`, igual ao registrado no banco ([registro](issue-030/local/correcao/dev-migrate.log)) |

Capturas de tela da rodada do navegador, em 360 e 1280 px, em [capturas](issue-030/local/correcao/capturas/): paralisação (texto da contenção sem "Para retomar") e qualidade (advertência, NC, fornecedor e versão antiga). O texto novo da troca de responsável e da codificação do resumo é conferido pelos testes da aplicação citados acima, não pelas capturas.

### Limites desta correção

- Decisões P1 a P17 da 0028 (com P7 e P8 destacadas) e D15 a D24 da 0027 seguem pendentes de confirmação do responsável pelo produto.
- Com P8, o contrato com projeção além da vigência continua sem saída no sistema até existir o aditivo (issue 40); a tela diz isso.
- As travas de concorrência (030 I2 e 029-fix m-1) não têm prova determinística de regra desligada: sem elas a corrida pode ou não acontecer numa rodada. O teste de corrida fica como verificação positiva.
- O cronograma não guarda término por grupo; no ajuste de um grupo, a reprogramação termina no novo término do grupo (P10).
- Passos de NC anteriores à 0058 ficam sem responsável anterior e novo; não há como reconstruí-los.
- A tela anexa uma foto por ato; o limite de 10 vale no comando e no banco.
- O envio de e-mail pelo provedor externo não foi exercitado; a integração contínua (PostgreSQL 17.7) não foi executada nesta máquina.
- Não há aprovação comercial nem aceite do responsável pelo produto.
