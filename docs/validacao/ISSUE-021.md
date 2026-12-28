# Validação da issue #21

## Objeto

Conferência e aprovação de orçamentos: lista de conferência em três pesos com atalho para a correção, finalização, devolução, aprovação com segregação e alçada, desaprovação só sem contrato, conflito entre a prévia e o clique, e o resumo aprovado com SHA-256, responsável técnico e cronograma. Regras ORC08, ORC09, ORC20 e UX05, com ORC25 da issue 14 ([matriz](../MATRIZ-RASTREABILIDADE.md)); escolhas do produto na decisão [0019](../decisoes/0019-conferencia-aprovacao-orcamentos.md), pendentes de confirmação.

Testado: ramo `claude/charming-curie-n1nhbt` a partir do commit base registrado em [gates/base-commit.txt](issue-021/local/gates/base-commit.txt), com as alterações desta issue ainda não integradas; o commit da entrega é o que contém este arquivo. Bancos PostgreSQL locais de teste (descartáveis por teste), um banco descartável `canteiro_scratch21` usado para HTTP e navegador enquanto a migração ainda podia mudar, e o banco de desenvolvimento descartável, com a migração `0038_budget_approval.sql` aplicada uma vez na rodada final, sem edição posterior (SHA-256 em [migracoes-sha256.txt](issue-021/local/gates/migracoes-sha256.txt)). Dados fictícios em todos os testes.

Entregas:

- Migração `0038_budget_approval.sql`: atos da conferência e da aprovação (`budget_review_acts`), lista de quem alterou a revisão (`budget_revision_editors`), guarda dos atos, situação da revisão só com o ato, trava da referência do orçamento, revisão finalizada contando como em preparação, leitura por Conferir e Aprovar orçamento.
- Domínio `crates/domain/src/budget_review.rs` (atos e transições, motivo, lista de conferência em três pesos, seções do resumo).
- Persistência `crates/persistence/src/budget_reviews.rs`; serviço `crates/application/src/auth/organizations/budgets/review.rs`; contrato `BudgetCommand::Review` com `ReviewStep` e `RevisionDetail.review`; rota `GET /api/orcamentos/aprovacao` (resumo aprovado).
- Tela em `/orcamentos`: seção "Conferência e aprovação" com resumo (revisão, escopo, preço, prazo, responsável técnico, responsabilidade técnica, regra), comparação com a revisão aprovada ou de origem, pendências com atalho, botões "Finalizar conferência da revisão N" e "Aprovar revisão N de R$ X", devolução e desaprovação com motivo, resumo aprovado com SHA-256 e download, e a lista dos atos.
- Histórico com rótulos legíveis e motivos e autoria mascarados (decisão 0018, R12 e R13); avisos a quem alterou a revisão.
- Navegador: a simulação da aprovação com o superusuário (`approve()` em `tools/e2e/tests/budgets.rs`) foi trocada pelo caminho real da tela, e o passo de navegador da integração contínua deixou de receber a conexão de superusuário.

## Critérios de aceite

| Critério | Verificação |
|---|---|
| Sem cronograma válido, composição consistente ou responsável obrigatório não finaliza | Aplicação `review_blocks_finalize_segregates_approval_and_detects_changes_after_preview`: sem responsável e com serviço de quantidade zero, duas pendências que impedem finalizar, cada uma com o alvo (a linha do serviço, o cabeçalho), e `review_blocked`; corrigida a quantidade e indicado o responsável, a lista se atualiza e finaliza. Banco `review_acts_hold_authorship_state_segregation_and_quorum_against_direct_sql`: finalizar com quantidade zero e com responsável inativo recusado. Navegador: serviço com quantidade zero aparece em "Impede finalizar", o botão de finalizar some e "Ir para a linha" leva o foco à linha exata (`ob-row-…`). Domínio: cronograma ausente ou grupo que não fecha 100% impedem finalizar (testes de `budget_review.rs`). |
| Proponente e aprovador seguem a segregação | Aplicação: com a regra de segregação, quem alterou a revisão (com vínculo de aprovação) e quem finalizou recebem `approval_conflict`; o administrador sem vínculo, `approve_denied`; alçada abaixo do total, `approval_limit`; duas aprovações independentes acima do valor da regra. Banco: assinatura de quem alterou, do administrador que criou a revisão, de quem recebeu delegação do orçamentista, com vínculo de outra pessoa ou alçada menor recusada; aprovar com uma assinatura só recusado; segunda assinatura da mesma pessoa recusada (23505). |
| Aprovado sem vínculo volta com motivo; vinculado não se desaprova | Aplicação: motivo curto recusado (`invalid_input`); desaprovar volta para Em conferência e a aprovação anterior continua registrada; com o vínculo de contrato simulado, `review_state`. Banco: sem Aprovar orçamento, sem motivo e com aprovação inexistente recusados; vinculada recusada ("A revisão vinculada a contrato não é desaprovada."), também a mudança direta de situação. A vinculação real é da issue 24. |
| Mudança entre a prévia e o clique dá conflito e exige nova conferência | Aplicação: quantidade alterada depois da prévia recusa a finalização com `review_changed` citando "serviços"; responsável trocado depois da prévia recusa a aprovação citando "responsável"; mudança depois da finalização impede aprovar até devolver e finalizar de novo, e a assinatura antiga não conta. Banco `approval_lock_makes_policy_grant_and_manager_changes_wait`: com a trava da aprovação tomada, mudar a regra, revogar vínculo, inativar gestor e inativar o responsável esperam (tempo limite de 400 ms atingido); `two_approvers_racing_on_the_same_version_approve_once`: duas transações aprovando a mesma versão, uma aprova. Aplicação: dois aprovadores ao mesmo tempo, um aprova e o outro recebe conflito. |
| Finalizado com ART ou RRT pendente; aprovação bloqueada até documento válido | Aplicação `return_key_replay_technical_pending_race_and_linked_revision_follow_the_rules`: obrigação de ART do orçamento na aprovação; a conferência mostra "impede aprovar" com atalho para as obrigações técnicas, finaliza com o aviso, a aprovação é recusada com `review_blocked`; depois da ART registrada com documento na referência do orçamento, a pendência some e a revisão é aprovada. |

Experiência (UX05): o navegador confere o botão "Aprovar revisão 1 de R$ 352,00", o resumo com o preço e o responsável técnico antes de aprovar, a finalização pelo botão "Finalizar conferência da revisão 1", o resumo aprovado com SHA-256 de 64 caracteres e a devolução justificada (aplicação). A comparação com a revisão aprovada aparece na revisão 2 (captura `revisoes-pendencia`).

## Testes negativos exigidos

| Cenário | Onde |
|---|---|
| Empresa errada e acesso direto por ID | Aplicação: outra empresa recebe `budget_unavailable` ao finalizar e ao baixar o resumo; quem só consulta, `review_denied`. HTTP: comando de outra empresa responde 404; download de outra empresa, 404; sem sessão, 401. |
| Versão antiga | Aplicação: `version_conflict` com a versão anterior. Banco: ato com versão anterior recusado (23514). |
| Mesma chave com outro conteúdo | Aplicação: a mesma chave e o mesmo motivo repetem a resposta sem segundo ato; outro motivo com a mesma chave, `operation_key_reused`. |
| Concorrência | Banco: duas transações aprovando a mesma versão; trava da referência contra regra, vínculo, gestor e responsável. Aplicação: dois aprovadores com a mesma prévia ao mesmo tempo. |
| Vínculo perdido | Aplicação: membro com vínculo encerrado não lê mais o orçamento. Banco: o quórum conta só assinatura de membro ativo. |
| CSRF | HTTP `budgets_http_reads_need_a_session_and_commands_need_csrf_key_and_lease`: conferência sem CSRF, 403; sem chave, 400; campo desconhecido no passo, 400; sem Conferir orçamento, 403 `review_denied`; resumo de revisão não aprovada, 409 `not_approved`. |
| Verificação em duas etapas | Aplicação: aprovador sem a verificação recebe `mfa_required`. |
| SQL direto do papel de execução | Banco: situação sem ato, ato sem pessoa na transação, ato em nome de outra pessoa, finalizar sem Conferir, versão saltando, horário da planilha trocado junto com a situação, salto direto para aprovada, ato sem transição no fim da transação, total ou aprovações diferentes, regra de outra versão ou ausente, resumo que não é o SHA-256 da fotografia, alteração e exclusão de atos e da lista de quem alterou. |
| Dados pessoais | Aplicação: quem só consulta não lê o motivo da desaprovação nem o e-mail de quem conferiu ou aprovou; o resumo aprovado não traz e-mail. Histórico: `review_reasons_and_authors_are_masked`. |

## Regras desligadas

Cada regra nova foi desligada uma por vez, na migração (cópia compilada para o teste em banco descartável) ou no código do domínio e da aplicação, e restaurada em seguida com data atual, para a compilação seguinte não reaproveitar o binário com a regra desligada (ver Revisão adversarial). Em todas, algum teste falhou. Script e saídas em [regras-desligadas](issue-021/local/regras-desligadas/); o [resumo](issue-021/local/regras-desligadas/resumo.txt) guarda o SHA-256 das versões finais dos arquivos de teste:

- `crates/persistence/src/budget_reviews_database_tests.rs`: `bee01dd3422047f68d13b4f3dc867d7123a30ba17968563e65b063326a5c4790`
- `crates/application/src/auth/organizations/budget_reviews_tests.rs`: `dbae393c1d6ef6094a5e64a49f9f2d26c2348c83bf21eeef2f01f2dd85d8208b`

| Regra desligada | Onde falhou | Registro |
|---|---|---|
| Situação muda só com o ato registrado | banco, situação alterada sem ato aceita | [D01](issue-021/local/regras-desligadas/D01.log) |
| Ato em nome de quem age | banco, ato sem autor ou de outra pessoa aceito | [D02](issue-021/local/regras-desligadas/D02.log) |
| A transição não muda o horário da planilha | banco, mudança de conteúdo junto com a situação aceita | [D03](issue-021/local/regras-desligadas/D03.log) |
| Finalizar exige Conferir orçamento | banco, finalização sem o vínculo aceita | [D04](issue-021/local/regras-desligadas/D04.log) |
| Finalizar sem pendência | banco, finalização com quantidade zero aceita | [D05](issue-021/local/regras-desligadas/D05.log) |
| Pessoa impedida não assina | banco, assinatura de quem alterou aceita | [D06](issue-021/local/regras-desligadas/D06.log) |
| Quantidade de aprovações da regra | banco, aprovação com uma assinatura aceita | [D07](issue-021/local/regras-desligadas/D07.log) |
| Resumo é o SHA-256 da fotografia | banco, resumo diferente aceito | [D08](issue-021/local/regras-desligadas/D08.log) |
| Vinculada não se desaprova | banco, desaprovação de revisão vinculada aceita | [D09](issue-021/local/regras-desligadas/D09.log) |
| Atos definitivos | banco, alteração pelo dono das tabelas aceita | [D10](issue-021/local/regras-desligadas/D10.log) |
| Trava da referência durante a aprovação | banco, mudança da regra não esperou a aprovação | [D11](issue-021/local/regras-desligadas/D11.log) |
| Assinar exige regra de aprovação | banco, aprovação sem regra aceita | [D12](issue-021/local/regras-desligadas/D12.log) |
| Prévia igual ao clique | aplicação, mudança depois da prévia aceita | [A01](issue-021/local/regras-desligadas/A01.log) |
| Verificação em duas etapas para aprovar | aplicação, aprovador sem a verificação chegou a outra regra | [A02](issue-021/local/regras-desligadas/A02.log) |
| Segregação na aplicação | aplicação, quem alterou aparece podendo aprovar | [A03](issue-021/local/regras-desligadas/A03.log) |
| Quantidade zero impede finalizar | aplicação, só uma pendência em vez de duas | [A04](issue-021/local/regras-desligadas/A04.log) |
| ART ou RRT pendente impede aprovar | aplicação, pendência de aprovação não listada | [A05](issue-021/local/regras-desligadas/A05.log) |
| Mudança depois da finalização impede aprovar | aplicação, pendência não listada | [A06](issue-021/local/regras-desligadas/A06.log) |
| Vinculada não se desaprova (domínio) | aplicação, o pedido chega ao banco, que recusa sem explicar (`budget_refused` em vez de `review_state`) | [A07](issue-021/local/regras-desligadas/A07.log) |

## Revisão adversarial

- **Concorrência da aprovação**: a assinatura e a mudança de situação tomam, nesta ordem, a linha da revisão, a trava da referência do orçamento e o responsável técnico. Regra de aprovação, vínculos e gestores dessa referência esperam a aprovação em andamento (teste de banco com tempo limite). Encontrado na revisão: o gatilho da trava rodava depois de outro gatilho da mesma tabela e não protegia a primeira leitura; passou a rodar primeiro (`a0_budget_review_lock`), antes de a migração ir ao banco de desenvolvimento.
- **Quórum**: a primeira versão da conta de aprovações independentes tinha coluna ambígua (erro 42702 só com duas assinaturas); reescrita com nomes próprios e conferida pelo teste de duas aprovações e pela prova de regra desligada.
- **Versão antiga e prévia**: o clique leva a versão e o resumo SHA-256 das sete seções; qualquer diferença recusa com a lista das seções mudadas. Mudança depois da finalização não deixa aprovar com a conferência antiga (ORC08); a assinatura anterior à mudança não conta.
- **Empresa errada e ID direto**: o comando localiza a revisão pela empresa da sessão; de outra empresa responde "não encontrado" sem revelar se existe. O download do resumo segue a mesma regra.
- **Duplicidade**: chave de operação por ato; a mesma chave com outro conteúdo é recusada. Uma assinatura por pessoa e aprovação (índice único).
- **Vínculo perdido**: a autorização roda de novo na transação do ato. Limite que fica: a inativação do membro da empresa não espera a aprovação em andamento (decisão 0019, Limites).
- **Comunicação de erro**: cada recusa diz o que aconteceu, que nada foi gravado e o que fazer; os rótulos da conferência levam ao lugar da correção. Textos revistos nas capturas: "período(s)" no prazo e o aviso de outra revisão aprovada, que agora diz que a anterior continua valendo.
- **Pilha**: o comando de conferência aumentou o futuro do serviço; as chamadas de leitura e autorização passaram a ser guardadas fora da pilha (`Box::pin`), e a suíte inteira roda com a pilha padrão.
- **Auditoria**: o registro da assinatura usa a versão da revisão sem versão anterior (a assinatura não muda a revisão), o que a regra do histórico exige.
- **Procedimento de prova**: na primeira rodada das provas de regra desligada, o script restaurava o arquivo com a data de antes da alteração, e a compilação seguinte reaproveitava o binário com a regra desligada. Isso fez a suíte de aplicação falhar numa rodada de gates (desaprovação de revisão vinculada recusada só pelo banco). O script passou a marcar o arquivo restaurado com a data atual, as provas foram refeitas do zero e os gates refeitos depois disso. As provas das issues anteriores usaram cópia com `cp`, que grava data nova, e não têm esse problema.
- **Imutabilidade dos atos**: a prova de regra desligada mostrou que o gatilho que impede alterar e apagar atos não era exercido, porque a permissão de tabela recusa antes. O teste de banco passou a tentar também com o usuário dono das tabelas, e a prova agora falha como deve.
- **Limites de tamanho**: lista de atos com as 200 mais recentes, até 50 pendências por tipo com contagem do restante, comparação com até 50 linhas, até 50 avisos por ato, fotografia aprovada de até 32 MiB.
- **Decimal**: total, alçada e valor da regra em decimal exato; o banco confere o total da fotografia com o da revisão.

## Gates

Ver [gates/resumo.txt](issue-021/local/gates/resumo.txt) e os registros na mesma pasta. Rodada completa com o mesmo comando e as mesmas variáveis da integração contínua, sem a conexão de superusuário no navegador.

| Gate | Resultado |
|---|---|
| `cargo fmt --check`, `cargo xtask check` | rc=0 |
| clippy SSR (`--workspace --all-targets -D warnings`) e WASM (`hydrate`, `wasm32`) | rc=0. Na rodada anterior, interrompida, o clippy apontou função de teste com argumentos demais; corrigido como no resto do repositório |
| Testes nativos (`cargo test --workspace`) | 416 passaram, 0 falharam, 270 ignorados (os de banco e navegador rodam abaixo) |
| Persistência (`--ignored`) | 101 passaram |
| Aplicação (`--ignored --test-threads=1`) | 124 passaram |
| Migração do banco de desenvolvimento | rc=0; 0038 aplicada uma vez, sem edição posterior ([dev-migrate.log](issue-021/local/gates/dev-migrate.log), com a soma registrada pelo banco igual à do arquivo) |
| HTTP (`canteiro-api --test auth --ignored`) | 21 passaram |
| `cargo xtask build` e `cargo xtask budget` | rc=0; WASM 924.133 de 1.048.576 B em Brotli (era 916.725), JS 9.268, CSS 16.239 |
| Navegador, todos os arquivos de `tools/e2e/tests` | access, auth, browser (2), calculations (2), catalogs, compositions, documents, forms (3), history, inbox, organizations, parties, portfolio, projects, prototype e technical passaram. budgets: 2 de 3 na rodada completa; `budgets_work_in_the_browser` falhou com "Missing verification fixture". Causa: os três testes do arquivo rodam em paralelo e a fila de mensagens empresta por 60 segundos cada mensagem lida, então um teste prendia a mensagem de cadastro de outro (a correção da issue 20 evitava marcar a mensagem alheia como entregue, mas não o empréstimo). Corrigido em `tools/e2e/tests/budgets.rs`: cadastro e leitura um de cada vez, com nova leitura até o empréstimo vencer. Depois disso o arquivo passou duas vezes seguidas, 3 de 3 ([rodada 1](issue-021/local/gates/e2e-budgets-rodada1.log), [rodada 2](issue-021/local/gates/e2e-budgets-rodada2.log)); os demais arquivos não mudaram depois da rodada completa |
| `cargo deny --locked check` | rc=1 só pelos avisos conhecidos: serde_json (três), url (um), chrono e chrono-tz sem manutenção |

Uma rodada anterior parou por falta de espaço em disco durante a compilação; os resultados dela foram descartados e a pasta de compilação incremental foi apagada antes desta rodada, que compilou sem cache incremental (`CARGO_INCREMENTAL=0`).

## Capturas

Em [capturas](issue-021/local/capturas/), geradas pelo teste `budget_revisions_and_price_updates_work_in_the_browser` e abertas e conferidas em 360 e 1280 px:

- `budgets-revisoes-conferencia`: revisão em conferência sem pendências, com o resumo e o botão "Finalizar conferência da revisão 1".
- `budgets-revisoes-aprovacao`: visão do aprovador, com revisão, escopo, preço, prazo, responsável técnico, responsabilidade técnica e regra, o botão "Aprovar revisão 1 de R$ 352,00", o texto da consequência e a devolução para ajuste.
- `budgets-revisoes-aprovada`: revisão aprovada com o resumo aprovado, o SHA-256, o download e a desaprovação com motivo.
- `budgets-revisoes-pendencia`: revisão 2 com serviço de quantidade zero em "Impede finalizar", o atalho "Ir para a linha", a comparação com a revisão 1 aprovada e o aviso de outra revisão aprovada.

Sem rolagem horizontal da página, campos com rótulo e sem IDs repetidos (conferido pelo próprio teste). Em 360 px a tabela da planilha rola dentro do próprio quadro, como nas issues anteriores. O e-mail de quem aprovou aparece para o próprio aprovador (decisão 0019, A13).

## Não verificado

- Vinculação real a contrato (issue 24): simulada nos testes de aplicação e de banco com o superusuário do banco de teste. O navegador não passa por revisão vinculada.
- Navegador sem devolução, desaprovação, ART pendente e duas aprovações; esses caminhos estão cobertos na aplicação e no banco.
- Inativação do membro da empresa no mesmo instante da última aprovação (limite registrado na decisão 0019).
- O banco confere o SHA-256 e o total da fotografia aprovada, não cada seção do conteúdo; a montagem da fotografia é da aplicação.
- Desempenho da conferência com 10.000 serviços não foi medido.
- Leitor de tela real não foi usado; o teste confere rótulos, foco na linha da pendência e acesso pelo teclado.
- Aprovação comercial: nada aqui substitui o aceite do responsável pelo produto. As escolhas da decisão 0019 seguem pendentes de confirmação.
