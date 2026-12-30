# Validação da issue #27

## Objeto

Autorização de início e ordem de serviço: ordem de início numerada por contrato formalizado, A iniciar e com cronograma aprovado, com emissão, início, prazo pactuado, término, escopo (ficha e cronograma, com versões), partes, valor, vigência e documento formal assinado próprio; validação de contrato, cronograma, gestor ativo e exigências técnicas do início da execução (ART, RRT, licença ou atuação) no início e hoje; término pela política `C360-ORDEM-INICIO-1` (dias corridos D+n ou mês civil, nunca 30 dias por mês), contido na vigência sem alterá-la; autorização por quem tem Formalizar contrato, segregada de quem preparou e de quem gere o contrato; transição para Em andamento uma única vez, com evento de situação, notificações e histórico. Escolhas do produto na decisão [0025](../decisoes/0025-ordem-de-inicio.md), pendentes de confirmação, com a opção mais restritiva; cálculo em [cálculos 9.2](../regras/calculos.md); origem em CT-05 (Adaptada, [regras de contrato](../regras/contratos.md)).

Testado: ramo `claude/charming-curie-n1nhbt` a partir do commit base `f610a5b` ([gates/base-commit.txt](issue-027/local/gates/base-commit.txt)), com as alterações desta issue ainda não integradas; o commit da entrega é o que contém este arquivo. PostgreSQL local 16.15 (a integração contínua usa 17.7 e não foi executada nesta máquina). Bancos de teste descartáveis por teste e o banco de desenvolvimento local. Dados fictícios em todos os testes.

Entregas:

- Migração `0051_contract_start_orders.sql`: função pura `contract_term_end`; tabela `contract_start_orders` com restrições de término, dias, datas, vigência e autoria, uma ordem viva por contrato e um documento por ordem viva; guarda da ordem (`guard_contract_start_order`), transição para Em andamento (`contract_start_transition`), exigências técnicas (`contract_start_technical_ok`, interna), conferência para quem tem vínculo (`contract_start_checks`); `guard_contract` e `guard_contract_status_event` substituídas só para aceitar a passagem pela ordem autorizada e recusar a correção do evento de início; isolamento por empresa, leitura com Consultar no contrato e bloqueio de esvaziamento. Permissões do papel de execução em `crates/persistence/src/migration.rs`.
- Domínio `crates/domain/src/start_order.rs` (término, contenção na ordem de mensagem, autorização só a partir do início, motivo do descarte, rótulos).
- Persistência `crates/persistence/src/contract_start_orders.rs`; serviço `crates/application/src/auth/organizations/contract_start_orders.rs` (submódulo de `contracts.rs`: resumo, pendências, comandos preparar, autorizar e descartar); caixa de pendências e avisos em `inbox.rs`; três ações novas no histórico com rótulo, campos, papel de revisão e máscara do texto livre; comandos e visões em `crates/contracts/src/contracts.rs`.
- Tela: seção "Ordem de início" na ficha de `/contratos` (`crates/web/src/contracts/start_order.rs`), atalho no topo da ficha e estilos em `style/technical.css`.
- Documentação: [contratos](../contratos.md), decisão 0025, cálculos 9.2, [alçadas](../permissoes-alcadas.md), modelo de dados, persistência e desenvolvimento.

## Critérios de aceite

| Critério | Verificação |
|---|---|
| Contrato sem documento exigido ou responsável válido não inicia | Aplicação `start_order_prepares_authorizes_once_and_keeps_the_validity`: sem documento assinado próprio, a ficha bloqueia a preparação com o caminho real; o instrumento do contrato, documento não assinado ou inexistente recebem `contract_start_document`. Exigência de ART do início da execução sem registro: a ficha lista a pendência e a autorização recebe `contract_start_technical`; sem gestor ativo, `contract_start_manager`. Banco: a mesma autorização por instrução direta é recusada com "exigência técnica" e "gestor ativo"; inserção com o instrumento do contrato, "documento próprio". Provas R1, R2, R7. |
| InícioD com prazo 10 gera términoD+10 | Aplicação `start_order_days_validity_discard_company_and_concurrency`: contrato de 10 dias, ordem com início D termina em D+10 e mostra "10 dias". Domínio: 01/03/2026 + 10 dias = 11/03/2026. Banco: `contract_term_end` confere com o domínio em todos os casos e a restrição da tabela repete o cálculo. Prova R5. |
| Mesmo comando/OS reenviado não inicia duas vezes nem duplica prazo | Aplicação: autorizada uma vez; o reenvio com a mesma chave devolve o resultado gravado (`replayed`); a mesma chave com outro conteúdo, `operation_key_reused`; chave nova com a versão antiga, `version_conflict`; outra autorização, `contract_start_missing`; preparar outra, `contract_start_once` ("única vez"). Há um único evento para Em andamento e uma única ordem autorizada com o mesmo término. Banco: ordem autorizada é definitiva ("definitiva") e não é apagada nem pelo dono. Duas autorizações simultâneas: uma passa, a situação muda uma vez. |
| Aprovação do orçamento sozinha não é ordem de início | Aplicação: com orçamento aprovado e contrato formalizado, a situação continua A iniciar e não há evento; a passagem manual para Em andamento é recusada com a mensagem que aponta a ordem de início, antes e depois da autorização. Navegador: "Situação: A iniciar" até a autorização. |
| OS fora da vigência bloqueada; mês civil não vira 30 dias | Aplicação: execução que passaria do fim da vigência recebe `contract_start_validity` ("não altera a vigência"); o banco recusa a inserção direta ("inteira na vigência"); fora do cronograma aprovado, `contract_start_schedule_range` e, no banco, "dentro do cronograma aprovado". Contrato de 12 meses civis: término no mesmo dia do mês da âncora, não 360 dias. Domínio e banco: 31/01/2027 + 1 mês = 28/02/2027 (não 02/03). Provas R5, R6. |

Experiência exigida: o resumo final mostra escopo, partes, emissão, início, término previsto, prazo pactuado com dias corridos, valor, vigência "sem alteração pela ordem", documento e preparação, e a lista de pendências corrigíveis com a saída de cada uma (navegador e aplicação).

## Testes negativos exigidos

| Cenário | Onde |
|---|---|
| Empresa errada e pessoa sem vínculo | Aplicação: quem gere outro contrato não alcança este (`contract_unavailable`); contexto de outra empresa com o id do contrato, `context_changed`. HTTP: os três comandos novos sem CSRF, 403; fora do acesso, a mesma resposta de contrato inexistente; campo desconhecido, 400. A conferência `contract_start_checks` usa a mesma verificação de vínculo das demais funções do contrato (`contract_caller`); o teste de banco confere que ela e as funções internas não estão liberadas ao PUBLIC e que as internas não estão liberadas ao papel de execução. |
| Sem permissão e segregação | Aplicação: gestor sem Formalizar contrato e quem só consulta recebem `contract_start_denied`; gestor com Formalizar contrato e alçada, `contract_start_conflict`; sem segundo fator, `mfa_required`; alçada menor que o valor, `contract_limit`. Banco: quem preparou ou gere não autoriza com o vínculo de outra pessoa nem com o próprio ("não autorizam o início"); quem não é gestor não prepara ("Só gestor ativo"). Prova R3. |
| Versão antiga | Aplicação: versão antiga da ordem, `version_conflict`. Contrato ou cronograma mudados depois da preparação são recusados na aplicação (`contract_start_changed`) e no banco, sem teste automatizado próprio nesta etapa (ver limites). |
| Mesma chave e duplicidade | Ver critério 3; uma ordem viva por contrato (índice único e `contract_start_open`); um documento por ordem viva; número nunca reutilizado (depois do descarte, a nova ordem é a nº 2). |
| Concorrência | Duas autorizações simultâneas por pessoas diferentes com Formalizar contrato: uma passa, a outra é recusada, um evento de situação. A aplicação trava o contrato e depois a ordem; o banco trava o contrato antes de ler a situação. |
| Datas | Emissão futura, início antes da emissão, fora da vigência e fora do cronograma recusados nessa ordem, com a explicação; início futuro: no domínio a preparação passa e a autorização é recusada (`StartInFuture`, mapeado para `contract_start_not_yet`); sem teste de integração próprio, porque o relógio do banco não é simulado (ver limites). |
| Correção do início | O evento de início não aparece entre os corrigíveis; a correção é recusada na aplicação (`contract_start_event`) e no banco ("não se corrige por evento"). Provas R4, R8. |
| Dados pessoais | O motivo do descarte é texto livre: quem só consulta não lê o texto na ficha nem no histórico. O histórico mostra a função de quem autorizou a quem não vê pessoas. |
| Comunicação de erro | Mensagens com o motivo e a saída real, terminando em "Nada foi gravado"; nenhum caminho oferecido que o sistema recuse. Navegador: preparar e autorizar só pelo teclado. |
| Contratos privados | Nenhuma obrigação de contratação pública; a ordem não prorroga nem altera a vigência. |

## Regras desligadas

Cada regra foi desligada sozinha, na migração (aplicada ao banco de teste descartável), no domínio ou no serviço; o teste rodou, falhou na asserção da própria regra e o arquivo foi restaurado por cópia. Registro com o trecho, o SHA-256 do arquivo original, desligado e restaurado, a linha da falha e o SHA-256 dos testes finais em [regras-desligadas.log](issue-027/local/regras-desligadas.log). Todas rodaram com o código e os testes finais (depois do `cargo fmt`). Uma rodada anterior foi descartada e está explicada no registro: a primeira versão de R1 desligava só a conferência no início, e a conferência de hoje continuou recusando.

| ID | Regra desligada | Falha |
|---|---|---|
| R1 | Banco: exigências técnicas do início da execução no início e hoje | autorização direta aceita ("o banco devia recusar") |
| R2 | Banco: gestor ativo com Gerir contrato vigente | autorização direta sem gestor aceita |
| R3 | Banco: segregação de quem preparou, gere ou geriu e delegação | autorização direta por gestor com vínculo próprio aceita |
| R4 | Banco: o evento de início não se corrige por evento | correção direta aceita |
| R5 | Banco: término em meses pelo mês civil | 31/01/2027 + 1 mês deu 02/03/2027 no lugar de 28/02/2027 |
| R6 | Domínio: execução que passa do fim da vigência | `AfterSchedule` no lugar de `AfterValidity` |
| R7 | Servidor: exigência técnica pendente recusada antes do banco | `contract_start_refused` no lugar de `contract_start_technical` |
| R8 | Servidor: o evento de início não se corrige | `contract_refused` no lugar de `contract_start_event` |

## Gates

Registros em [gates](issue-027/local/gates/), todos depois da última mudança de código (horários em [horarios.txt](issue-027/local/gates/horarios.txt); comandos no início de cada registro; chaves lidas de arquivo fora do repositório e não registradas). As provas de regra desligada rodaram antes, de 23:27 a 23:30 UTC, e restauraram os arquivos por cópia (conteúdo conferido pelo SHA-256); a rodada de gates começou às 23:37 UTC.

| Gate | Resultado |
|---|---|
| `cargo fmt --all --check` | rc=0 |
| `cargo xtask check` | rc=0 (72 issues, 192 regras; política sem lógica JS/TS própria nem credenciais); repetido depois da última mudança da documentação |
| Clippy SSR (`--workspace --all-targets -D warnings`) | rc=0 |
| Clippy WASM (`hydrate`, `wasm32-unknown-unknown`) | rc=0 |
| Testes nativos `cargo test --locked --workspace` (23:38 a 23:42 UTC) | 464 passaram, 0 falharam, 312 ignorados (dependem de banco ou navegador); 6 do domínio desta issue (`start_order`) |
| Persistência com PostgreSQL (`--ignored`) | 107 passaram, 0 falharam (1 desta issue, mais a lista de versões até a 51) |
| Aplicação com PostgreSQL (`--ignored --test-threads=1`, 23:43 a 00:04 UTC) | 152 passaram, 0 falharam (2 desta issue) |
| HTTP (`canteiro-api --test auth`, banco de desenvolvimento) | 23 passaram, 0 falharam (os três comandos novos no teste de CSRF, acesso e campo desconhecido) |
| `cargo xtask build` e `cargo xtask budget` | rc=0; WASM 1.024.264 de 1.048.576 B (Brotli), JS 9.275 B, CSS 16.978 B. O limite não foi alterado (antes desta issue, 1.017.539 B; acréscimo de 6.725 B) |
| Verificador de cálculo retirado de `target/site` antes do orçamento e regenerado depois | rc=0 |
| Navegador, todos os 18 arquivos numa rodada, sem filtro (`--no-fail-fast -- --ignored --nocapture`, 00:18 a 00:35 UTC) | 29 passaram, 0 falharam (1 desta issue). Limites de tentativa do banco de desenvolvimento limpos antes do HTTP e do navegador ([rate-limits-http.log](issue-027/local/gates/rate-limits-http.log), [rate-limits-e2e.log](issue-027/local/gates/rate-limits-e2e.log)) |
| Banco de desenvolvimento | Migrado pelo papel de migração até a 0051, sem superusuário, SHA-384 registrado e igual ao do arquivo ([dev-migrate.log](issue-027/local/dev-migrate.log)) |

SHA-256 dos registros, das capturas e do registro das provas em [SHA256SUMS](issue-027/local/SHA256SUMS), gerado depois do último registro; manifesto em [manifest.txt](issue-027/local/manifest.txt).

Capturas a 360 e 1280 px, abertas e conferidas: [ordem preparada pelo gestor](issue-027/local/capturas/contracts-ordem-inicio-preparada-1280.png) ([360](issue-027/local/capturas/contracts-ordem-inicio-preparada-360.png)), [resumo para quem autoriza](issue-027/local/capturas/contracts-ordem-inicio-autorizar-1280.png) ([360](issue-027/local/capturas/contracts-ordem-inicio-autorizar-360.png)) e [execução iniciada](issue-027/local/capturas/contracts-ordem-inicio-autorizada-1280.png) ([360](issue-027/local/capturas/contracts-ordem-inicio-autorizada-360.png)). A página não rola na horizontal, todo campo tem rótulo e não há ids repetidos (asserções do ensaio). Preparar e autorizar só pelo teclado; quem só consulta vê a ordem autorizada sem formulários. O ensaio formaliza o contrato e aprova o cronograma zero de verdade, com documentos fictícios enviados pela API de documentos.

## Revisão adversarial

Achados durante a implementação e na revisão do diff, corrigidos antes do commit:

- O evento de início podia ser corrigido por evento de correção, mudando a data eficaz da execução depois da ordem definitiva. Passou a ser recusado na aplicação e no banco e saiu da lista de eventos corrigíveis (provas R4 e R8).
- O autor do evento de início aparecia como "Gestor do contrato", embora seja quem formaliza; passou a mostrar a função correta.
- O texto da seção de situação dizia que o início seria registro de etapa posterior; passou a apontar a ordem de início.
- A alçada do vínculo delegado não considerava a da origem; o banco passou a usar a menor das duas.
- A atuação técnica era procurada em qualquer referência; passou a exigir a mesma referência da exigência.
- A primeira prova de R1 não isolava a regra (precedência do OR); refeita com as duas conferências desligadas.
- Concorrência, empresa errada, versão antiga, duplicidade, saldo de prazo (uma ordem autorizada, um término) e comunicação de erro: ver as tabelas acima.

## Limites que ficam

- Mudança do início depois da autorização, paralisação e retomada por ordem e aditivo de vigência ficam para as etapas próprias (issues 40 e seguintes); a ordem autorizada é definitiva.
- Com o cronograma zero, cujas datas vêm do contrato, o início da ordem é o início da execução da ficha; outro início exige reprogramação aprovada (decisão 0025, O5, pendente).
- O segundo fator da autorização é conferido na aplicação; o banco confere vínculo, alçada, segregação e delegação.
- O banco repete o núcleo da avaliação técnica (registro aceito, período, atividade, documento, profissional ativo com atuação aberta, exceção aprovada); regras finas da avaliação completa ficam só na aplicação.
- A instrução direta pelo papel de execução trava a ordem antes do contrato, enquanto a aplicação trava o contrato antes da ordem; uma corrida entre os dois caminhos pode terminar com o PostgreSQL abortando uma das transações por impasse, sem gravar nada inconsistente. Não testado.
- Sem teste de integração próprio: autorização com contrato ou cronograma mudados depois da preparação (`contract_start_changed`), autorização antes do dia de início (`contract_start_not_yet`, coberto no domínio) e leitura de `contract_start_checks` por pessoa sem vínculo. As regras existem na aplicação e no banco; os testes ficam como pendência de reforço.
- PostgreSQL local 16.15; a integração contínua usa 17.7 e não foi executada nesta máquina.
- Nada disso afirma aprovação comercial; a aceitação é do responsável pelo produto.
