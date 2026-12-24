# Validação da issue #20

## Objeto

Revisões do orçamento: nova revisão da mesma variação por **Duplicar mantendo preços** ou **Criar revisão com preços atualizados** pela edição de catálogo escolhida, e atualização de preços por fator ou índice nos serviços marcados ou em todos os serviços da revisão em conferência, com prévia antes de gravar, motivo, autor, relação entre versões e histórico. Regras ORC07, ORC21 e ORC22 ([matriz](../MATRIZ-RASTREABILIDADE.md)); escolhas do produto na decisão [0018](../decisoes/0018-revisoes-precos.md), pendentes de confirmação; contas em [calculos.md](../regras/calculos.md) §3.3 (`C360-ATUALIZACAO-1`).

Testado: ramo `claude/charming-curie-n1nhbt` a partir do commit base registrado em [gates/base-commit.txt](issue-020/local/gates/base-commit.txt), com as alterações desta issue ainda não integradas; o commit da entrega é o que contém este arquivo. Banco PostgreSQL local de teste (bancos descartáveis por teste) e banco de desenvolvimento descartável, com a migração `0035_budget_revisions.sql` aplicada uma vez, sem edição posterior (SHA-256 em [migracoes-sha256.txt](issue-020/local/gates/migracoes-sha256.txt)). Dados fictícios em todos os testes.

Entregas:

- Migração `0035_budget_revisions.sql`: linhagem da revisão, uma revisão em conferência por variação, regras de cópia fiel na transação de criação, registro imutável das atualizações de preço e suas linhas, isolamento por empresa e leitura restrita.
- Domínio `crates/domain/src/budget_revision.rs` (modos, bases, alcance, fator, índice, preço novo, resultado de cópia) e testes em `crates/domain/tests/budget_revision.rs`.
- Persistência `crates/persistence/src/budget_revisions.rs`; serviço `crates/application/src/auth/organizations/budgets/revisions.rs`; contratos `CreateRevision` e `SheetChange::UpdatePrices` com `preview_hash`, e `BudgetsResponse.preview`.
- Tela em `/orcamentos`: bloco "Nova revisão desta variação", ferramenta "Atualizar preços por fator ou índice", prévia com linhas antes e depois e confirmações, origem da revisão e histórico de atualizações. A revisão também abre pelo endereço (`?orcamento=…&revisao=…`).
- Histórico com rótulos legíveis ("Nova revisão do orçamento criada", "Preços da planilha atualizados por fator ou índice").

## Critérios de aceite

| Critério | Verificação |
|---|---|
| Base 10 atualizada para 11: duplicar conserva 10 e copiar atualizado mostra 11 | Aplicação `new_revisions_duplicate_or_update_prices_and_never_touch_the_source` (linhas 383 a 466 de `budget_revisions_tests.rs`): revisão 1 com 10,00; edição de abril com 11,00; duplicar mostra 10,00, atualizar mostra 11,00, o serviço fora da edição mantém o preço com o motivo, e a revisão 1 continua com 10,00. Domínio: `copied_price` e exemplo 10 para 11. Banco: cópia fiel aceita e cópia com preço alterado recusada. Navegador: duplicar mantém R$ 352,00 na revisão 2. |
| Índice em seleção não altera serviços fora dela; ação em todos exige decisão explícita | Aplicação `factor_and_index_update_only_the_chosen_lines_of_the_revision_in_preparation`: dois de dez serviços passam de 100,00 para 110,00 e os outros oito ficam; "todos" sem a confirmação recusa com `all_confirm_required`, sem a do acúmulo com `accumulate_confirm_required`, e nada é gravado; por índice 105 ÷ 100 = 1,05. Banco: "todos" que não cobre todos os serviços ativos é recusado no fim da transação. Navegador: fator 1,10 em P-01 e P-02 deixa P-03 em R$ 100,00; "todos" sem confirmação mostra o motivo e mantém a prévia na tela. |
| Revisão aprovada não aceita reajuste silencioso | Aplicação: na revisão aprovada e vinculada a atualização é recusada com `revision_locked`, e a mensagem orienta a criar nova revisão. Banco: atualização de preço em revisão aprovada recusada pela regra da planilha. Navegador: revisão aprovada mostra "crie uma nova revisão" e não oferece edição. A aprovação real é das issues 21 e 24; aqui o estado foi simulado com o superusuário do banco de teste. |
| Nova revisão mantém documentos e orçamento de origem rastreáveis sem transferir aprovação anterior | Aplicação: nova revisão nasce em conferência, versão 1, com origem, versão de origem, modo e motivo; a revisão de origem não muda; cronograma copiado; auditoria com origem e totais. Banco: revisão nova em estado aprovado, sem origem, de outra variação ou com número errado é recusada; a linhagem não muda depois. Navegador: a revisão 2 mostra "Criada a partir da revisão 1". Documentos ficam no escopo do orçamento (issue 7) e não são copiados nem movidos. |
| Rótulos claros e diferença antes de confirmar | Navegador: botões "Duplicar mantendo preços" e "Criar revisão com preços atualizados"; prévia com "Nada foi gravado ainda", linhas antes e depois, total antes e depois e diferença. Aplicação: a prévia não grava e não exige chave; confirmar com prévia diferente é recusado com `preview_changed`. |

## Testes negativos exigidos

| Cenário | Onde |
|---|---|
| Empresa errada e acesso direto por ID | Aplicação: outra empresa e ID inexistente recebem `budget_unavailable`, para revisão e para atualização. HTTP: comando de outra empresa responde 404 `budget_unavailable` e não cria revisão. Banco: quem é de fora lê zero linhas do histórico de preços. |
| Versão antiga | Aplicação: `version_conflict` na nova revisão e na atualização; prévia guardada depois de outra gravação recusada. |
| Repetição com a mesma chave e outro conteúdo | Aplicação: mesma chave e mesmo conteúdo repete a resposta; com outro conteúdo, `operation_key_reused`. |
| Concorrência entre duas transações | Aplicação: duas novas revisões ao mesmo tempo na mesma variação, uma cria e a outra recebe `revision_in_preparation`; duas confirmações iguais de preço, uma grava e a outra encontra a versão nova. Banco: segunda revisão em conferência recusada pelo índice único (23505). |
| Vínculo perdido | Aplicação: gestor inativado recebe `budget_forbidden` ao criar revisão. |
| Reserva vencida | Aplicação: depois do vencimento, nem a prévia de preço vale (`edit_lost`). HTTP: atualização sem reserva recebe `edit_lost`. |
| CSRF | HTTP `budgets_http_reads_need_a_session_and_commands_need_csrf_key_and_lease`: nova revisão e atualização de preços sem CSRF recebem 403, inclusive a prévia; campo desconhecido no comando recebe 400. |
| SQL direto do papel de execução | Banco `revisions_and_price_updates_hold_against_direct_sql`: revisão nova por dono sem vínculo de edição, sem origem, de outra variação, com número errado, edição inválida ou já aprovada; nível ou serviço sem predecessora, quantidade ou preço alterados, origem de catálogo, operação, avanço de versão, cronograma e alteração de nível na transação de criação; cópia incompleta no fim; linhagem alterada depois; nível ligado fora da criação; atualização com outro autor, fator 11, índice inválido, preço novo errado, preço antigo errado, item sem o preço novo, resumo divergente, "todos" incompleto, acúmulo não declarado ou declarado sem atualização anterior; alteração e exclusão do registro. |
| Dados pessoais a quem só consulta | Aplicação: quem só consulta vê "Gestor do orçamento" na origem e no histórico de atualizações; navegador: a origem não mostra o e-mail para quem só consulta. |

## Regras desligadas

Cada regra nova foi desligada uma por vez, em banco descartável (migração alterada só na cópia compilada para o teste, restaurada depois e conferida pelo mesmo SHA-256 `f4bf74fd…5704`) ou no código da aplicação (restaurado e conferido por comparação). Cada registro guarda o SHA-256 do arquivo de teste usado. Em todos, algum teste falhou.

| Regra desligada | Resultado | Registro |
|---|---|---|
| Nova revisão só por gestor, da mesma variação, número seguinte, edição válida | falha: esperava "Nova revisão só por gestor com vínculo de edição neste orçamento." | [db-revisao-nova](issue-020/local/regra-desligada/db-revisao-nova.log) |
| Uma revisão em conferência por variação (índice) | falha: segunda revisão aceita | [db-uma-em-preparo](issue-020/local/regra-desligada/db-uma-em-preparo.log) |
| Nível copiado da origem | falha: esperava "cada nível vem da revisão de origem" | [db-linhagem-nivel](issue-020/local/regra-desligada/db-linhagem-nivel.log) |
| Serviço copiado da origem | falha: esperava "cada serviço vem da revisão de origem" | [db-servico-predecessor](issue-020/local/regra-desligada/db-servico-predecessor.log) |
| Cronograma copiado da origem | falha: esperava "o cronograma é o da revisão de origem" | [db-cronograma-linhagem](issue-020/local/regra-desligada/db-cronograma-linhagem.log) |
| Nada além da cópia na criação | falha: mudança na revisão durante a criação aceita (esperava "A revisão criada agora não muda na mesma operação") | [db-criacao-sem-outras-mudancas](issue-020/local/regra-desligada/db-criacao-sem-outras-mudancas.log) |
| Cópia completa no fim da transação | falha: cópia incompleta aceita (esperava "A nova revisão leva cada nível, serviço e o cronograma") | [db-copia-completa](issue-020/local/regra-desligada/db-copia-completa.log) |
| Registro da atualização: autor, imutável | falha: registro com outro autor aceito | [db-cabecalho-atualizacao](issue-020/local/regra-desligada/db-cabecalho-atualizacao.log) |
| Linha da atualização: preço atual e preço novo | falha: preço novo errado aceito | [db-linha-atualizacao](issue-020/local/regra-desligada/db-linha-atualizacao.log) |
| Planilha recebe o preço registrado | falha: item sem o preço novo aceito | [db-linha-aplicada](issue-020/local/regra-desligada/db-linha-aplicada.log) |
| Resumo, "todos" e acúmulo | falha: resumo divergente aceito no fim da transação | [db-resumo-alcance-acumulo](issue-020/local/regra-desligada/db-resumo-alcance-acumulo.log) |
| Leitura restrita do histórico de preços | falha: leitura fora do orçamento retornou 1 linha em vez de 0 | [db-leitura-historico-precos](issue-020/local/regra-desligada/db-leitura-historico-precos.log) |
| Aplicação: versão esperada da revisão de origem | falha: versão antiga aceita | [app-versao-antiga](issue-020/local/regra-desligada/app-versao-antiga.log) |
| Aplicação: revisão em preparação antes de gravar | falha: a prévia e a tela não explicam (a gravação ainda é barrada pelo índice) | [app-uma-em-preparo](issue-020/local/regra-desligada/app-uma-em-preparo.log) |
| Aplicação: atualizar exige consulta ao catálogo | falha: `invalid_input` em vez de `catalog_required` | [app-catalogo-exigido](issue-020/local/regra-desligada/app-catalogo-exigido.log) |
| Aplicação: prévia da nova revisão confere | falha: prévia diferente aceita | [app-previa-nova-revisao](issue-020/local/regra-desligada/app-previa-nova-revisao.log) |
| Aplicação: prévia de preços confere | falha: prévia diferente chega a outra regra | [app-previa-precos](issue-020/local/regra-desligada/app-previa-precos.log) |
| Aplicação: "todos" exige confirmação | falha: gravou sem confirmação | [app-todos-exige-confirmacao](issue-020/local/regra-desligada/app-todos-exige-confirmacao.log) |
| Aplicação: acúmulo exige confirmação | falha: gravou sem confirmação | [app-acumulo-exige-confirmacao](issue-020/local/regra-desligada/app-acumulo-exige-confirmacao.log) |
| Aplicação: e-mail oculto para quem só consulta | falha: e-mail mostrado | [app-autor-oculto](issue-020/local/regra-desligada/app-autor-oculto.log) |

As regras dos gatilhos sobre as colunas da linhagem e sobre alteração e exclusão do registro de preços também existem, mas o papel de execução é barrado antes pelas permissões de coluna e de tabela (42501 "permission denied"); o teste confere essa recusa, não a mensagem do gatilho, que fica como segunda camada.

## Revisão adversarial

- **Acúmulo declarado sem atualização anterior** era aceito pelo banco: o registro podia dizer "acumulado" sem ser. Corrigido na migração antes de aplicá-la ao banco de desenvolvimento, com teste.
- **Número da revisão** somava sem limite; passou a usar soma saturada, e o banco confere o número seguinte.
- **Revisão aberta pelo endereço**: o link para a revisão nova não abria a revisão escolhida (o navegador mostrava a última); corrigido em `crates/web/src/budgets/mod.rs`, encontrado pelo teste de navegador.
- **Pilha estourada**: na primeira rodada completa, um teste da issue 18 estourou a pilha de 2 MiB do teste em compilação de depuração, porque as respostas ficaram maiores. A prévia, a origem e o bloco de nova revisão passaram a ser guardados fora da pilha (`Box`) e as chamadas novas do serviço também; a suíte inteira passou de novo com a pilha padrão. Essa troca mudou uma linha do teste de aplicação depois das provas de regra desligada (`*preview` na linha 129); os SHA-256 dos registros `app-*` são da versão anterior a essa linha.
- **Motivo visível a quem consulta**: a tela agora avisa para não escrever dados pessoais no motivo (decisão 0018, R7).
- **Segregação**: criar revisão exige vínculo de edição no servidor e no banco; no banco, o dono da empresa sem vínculo de edição é recusado (teste de banco). A prévia passa pela mesma autorização do comando.
- **Limites**: lista de serviços marcados limitada ao máximo de serviços da revisão; textos com tamanho máximo; corpo da requisição limitado; prévia mostra até 800 linhas; histórico de atualizações até 50 registros.
- **Decimal**: contas só com decimal exato; o banco repete `round(preço × fator, 6)`, que no PostgreSQL arredonda o empate afastando de zero, como o domínio.

## Gates

Ver [gates/resumo.txt](issue-020/local/gates/resumo.txt) e os registros na mesma pasta.

| Gate | Resultado |
|---|---|
| `cargo fmt --check`, `cargo xtask check` | rc=0 |
| clippy SSR (`--workspace --all-targets -D warnings`) e WASM (`hydrate`, `wasm32`) | rc=0 |
| Testes nativos (`cargo test --workspace`) | 405 passaram, 0 falharam, 261 ignorados (os de banco e navegador rodam abaixo) |
| Persistência (`--ignored`) | 95 passaram |
| Aplicação (`--ignored --test-threads=1`) | 121 passaram |
| Migração do banco de desenvolvimento | rc=0; 0035 aplicada uma vez, sem edição posterior |
| HTTP (`canteiro-api --test auth --ignored`) | 21 passaram (limpeza prévia de `canteiro_auth.rate_limits` registrada em `rate-limits.log`) |
| `cargo xtask build` e `cargo xtask budget` | rc=0; WASM 916.281 de 1.048.576 B em Brotli (era 907.214), JS 9.272, CSS 16.239 |
| Navegador, todos os arquivos de `tools/e2e/tests` | access, auth, calculations, catalogs, compositions, documents, forms, history, inbox, organizations, parties, portfolio, projects, prototype e technical passaram. budgets falhou na primeira rodada ("Missing verification fixture"): os três testes do arquivo rodam em paralelo e cada um marcava como entregues as mensagens de verificação dos outros; corrigido para cada teste consumir só as próprias mensagens, e a segunda rodada passou (3 de 3). browser falhou nas duas rodadas em `rendered_page_hydrates_and_recovers_with_keyboard` ("Element not reachable by Tab: #foundation-details-toggle", página inicial); ver Não verificado. |
| `cargo deny --locked check` | rc=1 só pelos avisos conhecidos: serde_json (três), url (um), chrono e chrono-tz sem manutenção |

## Capturas

Em [capturas](issue-020/local/capturas/), geradas pelo teste `budget_revisions_and_price_updates_work_in_the_browser` e abertas e conferidas em 360 e 1280 px: prévia do fator nos serviços marcados, prévia de todos com as duas confirmações, prévia da nova revisão, revisão 2 com a origem, e a mesma revisão para quem só consulta. Sem rolagem horizontal da página, campos com rótulo e sem IDs repetidos (conferido pelo próprio teste).

## Não verificado

- Aprovação e vínculo a contrato reais (issues 21 e 24): simulados com o superusuário do banco de teste, também no navegador (`CANTEIRO_E2E_ADMIN_DATABASE_URL`). A integração do bloqueio pela interface fica para a issue 70.
- No banco, o ramo do modo de atualização (preço da edição na cópia) tem só o caso aceito pela aplicação; não há teste de banco que tente gravar outro preço nesse modo. O resultado "unidade diferente" foi testado só no domínio.
- Navegador sem o modo de atualização pelo catálogo (coberto na aplicação) e sem atualização por índice (coberta na aplicação).
- Desempenho da cópia com 10.000 serviços não foi medido nesta issue.
- Teste de navegador `rendered_page_hydrates_and_recovers_with_keyboard` (`tools/e2e/tests/browser.rs`) falha na página inicial, que esta issue não altera (nenhum arquivo da casca, da página inicial ou desse teste mudou). As validações anteriores não rodavam esse arquivo. Não foi possível confirmar no commit base: o banco de desenvolvimento já tem a 0035 e o servidor do commit base recusa banco com migração desconhecida. Fica registrado como falha não atribuída, a investigar fora desta issue.
- Dados pessoais: a origem e o histórico de preços escondem o e-mail de quem só consulta, mas a lista de gestores e o aviso "Em edição por" da issue 18 continuam mostrando o e-mail a quem lê o orçamento (visto na captura `budgets-revisoes-consulta-1280.png`). Uniformizar é decisão pendente (0018, R7).
- Leitor de tela real não foi usado; o teste confere rótulos, foco na prévia e acesso pelo teclado.
