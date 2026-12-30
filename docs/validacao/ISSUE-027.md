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
| Comunicação de erro | Mensagens com o motivo e a saída real, terminando em "Nada foi gravado". Nota da revisão 027, I1: a afirmação "nenhum caminho oferecido que o sistema recuse" não valia com pendência administrativa aberta a partir de A iniciar (as mensagens diziam que a execução tinha começado); corrigido na seção da correção abaixo. Navegador: preparar e autorizar só pelo teclado. |
| Contratos privados | Nenhuma obrigação de contratação pública; a ordem não prorroga nem altera a vigência. |

## Regras desligadas

Cada regra foi desligada sozinha, na migração (aplicada ao banco de teste descartável), no domínio ou no serviço; o teste rodou, falhou na asserção da própria regra e o arquivo foi restaurado por cópia. Registro com o trecho, o SHA-256 do arquivo original, desligado e restaurado, a linha da falha e o SHA-256 dos testes finais em [regras-desligadas.log](issue-027/local/regras-desligadas.log). Todas rodaram com o código e os testes finais (depois do `cargo fmt`). Uma rodada anterior foi descartada e está explicada no registro: a primeira versão de R1 desligava só a conferência no início, e a conferência de hoje continuou recusando. Nota da revisão 027, I2 (30/12/2026): R3 desligou só a primeira linha da condição de segregação; a linha da delegação (`delegation_peers`) continuou ativa e não havia teste de delegação. A frase anterior "R3 ... e delegação" não se sustentava; a delegação foi testada e desligada na correção (R3b, abaixo).

| ID | Regra desligada | Falha |
|---|---|---|
| R1 | Banco: exigências técnicas do início da execução no início e hoje | autorização direta aceita ("o banco devia recusar") |
| R2 | Banco: gestor ativo com Gerir contrato vigente | autorização direta sem gestor aceita |
| R3 | Banco: segregação de quem preparou, gere ou geriu (só a primeira linha da condição; a linha da delegação continuou ativa, ver nota) | autorização direta por gestor com vínculo próprio aceita |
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
- O segundo fator da autorização é conferido na aplicação; o banco confere vínculo, alçada, segregação e delegação (a delegação só passou a ter teste e prova na correção, abaixo).
- O banco repete o núcleo da avaliação técnica (registro aceito, período, atividade, documento, profissional ativo com atuação aberta, exceção aprovada); regras finas da avaliação completa ficam só na aplicação.
- A instrução direta pelo papel de execução trava a ordem antes do contrato, enquanto a aplicação trava o contrato antes da ordem; uma corrida entre os dois caminhos pode terminar com o PostgreSQL abortando uma das transações por impasse, sem gravar nada inconsistente. Não testado.
- Sem teste de integração próprio nesta entrega: autorização com contrato ou cronograma mudados depois da preparação (`contract_start_changed`), autorização antes do dia de início (`contract_start_not_yet`, coberto no domínio) e leitura de `contract_start_checks` por pessoa sem vínculo. Na correção (abaixo), o cronograma mudado e a conferência sem vínculo ganharam teste; a autorização antes do dia de início continua coberta só no domínio.
- PostgreSQL local 16.15; a integração contínua usa 17.7 e não foi executada nesta máquina.
- Nada disso afirma aprovação comercial; a aceitação é do responsável pelo produto.

## Correção das revisões 026-fix e 027

Objeto: árvore de trabalho sobre `b2aa32d` (branch `claude/charming-curie-n1nhbt`), entregue no commit desta correção. Migração nova `0052_start_order_and_origin_review.sql` (SHA-384 `9e8a650ec550e3851cab03b91ecf92aa3a2a4484fe256c64ffe2cafcf5638df083ab347d9a22c60f3bf7e6b20da30a64`); 0001 a 0051 sem mudança. Nenhum evento novo de histórico: a auditoria usa chaves que já têm rótulo. Evidências em [correcao](issue-027/local/correcao/).

### Achados conferidos e corrigidos

Cada achado foi conferido no código antes da correção; nenhum foi falso positivo. Uma imprecisão: na M7, a revisão esperava "zero linhas" de `contract_start_checks` para quem não tem vínculo; a função é de linha única e devolve uma linha só com nulos. Não vaza nada; o teste conta as colunas preenchidas.

| Achado | Correção | Teste (código ou texto conferido) | Prova |
|---|---|---|---|
| 027 I1: pendência administrativa a partir de A iniciar tratada como "já começou", sem saída | Aplicação e banco com motivo e saída próprios na ficha, na preparação e na autorização: encerrar a pendência na seção Situação da execução; a ordem preparada antes é descartada, porque o contrato mudou, e outra é preparada. Decisão 0025, O20 | `start_order_review_pending_document_delegation_and_stale_schedule`: `contract_start_pending` com "Encerre a pendência" e "descarte esta ordem" na autorização e na preparação; banco "pendência administrativa: a execução não começa" e "a ordem de início só é preparada com o contrato A iniciar"; descarte e retomada depois de encerrar | P1, P2, A1 |
| 027 I2: delegação sem teste nem prova | Teste com delegante de gestor e delegado de quem tem Gerir contrato. Na verificação apareceu um furo real: quem tem Gerir contrato vigente sem indicação de gestor não entrava entre os impedidos, então o delegado dessa pessoa autorizava e recebia a pendência. Aplicação (`ever_held`) e banco (0052) passaram a contar quem tem ou teve vínculo com Gerir contrato na referência. Decisão 0025, O8 | Delegante e delegado: `contract_start_conflict`, banco "não autorizam o início", nenhum item na caixa; a revogação da delegação não libera | R3b (linha da delegação), P3, A3 |
| 027 I3: documento da ordem sem assinatura só testado na preparação | Sem mudança de regra | Versão nova sem assinatura: `contract_start_document` e banco "deixou de estar assinado" | P4, A4 |
| 027 M1: pendência técnica sem a referência | Cada linha diz "no contrato X" ou "na obra Y" e manda resolver em Obrigações técnicas daquela referência; linhas de obras diferentes não se fundem | Exigências no contrato e na obra, cada uma com a própria referência | A9b |
| 027 M2: reprogramação reutilizando o documento da ordem | Aplicação (lista e conferência) e banco (gatilho novo `guard_contract_schedule_start`). Decisão 0025, O19 | `invalid_input` com "diferente do contrato original e da ordem de início"; banco "não pode ser o documento de uma ordem de início" | P6, A5 |
| 027 M3: depois do início, reprogramação mudando o término | Opção mais restritiva, **pendente de confirmação** (O17): depois da ordem autorizada, a reprogramação mantém o término vigente na abertura e na aprovação (aplicação e banco). A proposta aberta antes do início com outro término fica sem aprovação e a mensagem manda descartar; a lista de instrumentos some. A mensagem diz que a mudança do prazo depende de aditivo, que ainda não existe, e só oferece repetir o término vigente | `contract_schedule_started` na abertura e na aprovação; banco "mantém o término da versão vigente"; aviso na proposta; descarte; lista de instrumentos vazia; abertura com término menor recusada com "repita o término vigente" (a abertura com o mesmo término depois do início não tem teste próprio) | P7, A6, A7 |
| 027 M4: início antes de evento já registrado | Preparação (aplicação e banco) e autorização (banco) recusam início anterior ao último registro de situação. Decisão 0025, O18. **Complemento (revisão 027-fix, m1 e I-1, migração 0054):** o evento original já corrigido contava pela data original, e o caso em que o prazo não cabe mais na vigência depois do último registro ficava sem saída; ver "Correção das revisões 027-fix e 028" em `ISSUE-028.md` | `contract_start_after_events` com a data; banco "não antecede o último registro de situação" | P5, A2 |
| 027 M5: auditoria menor que O15 | Preparação com valor; autorização com emissão, cronograma e documento; descarte com datas, prazo, cronograma, documento e valor | Consulta ao registro de auditoria sem chave faltando nos três atos | Sem guarda nova |
| 027 M6: "calculado no servidor" na tela | "calculado pelo sistema" | Navegador: a seção não contém "servidor" | Sem guarda |
| 027 M7: versão antiga, checks sem vínculo, reenvio simultâneo | Testes novos | Cronograma reprogramado e aprovado depois da preparação: `contract_start_changed` e banco "O cronograma aprovado mudou depois da preparação"; checks por quem não tem vínculo: nenhuma coluna preenchida; duas autorizações simultâneas com a mesma chave: as duas respondem bem, uma é a repetição e há um só evento de início | Coberto por P/A acima |
| 026-fix m1: corrida entre aprovação da escolha e devolução da origem | A guarda da aprovação trava a revisão de origem `FOR SHARE` antes de conferir (0052) | `quotation_choice_approval_waits_for_a_concurrent_return_of_the_origin`: a devolução segura a revisão; a aprovação espera e é recusada com "a escolha não é aprovada" | P8 |
| 026-fix m2: recálculo da abertura sem teste | Sem mudança de regra | `contract_schedule_reopening_recalculates_the_free_periods`: R$ 532,00 com 33,03/33,61/33,36, cópia 178,81 e 177,47, recálculo 178,80 e 177,48 na tela e gravado | A8 |
| 026-fix m3: K21 dizia "aplicação e banco" para a proposta | Texto de K21 corrigido (a proposta pela aplicação; a aprovação pela aplicação e pelo banco) | Documentação | Sem guarda |
| 026-fix m4: limite de grupos mandava reagrupar | A mensagem diz que o cronograma deste contrato não pode ser aberto nesta versão e que a mudança dos serviços depende de aditivo, que ainda não existe | Domínio: sem "Agrupe", com "aditivo, que ainda não existe" | Mensagem sem guarda |
| 026-fix m5: linha e intervalo em ISSUE-026 | `:1248` e "a 21:17:30 UTC", com nota | Documentação | Sem guarda |
| 026-fix m6: concordância com vários grupos | `incomplete_groups`: "o grupo A não fecha" e "os grupos A e B não fecham" | Domínio com um, dois e três grupos; aplicação com término menor: "Depois da cópia, o grupo ... não fecha 100%" | D1 |

### Regras desligadas (correção)

Cada regra foi desligada sozinha, o teste rodou com o código e os testes finais, falhou na asserção da própria regra e o arquivo foi restaurado por cópia, com o SHA-256 conferido. Trecho, SHA-256 do original, do desligado e do restaurado, linha da falha e SHA-256 dos testes em [regras-desligadas.log](issue-027/local/correcao/regras-desligadas.log) (P1 a P8 e A1 a A8 de 01:11:34 a 01:17:37 UTC; A9, A9b e D1 de 02:28:24 a 02:29:40 UTC, depois dos gates, com o SHA-256 do código conferido igual ao do fim dos gates).

| Prova | Regra | Falha |
|---|---|---|
| P1 | Banco: preparação com pendência administrativa | `contract_start_orders_tests.rs:1099`, mensagem própria ausente |
| P2 | Banco: autorização com pendência administrativa | `:1080` |
| R3b | Banco: linha da delegação (`delegation_peers`) | `:1182`, delegante de gestor autoriza direto |
| P3 | Banco: quem tem ou teve Gerir contrato entre os impedidos | `:1193`, delegado autoriza direto |
| P4 | Banco: documento ainda assinado na autorização | `:940` |
| P5 | Banco: início não anterior ao último registro | `:1142` |
| P6 | Banco: instrumento diferente do documento da ordem | `:988` |
| P7 | Banco: término mantido depois do início | `:1343` |
| P8 | Banco: trava `FOR SHARE` da origem | `contract_stages_tests.rs:1393`, aprovação aceita na corrida |
| A1 | Aplicação: código e saída da pendência | `contract_start_orders_tests.rs:1069`, `contract_start_unavailable` no lugar de `contract_start_pending` |
| A2 | Aplicação: início não anterior ao último registro | `:1137`, recusa genérica do banco no lugar de `contract_start_after_events` |
| A3 | Aplicação: Gerir contrato vigente ou passado entre os impedidos | `:1168`, item na caixa do delegado |
| A4 | Aplicação: documento ainda assinado na autorização | `:932` |
| A5 | Aplicação: documento da ordem fora da lista | `:976` |
| A6 | Aplicação: abertura com término mantido | `:1370` |
| A7 | Aplicação: aprovação com término mantido | `:1337` |
| A8 | Aplicação: recálculo na abertura | `contract_schedules_tests.rs:1487`, 178,81 no lugar de 178,80 |
| A9b | Aplicação: referência na linha técnica | `contract_start_orders_tests.rs:1259`, as duas linhas dizem "no contrato" (a primeira tentativa, A9, não isolava a regra e está explicada no registro) |
| D1 | Domínio: concordância dos grupos | `contract_schedule.rs:635`, "o grupo 01 A, o grupo 02 B não fecha 100%" |

### Gates (correção)

Registros em [correcao/gates](issue-027/local/correcao/gates/), todos depois da última mudança de código (horários em [horarios.txt](issue-027/local/correcao/gates/horarios.txt); SHA-256 do código no início e no fim). Chaves lidas de arquivo fora do repositório e não registradas. Os limites de tentativa do banco de desenvolvimento não foram limpos: o HTTP não devolveu 429.

| Gate | Resultado |
|---|---|
| `cargo fmt --all --check` | rc=0 |
| `cargo xtask check` | rc=0 (72 issues, 192 regras; política sem lógica JS/TS própria nem credenciais); repetido depois da última mudança da documentação |
| Clippy SSR (`--workspace --all-targets -D warnings`) | rc=0 |
| Clippy WASM (`hydrate`, `wasm32-unknown-unknown`) | rc=0 |
| Testes nativos `cargo test --locked --workspace` (01:25 a 01:28 UTC) | 465 passaram, 0 falharam, 315 ignorados (dependem de banco ou navegador); 1 novo no domínio (concordância e limite de grupos) |
| Persistência com PostgreSQL (`--ignored`) | 107 passaram, 0 falharam (lista de versões até a 52; funções novas fora de PUBLIC e do papel de execução) |
| Aplicação com PostgreSQL (`--ignored --test-threads=1`, 01:29 a 01:52 UTC) | 155 passaram, 0 falharam (3 novos: ordem de início da revisão, corrida da origem e recálculo da abertura) |
| HTTP (`canteiro-api --test auth`, banco de desenvolvimento) | 23 passaram, 0 falharam |
| `cargo xtask build` e `cargo xtask budget` | rc=0; WASM 1.022.899 de 1.048.576 B (Brotli), JS 9.275 B, CSS 16.978 B. O limite não foi alterado (antes da correção, 1.024.264 B) |
| Verificador de cálculo retirado de `target/site` antes do orçamento e regenerado depois | rc=0 |
| Navegador, todos os 18 arquivos numa rodada, sem filtro (`--no-fail-fast -- --ignored --nocapture`, 02:06 a 02:23 UTC) | 29 passaram, 0 falharam; o ensaio da ordem confere "calculado pelo sistema" e a ausência de "servidor" |
| Banco de desenvolvimento | Migrado pelo papel de migração até a 0052, sem superusuário, SHA-384 registrado e igual ao do arquivo ([dev-migrate.log](issue-027/local/correcao/dev-migrate.log)) |

SHA-256 dos registros, das capturas e do registro das provas em [SHA256SUMS](issue-027/local/correcao/SHA256SUMS); manifesto em [manifest.txt](issue-027/local/correcao/manifest.txt). Capturas do ensaio desta rodada a 360 e 1280 px em [correcao/capturas](issue-027/local/correcao/capturas/) (ordem preparada, resumo para quem autoriza, execução iniciada), conferidas abertas; as mensagens novas de recusa são conferidas pelos testes de aplicação, não por captura.

### Limites e pendências da correção

- O17 (término mantido depois do início), O18 (início não anterior ao último registro, com o cronograma zero exigindo reprogramação; **limite omitido na versão original, apontado pela revisão 027-fix, I-1**: quando o último registro mais o prazo passa do fim da vigência, nenhuma reprogramação resolve, porque ela não estende a vigência; a correção, na migração 0054, recusa com mensagem própria que remete ao aditivo, e a alternativa de início retroativo ficou pendente em O18) e a ampliação de O8 a quem tem ou teve Gerir contrato são opções mais restritivas, **pendentes de confirmação** do responsável pelo produto.
- A autorização antes do dia de início (`contract_start_not_yet`) continua coberta só no domínio.
- A corrida da m1 foi testada com a devolução segurando a revisão e a aprovação esperando; a ordem inversa (aprovação primeiro) depende da trava da devolução (0048), já existente.
- A mensagem do limite de grupos (m4) não tem prova de regra desligada: não é guarda, é texto.
- PostgreSQL local 16.15; a integração contínua usa 17.7 e não foi executada nesta máquina.
- Nada disso afirma aprovação comercial.
