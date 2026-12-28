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
| Base 10 atualizada para 11: duplicar conserva 10 e copiar atualizado mostra 11 | Aplicação `new_revisions_duplicate_or_update_prices_and_never_touch_the_source` (linhas 383 a 466 de `budget_revisions_tests.rs`): revisão 1 com 10,00; edição de abril com 11,00; duplicar mostra 10,00, atualizar mostra 11,00, o serviço fora da edição mantém o preço com o motivo, e a revisão 1 continua com 10,00. Domínio: `copied_price` e exemplo 10 para 11. Banco, só no modo duplicar: cópia fiel aceita e cópia com preço alterado recusada (o modo de atualizar ganhou teste de banco na correção da revisão 020, abaixo). Navegador: duplicar mantém R$ 352,00 na revisão 2. |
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
- **Pilha estourada**: na primeira rodada completa, um teste da issue 18 estourou a pilha de 2 MiB do teste em compilação de depuração, porque as respostas ficaram maiores. A prévia, a origem e o bloco de nova revisão passaram a ser guardados fora da pilha (`Box`) e as chamadas novas do serviço também; a suíte inteira passou de novo com a pilha padrão. Essa troca mudou uma linha do teste de aplicação depois das provas de regra desligada (`*preview` na linha 129); os SHA-256 dos registros `app-*` desta pasta são da versão anterior a essa linha e não identificam o arquivo entregue. As provas foram refeitas na correção da revisão 020 (abaixo), sobre o arquivo final.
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
- Teste de navegador `rendered_page_hydrates_and_recovers_with_keyboard` (`tools/e2e/tests/browser.rs`) falha na página inicial, que esta issue não altera (nenhum arquivo da casca, da página inicial ou desse teste mudou). Não foi possível confirmar no commit base: o banco de desenvolvimento já tem a 0035 e o servidor do commit base recusa banco com migração desconhecida. Registrado aqui como falha não atribuída; a causa foi encontrada e corrigida na correção da revisão 020 (abaixo). Texto corrigido: esta versão dizia que as validações anteriores não rodavam esse arquivo, o que é falso para as issues 3 a 7 e 12, que o rodaram e o tiveram aprovado.
- Dados pessoais: a origem e o histórico de preços escondem o e-mail de quem só consulta, mas a lista de gestores e o aviso "Em edição por" da issue 18 continuam mostrando o e-mail a quem lê o orçamento (visto na captura `budgets-revisoes-consulta-1280.png`). Uniformizar é decisão pendente (0018, R7).
- Leitor de tela real não foi usado; o teste confere rótulos, foco na prévia e acesso pelo teclado.

## Correção da revisão 020

Objeto testado: ramo `claude/charming-curie-n1nhbt` a partir do commit `27dc0aa` ([correcao/gates/base-commit.txt](issue-020/local/correcao/gates/base-commit.txt)), com as alterações desta correção; o commit da entrega é o que contém esta seção. Migração nova `0036_budget_revisions_review.sql`, alterada só em bancos de teste descartáveis e aplicada uma vez ao banco de desenvolvimento, sem edição posterior (SHA-256 em [migracoes-sha256.txt](issue-020/local/correcao/gates/migracoes-sha256.txt)). As evidências anteriores desta issue ficam como estavam. Dados fictícios.

### Achados da issue 20

| Achado | O que foi feito | Prova |
|---|---|---|
| B1 navegador exige variável que a CI não define | O passo de navegador da CI define `CANTEIRO_E2E_ADMIN_DATABASE_URL` com o superusuário do PostgreSQL descartável do próprio fluxo, pelo mesmo padrão das outras conexões (`CANTEIRO_FIXTURE_ADMIN`, exportada e apagada no passo). O servidor iniciado pelos testes não recebe a variável. Documentado em `docs/desenvolvimento.md` | Passo da CI simulado localmente com o mesmo comando (`cargo test --locked -p canteiro-e2e --no-fail-fast -- --ignored --nocapture`) e as mesmas variáveis: [e2e-ci.log](issue-020/local/correcao/gates/e2e-ci.log), 17 arquivos e 23 testes aprovados. A CI real não foi executada |
| I1 teste de teclado quebrado desde a issue 13 | Causa: `tab_to` desistia no 12º Tab; desde `8ddcf5d` (issue 13, link "Projetos") o botão deixou de estar entre os 12 primeiros, e hoje há 17 elementos antes dele. O teste agora (a) conta os elementos alcançáveis antes do botão, exige menos de 25 e chega ao botão com exatamente esse número de Tabs a partir do início; (b) recarrega, confere que o primeiro Tab é "Pular para o conteúdo", com foco visível, que Enter leva o foco ao conteúdo e que o botão está a até 3 Tabs dali. O link de pular não movia o foco depois da hidratação (o roteador trata os links); a casca passou a levar o foco ao conteúdo no clique (`crates/web/src/lib.rs`), e sem WebAssembly o link nativo continua valendo | `browser.rs` aprovado (2 de 2) no passo da CI; registro "17 elementos alcançáveis por Tab antes do botão" no [e2e-ci.log](issue-020/local/correcao/gates/e2e-ci.log); a afirmação de que o teste falhava antes da correção da casca não tinha registro guardado e foi refeita como prova de regra desligada na correção dos menores (abaixo) |
| I2 modo de atualizar sem teste de banco | Teste de banco `revisions_and_price_copies_follow_the_edition_and_locks_hold`: edição com SRV-1 em m² a 0,50 e SRV-2 em m; recusa preço da origem, preço diferente do da edição, procedência manual, sem edição e de outra edição; serviço em outra unidade com o preço da edição (com procedência de catálogo e manual); serviço fora da edição com outro preço e com procedência da edição; aceita a cópia correta e confere o preço de referência gravado. Aplicação: SRV-40 em outra unidade na edição de abril mantém 5,00 e a procedência manual | Regras desligadas abaixo (cinco variantes do ramo e uma da aplicação) |
| I3 revisão aprovada sem teste isolado | Teste de banco com reserva vigente, a revisão passa a aprovada sem contrato e depois a em conferência vinculada: alterar cabeçalho, serviço e nível é recusado, a reserva não renova nem é criada de novo, e pode ser encerrada. Aplicação: os três estados (aprovada, em conferência vinculada, aprovada e vinculada) recusam a atualização com `revision_locked` e a reserva. Segunda camada nova no banco: a reserva só vale para revisão em conferência e sem contrato (0036, decisão 0018, R14) | Regras desligadas `db-planilha-so-em-conferencia-sem-contrato` e `db-reserva-so-de-revisao-editavel` |
| M1 e-mail de gestor | Regra única (decisão 0018, R12, pendente de confirmação, muda O16): e-mail só para o administrador com segundo fator e para a própria pessoa, na origem, nas atualizações, na lista de gestores e no aviso de edição. Testes de aplicação comparam outro gestor, quem só consulta, a própria pessoa e o administrador; o navegador confere que a tela de consulta não tem o e-mail de nenhum gestor | `app-email-de-gestor-regra-unica`; captura [consulta 1280](issue-020/local/correcao/capturas/budgets-revisoes-consulta-1280.png) |
| M2 motivos livres | Motivos e nome do índice só para quem edita e para o administrador na tela; no histórico, só para o administrador com segundo fator e para quem registrou (R13). Teste de aplicação e teste unitário do histórico | `app-motivo-livre-oculto` |
| M3 prévia não refeita | A tela, ao ter a confirmação recusada por `preview_changed` ou `version_conflict`, recarrega, pede a prévia de novo com a versão atual, desmarca as confirmações e explica (R15). Navegador: a etapa muda por outro ato do mesmo gestor depois da prévia; a confirmação é recusada, a prévia refeita aparece, nada foi gravado, e a segunda confirmação grava | Captura [prévia refeita](issue-020/local/correcao/capturas/budgets-revisoes-previa-refeita-1280.png), aberta e conferida |
| M4 sem guarda de tamanho | Teste `budget_command_response_and_future_sizes_stay_under_the_ceiling`: medidos em depuração comando 360 B, resposta 1.984 B, futuro de `budgets_execute` 9.864 B; tetos 512, 3.072 e 16.384 B | [application.log](issue-020/local/correcao/gates/application.log) |
| M5 índice sem conferir o resto | O caso por índice confere os outros nove serviços e o total exato (mais 5,00) | Teste de aplicação |
| M6 vinculada em conferência travava a variação | Índice único e busca de "em preparação" ignoram a revisão vinculada a contrato (0036). Banco: com a revisão 2 em conferência, a 3 é recusada; vinculada, a 3 é criada | `db-vinculada-nao-conta-como-em-preparo` |
| M7 texto da validação | Linhas do critério 1, das provas `app-*` e de `browser.rs` corrigidas acima; as provas de aplicação foram refeitas sobre o arquivo final | Pasta [correcao/regra-desligada](issue-020/local/correcao/regra-desligada/) |
| M8 documentos | Teste de aplicação: um PDF fictício anexado no escopo do orçamento antes da revisão 2 continua listado, com a mesma versão, o mesmo SHA-256 e o mesmo escopo depois de criá-la; nenhum documento fica no escopo das revisões | Teste de aplicação |

### Achados da correção 019

| Achado | O que foi feito | Prova |
|---|---|---|
| N1 credencial da fila | Não corrigido em código: a API e o serviço de tarefas usam a mesma credencial do papel de execução, e separar exige um papel de banco e uma credencial novos na hospedagem. Limite repetido aqui: com essa credencial, é possível listar a fila de todas as empresas e agir em nome do autor de cada lote; as conferências do banco protegem contra defeito da aplicação, não contra o uso indevido da credencial. Registrado como pendente na decisão 0018 | Não se aplica |
| N2 guarda de 30 dias | O lote aberto encerrado pelo prazo perde o nome do arquivo e o da aba no encerramento; o decidido perde também o nome da aba; falha na manutenção vira aviso e a leitura da fila segue. Teste de banco com 29 dias (nada muda) e 31 dias (lote nunca lido encerrado sem nomes; decidido sem nomes) | `db-lote-encerrado-perde-nomes`, `db-lote-decidido-perde-nome-da-aba` |
| N3 ramo de duplicado sem teste | Ponto de corrida só de teste faz a consulta não ver o lote já gravado; a inclusão esbarra no índice, volta ao ponto de salvamento e abre o mesmo lote | `app-corrida-duplo-envio` (sem voltar ao ponto de salvamento, o teste falha) |
| N4 resumo forjável | O resumo do lote importado mostrado na tela vem do registro de auditoria da importação, na versão que ela produziu; um resumo forjado no lote não aparece (teste de aplicação) | Sem prova de regra desligada: a leitura antiga foi removida |
| N5 relatório da prévia | Teste HTTP: sem sessão 401, parâmetro desconhecido 400, outra empresa e lote inexistente com a mesma resposta 404, cabeçalhos de anexo isolado. Aplicação: `=1+1` e `@SOMA(A1)` saem com apóstrofo. O download entra no histórico ("Relatório da prévia da importação baixado", com os resumos SHA-256, sem o conteúdo) e tem limite de taxa próprio | [http.log](issue-020/local/correcao/gates/http.log) |
| N6 reserva de revisão fora de conferência | Recusada no gatilho (0036) | Ver I3 |

### Navegador quebrado sem ser visto (issues 13 a 20)

`rendered_page_hydrates_and_recovers_with_keyboard` estava vermelho desde `8ddcf5d` (issue 13) e ninguém viu, porque as validações das issues 13 a 19 não rodaram `browser.rs` nem o passo de navegador completo: listaram só alguns arquivos e escreveram "todos aprovados" ou "todos passaram" para os listados (`ISSUE-013.md:38`, `ISSUE-014.md:38`, `ISSUE-015.md:79`, `ISSUE-016.md:92`, `ISSUE-017.md:72`, `ISSUE-018.md:90`, `ISSUE-019.md:102` e `:143`). A validação da issue 20 rodou o arquivo, viu a falha e a registrou sem a causa. A issue 12 o rodou e o teve aprovado ([e2e-browser.log](issue-012/local/e2e-browser.log), linha 15); as issues 3 a 7 também. Não há registro de execução da CI depois da issue 7. A partir desta correção, o gate de navegador é o pacote inteiro, com o comando da CI.

### Regras desligadas

Em [correcao/regra-desligada](issue-020/local/correcao/regra-desligada/), cada registro tem o trecho trocado, o SHA-256 do arquivo de teste usado (o final, em [testes-sha256-final.txt](issue-020/local/correcao/regra-desligada/testes-sha256-final.txt)) e a confirmação de que o arquivo foi restaurado. Em todos, algum teste falhou: banco, cópia com preços atualizados recebe o preço da edição, mesma unidade, procedência, preço igual ao da edição, sem preço novo mantém o preço, planilha só em conferência e sem contrato, reserva só de revisão editável, vinculada não conta como em preparação, lote encerrado perde os nomes, lote decidido perde o nome da aba; aplicação, as oito provas anteriores refeitas (acúmulo, catálogo, prévia da nova revisão, prévia de preços, todos, uma em preparação, versão antiga; a do autor oculto virou a da regra única de e-mail), motivo livre oculto, unidade diferente mantém o preço (a recusa vem também do banco) e corrida do duplo envio.

### Gates

Ver [correcao/gates/resumo.txt](issue-020/local/correcao/gates/resumo.txt).

| Gate | Resultado |
|---|---|
| `cargo fmt --check`, `cargo xtask check`, clippy SSR e WASM | rc=0 |
| Testes nativos | 406 passaram, 0 falharam, 263 ignorados |
| Persistência (`--ignored`) | 96 passaram |
| Aplicação (`--ignored --test-threads=1`) | 122 passaram |
| Migração do banco de desenvolvimento | rc=0; 0036 aplicada uma vez |
| HTTP | 21 passaram (limpeza prévia de `canteiro_auth.rate_limits`) |
| `cargo xtask build` e `cargo xtask budget` | rc=0; WASM 916.725 de 1.048.576 B em Brotli, JS 9.275, CSS 16.239 |
| Navegador, pacote inteiro como na CI | 17 arquivos ([lista](issue-020/local/correcao/gates/e2e-arquivos.txt)), 23 testes, todos aprovados: access 1, auth 1, browser 2, budgets 3, calculations 2, catalogs 1, compositions 1, documents 1, forms 3, history 1, inbox 1, organizations 1, parties 1, portfolio 1, projects 1, prototype 1, technical 1 |
| `cargo deny --locked check` | rc=1 só pelos avisos conhecidos: serde_json (três), url (um), chrono e chrono-tz sem manutenção |

### Não verificado

- A execução real da CI no GitHub; o passo foi simulado localmente com PostgreSQL 16.15 (a CI usa 17.7).
- N1 (papel de banco próprio para o serviço de tarefas) e a confirmação de R12 a R15 pelo responsável pelo produto.
- Prova de regra desligada para N4 e para a máscara do histórico de M2 (coberta por teste unitário).

## Correção dos menores da revisão 020-fix

Objeto testado: ramo `claude/charming-curie-n1nhbt` a partir do commit `650445e` ([base-commit.txt](issue-020/local/correcao-menores/gates/base-commit.txt)), com as mudanças desta correção ainda não commitadas no momento dos gates; o commit que as registra é o seguinte a `650445e`. Evidências em [correcao-menores](issue-020/local/correcao-menores/).

| Menor | O que foi feito | Prova |
|---|---|---|
| M1 prova do link de pular sem registro | Refeita como regra desligada, com registro guardado: a casca deixa de impedir a navegação do roteador e de levar o foco (`event.prevent_default()` e `main.focus()` trocados por nada), o arquivo foi restaurado em seguida | [e2e-link-de-pular-com-wasm.log](issue-020/local/correcao-menores/regra-desligada/e2e-link-de-pular-com-wasm.log): `browser.rs` falha em "com WebAssembly, o link de pular não levou o foco"; SHA-256 do teste final `8d7b493e997ae460e906dbdf1e25bb2bcf9dc2ad5109afd442cd1f7b0a9670fb` |
| M2 link de pular sem WebAssembly não exercitado | `browser.rs` agora, na página sem WebAssembly, confere que o primeiro Tab chega a "Pular para o conteúdo" e que Enter leva o foco a `#conteudo`, antes da hidratação; as duas falhas têm mensagens distintas ("sem WebAssembly" e "com WebAssembly") | [e2e-link-de-pular-sem-wasm.log](issue-020/local/correcao-menores/regra-desligada/e2e-link-de-pular-sem-wasm.log): com o destino do link trocado para `#outro`, falha em "sem WebAssembly, o link de pular não levou o foco"; mesmo SHA-256 do teste final |
| M3 lotes encerrados antes da 0036 com nome | Migração nova `0037_budget_sheet_expired_names.sql` apaga o nome do arquivo, os títulos e a aba dos lotes que a 0034 encerrou pelo prazo sem expurgo (`failed`, `expired`, `name_purged` falso) e marca `name_purged`. A 0034 e a 0036 não mudam. Teste de banco `expired_names_migration_purges_batches_closed_before_0036` grava um lote nesse estado e executa o texto da migração | [db-0037-expurgo-de-lotes-vencidos.log](issue-020/local/correcao-menores/regra-desligada/db-0037-expurgo-de-lotes-vencidos.log): com `WHERE false` o teste falha mantendo o nome; SHA-256 do teste `44b41954c47652e3a1e16e4e5eae499a41496091b7dd69563ac713c030af5dda`. SHA-256 das migrações em [migracoes-sha256.txt](issue-020/local/correcao-menores/gates/migracoes-sha256.txt); banco de desenvolvimento migrado uma vez ([dev-migrate.log](issue-020/local/correcao-menores/gates/dev-migrate.log)) |
| M4 driver e navegador herdavam a conexão de superusuário | O chromedriver, o Chrome e a consulta de versão nascem sem `CANTEIRO_E2E_ADMIN_DATABASE_URL` (`env_remove` em `browser.rs` e em `support/mod.rs`); depois de abrir o navegador, o teste lê em `/proc` o ambiente de cada processo dos grupos do servidor e do driver (em `browser.rs` e em `support/mod.rs`, usado pelos demais arquivos) e falha se a variável aparecer. `docs/desenvolvimento.md` diz que a variável nunca chega ao servidor, ao driver nem ao navegador | [e2e-driver-sem-conexao-de-superusuario.log](issue-020/local/correcao-menores/regra-desligada/e2e-driver-sem-conexao-de-superusuario.log): sem o `env_remove` do driver, falha em "O processo ... recebeu a conexão de superusuário dos ensaios"; mesmo SHA-256 do teste final |

### Gates

Ver [correcao-menores/gates/resumo.txt](issue-020/local/correcao-menores/gates/resumo.txt).

| Gate | Resultado |
|---|---|
| `cargo fmt --check`, `cargo xtask check`, clippy SSR e WASM | rc=0 |
| Testes nativos | 406 passaram, 0 falharam, 264 ignorados |
| Persistência (`--ignored`) | 97 passaram |
| Aplicação (`--ignored --test-threads=1`) | 122 passaram |
| Migração do banco de desenvolvimento | rc=0; 0037 aplicada uma vez |
| HTTP | 21 passaram |
| `cargo xtask build` e `cargo xtask budget` | rc=0; WASM 916.725 de 1.048.576 B em Brotli, JS 9.275, CSS 16.239 |
| Navegador, pacote inteiro como na CI | 17 arquivos ([lista](issue-020/local/correcao-menores/gates/e2e-arquivos.txt)), 23 testes, todos aprovados: access 1, auth 1, browser 2, budgets 3, calculations 2, catalogs 1, compositions 1, documents 1, forms 3, history 1, inbox 1, organizations 1, parties 1, portfolio 1, projects 1, prototype 1, technical 1 |
| `cargo deny --locked check` | rc=1 só pelos avisos conhecidos: serde_json (três), url (um), chrono e chrono-tz sem manutenção |

### Não verificado

- A execução real da CI no GitHub; o passo foi simulado localmente com o mesmo comando e as mesmas variáveis, com PostgreSQL 16.15 (a CI usa 17.7).
- A leitura de `/proc` cobre os processos dos grupos do servidor e do driver no Linux; em outro sistema a verificação não roda.
