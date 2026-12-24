# Validação da issue #16

## Objeto

Catálogos de custos e preços de referência: catálogo da empresa com origem e licença, edições por competência, local, regime e revisão, importação de arquivo com conferência por linha, revisão por outra pessoa antes de disponibilizar, consulta, comparação entre edições escolhidas, histórico de um código, conversões de unidade e retirada de novas escolhas. Inclui:
- a migração `0026_cost_catalogs.sql`;
- o domínio `canteiro_domain::catalog` (e as unidades mês, km, t·km e m³·km em `units`);
- os contratos `canteiro_contracts::catalogs`;
- a persistência `canteiro_persistence::catalogs`;
- o serviço de aplicação (`catalogs.rs` e a leitura do arquivo em `catalog_import.rs`);
- as rotas `/api/catalogos/contexto` e `/api/catalogos/comando`;
- a tela `/catalogos` e o link no menu.

Nenhuma regra vem do SICOP nem de norma; as decisões são do produto, em [0014](../decisoes/0014-catalogos-custos.md), pendentes de confirmação. Guia em [catálogos de custos](../catalogos-custos.md).

Base: `c48a7ad` (issue 15), em [base-commit.txt](issue-016/local/base-commit.txt). O objeto testado é a árvore de trabalho sobre essa base, integrada no commit seguinte do ramo `claude/charming-curie-n1nhbt`.

## Critérios de aceite

| Critério | Onde é verificado |
|---|---|
| Preço 2021 aparece como 2021 e não como preço atual | Domínio `price_2021_is_outdated_and_never_current` e `competence_is_month_and_year_shown_as_such`. Aplicação `catalog_2021_price_stays_2021_and_two_editions_are_chosen_explicitly`: a edição 03/2021 mostra "Preço de referência de 03/2021", marcada como desatualizada, e mantém o preço de 2021 depois que a de 2026 é disponibilizada. Navegador: a edição 03/2021 mostra o mês e o aviso, com o preço 0,85; a lista avisa que existe edição mais recente |
| Duas edições de uma base permanecem consultáveis e são escolhidas explicitamente | Aplicação, mesmo teste: as duas edições disponibilizadas são lidas pelo identificador, a comparação exige origem e destino e mostra incluídos, alterados e diferença; a edição retirada continua consultável. Banco `catalog_publication_needs_another_reviewer_is_all_at_once_and_then_frozen`: disponibilizada não muda e a retirada mantém a leitura. Navegador: comparação 03/2021 para 11/2026 escolhida nas duas listas |
| Insumo com unidade incompatível é rejeitado ou exige conversão registrada | Domínio `units_must_fit_the_category` e `conversion_makes_prices_comparable_only_when_registered`. Leitura do arquivo `unit_change_needs_registered_conversion_and_category_never_changes` e `rejects_zero_negative_scale_units_and_categories`. Aplicação `catalog_incompatible_unit_needs_a_conversion_and_failed_import_leaves_nothing_usable`: mão de obra em m² recusada; código que muda de kg para t fica com problema até a conversão; conversão registrada por quem revisa impede essa pessoa de disponibilizar. Banco `catalog_unit_and_category_changes_need_a_conversion_from_someone_else_and_expired_license_blocks`: unidade fora da categoria, mudança de unidade sem conversão e mudança de categoria recusadas também por SQL direto do papel de execução |
| Importação falha não deixa catálogo parcialmente utilizável | Aplicação, mesmo teste do critério 3: cabeçalho errado registra falha com zero linhas; importação com problemas não tem hash nem é consultável; nada aparece para quem consulta. Banco `catalog_rows_counts_and_hash_are_checked_by_the_database_and_nothing_partial_is_usable`: contagem e hash recalculados pelo banco; linha depois da conferência, hash informado e contagem que não confere são recusados; falha mantém o motivo também depois do descarte. Navegador: arquivo com preço zero, unidade errada e código repetido lista as linhas e não oferece disponibilizar |

Experiência exigida:
- **Origem, mês e local sempre visíveis:** cada edição e a linha de origem mostram fonte, competência, município ou UF, regime e revisão; a lista mostra a mais recente disponível. Navegador: `#ct-origin` com 11/2026 e SC.
- **Avisar base desatualizada sem impedir uso histórico:** o aviso aparece na lista e na edição; consulta, comparação e histórico continuam. Domínio e aplicação no critério 1.

Também verificado:
- **Segregação** (aplicação, critério 1 e comandos; banco, publicação): quem prepara não disponibiliza, nem com as duas permissões (`catalog_segregation`); quem enviou o arquivo ou registrou conversão usada também não; o administrador consulta, mas não disponibiliza sem a permissão; só o administrador concede, e o banco recusa outro autor.
- **Comandos** (`catalog_commands_check_company_identifier_version_key_race_and_lost_access`):
  - edição de outra empresa pelo identificador: `catalog_unavailable`, a mesma resposta de inexistente;
  - versão antiga: `version_conflict`;
  - a mesma chave com outro conteúdo: `operation_key_reused`; a repetição devolve o mesmo resultado;
  - contexto antigo: `context_changed`;
  - segunda importação ativa: `catalog_import_active`;
  - duas pessoas disponibilizando ao mesmo tempo: uma vence, a outra recebe conflito;
  - permissão retirada e vínculo encerrado: nada é gravado.
- **Banco, corrida entre duas transações** (`catalog_same_publication_or_revision_in_two_transactions_is_recorded_once`): mesma disponibilização e mesma revisão em duas conexões, gravadas uma vez.
- **HTTP** (`catalogs_http_reads_need_a_session_and_commands_need_origin_csrf_and_key`): sem sessão 401; leituras repetidas não mudam versão; edição de outra empresa e inexistente com a mesma resposta 404; identificador malformado e parâmetro desconhecido 400; comando sem CSRF 403, sem chave 400, com campo desconhecido 400, com corpo acima do limite 413; repetição com a mesma chave devolve `replayed`; quem enviou o arquivo recebe 403 ao tentar disponibilizar; comando de outra empresa sobre a edição recebe 404 igual ao inexistente.
- **Navegador** (`cost_catalogs_work_in_the_browser`): arquivo com problemas, descarte com motivo, arquivo corrigido, conflito quando a importação muda com a tela aberta (a tela recarrega, mostra o conteúdo novo e desfaz a marcação de conferido), disponibilização por outra pessoa, edição de 2021, comparação; nas capturas, sem rolagem horizontal, campos com rótulo e sem identificadores repetidos.

## Provas de falha antes

Cada regra crítica foi desfeita temporariamente e o teste correspondente executado; o arquivo foi restaurado depois. Registro completo em [mutacoes.log](issue-016/local/mutacoes.log). Todas falharam como esperado:

| Mutação | Teste que falhou |
|---|---|
| D1: banco deixa quem preparou ou enviou disponibilizar | Banco, publicação |
| D2: banco deixa trocar contagem ou hash da edição disponibilizada junto com a retirada | Banco, publicação (na primeira rodada passou; o teste foi reforçado com esse caso e a segunda rodada falhou como esperado) |
| D3: banco aceita hash informado sem recalcular | Banco, contagens e hash |
| D4: banco aceita contagem que não confere | Banco, contagens e hash |
| D5: banco aceita mudança de unidade sem conversão | Banco, unidades |
| D6: banco deixa quem registrou a conversão disponibilizar | Banco, unidades |
| D7: banco aceita licença vencida | Banco, unidades e licença |
| D8: banco deixa quem não é administrador conceder | Banco, permissões |
| D9: sem unicidade da revisão | Banco, corrida entre duas transações |
| D10: CHECK anterior, que não deixava o motivo da falha no descarte | Banco, contagens e hash |
| A1: aplicação sem a própria verificação de revisão independente | Aplicação, critério 1 (o banco ainda recusa, mas com outra mensagem) |
| A2: leitura do arquivo sem exigir conversão para unidade nova | Teste da leitura do arquivo |

## Método

Execução local com dados fictícios (pessoas `@example.invalid`, municípios fictícios da tabela de referência de desenvolvimento). Banco PostgreSQL 16.15 local; a CI usa 17.7. Chrome for Testing e ChromeDriver da mesma versão. Antes da execução HTTP e de cada teste de navegador, a tabela `canteiro_auth.rate_limits` do banco de desenvolvimento foi limpa (registrado no início de cada log).

A migração 0026 foi editada depois de aplicada no banco de desenvolvimento e antes do commit: a restrição `(status = 'failed') = (failure IS NOT NULL)` impedia descartar uma importação falha. Passou a `status <> 'failed' OR failure IS NOT NULL` e `failure IS NULL OR status IN ('failed','discarded')`. No banco de desenvolvimento, as cinco tabelas, as funções e o gatilho da 0026, a lista de permissões ampliada e a linha 26 de `_sqlx_migrations` foram removidos como superusuário e a migração foi aplicada de novo ([registro](issue-016/local/dev-revert-0026.log)). Não havia dados de catálogo naquele banco.

Capturas abertas e conferidas, todas da execução final do roteiro:
- arquivo com problemas a 360 e 1280 px;
- conflito a 360 px;
- edição disponibilizada a 1280 px;
- comparação a 1280 px.

Na execução anterior ao último ajuste foram conferidas as mesmas telas; ali apareceram dois problemas corrigidos antes da execução final (ver revisão adversarial).

## Resultados locais comprovados

Todos do roteiro final ([resumo](issue-016/local/resumo.txt)), salvo a aplicação, que foi repetida depois de corrigir uma asserção de teste (ver abaixo).

| Verificação | Resultado observado |
|---|---|
| `cargo fmt --all --check`, `cargo xtask check` | Aprovados (72 issues, 192 regras; política sobre 1263 arquivos) |
| Clippy SSR com todos os alvos e WASM hidratado | Aprovados com `-D warnings` |
| Conjunto nativo | 328 aprovados, zero falhas, 215 ignorados (antes 310 e 205) |
| Persistência com PostgreSQL | 79 aprovados (5 novos), migrações 1 a 26 |
| Aplicação com PostgreSQL | 98 aprovados em 529,70 s, execução serial (3 novos) |
| Migração do banco de desenvolvimento | Aprovada |
| API HTTP | 18 aprovados em 291,40 s (1 novo) |
| Compilação otimizada e limites | WASM 810.710 de 1.048.576 bytes (antes 770.973); JS 9.264 de 81.920; CSS 14.727 de 61.440 |
| Navegador | Catálogos 38,76 s (novo); cadastros 23,02 s; pendências 60,61 s; obrigações técnicas 39,33 s; empresas 41,23 s; histórico 67,23 s; todos aprovados |
| `cargo deny --locked check` | Os mesmos avisos da issue 15, linha a linha; nada novo |

Na primeira execução do roteiro a aplicação deu 97 aprovados e 1 falha ([registro](issue-016/local/application-rodada1.log)): uma asserção do teste ainda procurava o texto antigo da mensagem de importação com problemas, alterado durante a conferência das capturas. A asserção foi corrigida (sem mudar requisito) e a suíte inteira da aplicação foi repetida: 98 aprovados. Depois, `cargo fmt` quebrou a linha dessa asserção; fmt, clippy SSR e os 3 testes de catálogo da aplicação foram executados de novo e aprovados.

Registros: [resumo](issue-016/local/resumo.txt), [nativo](issue-016/local/native.log), [persistência](issue-016/local/persistence.log), [aplicação](issue-016/local/application.log), [HTTP](issue-016/local/http.log), navegador ([catálogos](issue-016/local/e2e-catalogs.log), [cadastros](issue-016/local/e2e-parties.log), [pendências](issue-016/local/e2e-inbox.log), [técnica](issue-016/local/e2e-technical.log), [empresas](issue-016/local/e2e-organizations.log), [histórico](issue-016/local/e2e-history.log)), [compilação](issue-016/local/build.json), [limites](issue-016/local/budget.log), [dependências](issue-016/local/deny.log), [mutações](issue-016/local/mutacoes.log), [relatório da tela](issue-016/local/catalogs-interface.json).

Capturas:
- [arquivo com problemas 360 px](issue-016/local/catalogs-import-problems-360.png) e [1280 px](issue-016/local/catalogs-import-problems-1280.png);
- [conflito 360 px](issue-016/local/catalogs-conflict-360.png) e [1280 px](issue-016/local/catalogs-conflict-1280.png);
- [edição disponibilizada 360 px](issue-016/local/catalogs-edition-published-360.png) e [1280 px](issue-016/local/catalogs-edition-published-1280.png);
- [comparação 360 px](issue-016/local/catalogs-comparison-360.png) e [1280 px](issue-016/local/catalogs-comparison-1280.png).

## Revisão adversarial própria

| Achado | Prova antes | Correção | Reteste |
|---|---|---|---|
| Importação falha não podia ser descartada: a restrição da tabela exigia motivo de falha só na situação "falha" | Aplicação, critério 3, recebia `catalog_refused` | Restrição corrigida na 0026, reaplicada no banco de desenvolvimento | Banco (novo caso) e aplicação; mutação D10 |
| Edição disponibilizada aceitava troca de contagem ou hash no mesmo comando da retirada sem que o teste percebesse (a regra existia, mas o teste não a exercia) | Mutação D2 passou | Teste reforçado | Mutação D2 falhou como esperado |
| Permissões de catálogo eram serializadas com nome diferente do usado no banco e na tela | HTTP: concessão recusada com `invalid_input` | Nomes iguais aos do banco (`catalog_view`, `catalog_manage`, `catalog_review`) | HTTP e navegador |
| Depois de conflito a marcação "conferi" continuava valendo para o conteúdo novo | Navegador: caixa ainda marcada | Recarregar desfaz a marcação | Navegador |
| Importação com problemas mostrava prévia em que as linhas recusadas apareciam como excluídas | Captura a 1280 px | Prévia só para importação pronta | Navegador |
| Mensagem "Há 3 linhas com problema em 3" e "1 incluídos" | Capturas | Textos refeitos | Navegador e aplicação |
| Mensagem "1 itens sem problema" | HTTP | Singular e plural | HTTP |

Também revisado:
- **Segregação:** mesma pessoa com preparar e revisar; quem registrou conversão usada; administrador sem concessão. Delegação não se aplica: as permissões de catálogo são da empresa, concedidas só pelo administrador, sem delegação.
- **Instrução direta do papel de execução:** sem exclusão nem `TRUNCATE`; linhas só na conferência; contagens e hash recalculados; disponibilização inteira e uma vez; edição disponibilizada imutável; conversão imutável; permissões só pelo administrador; isolamento por empresa. Regras só da aplicação listadas na decisão 0014.
- **Dados pessoais:** quem só consulta não vê arquivos, importações nem autores; o histórico da empresa já restringe quem lê.
- **Já coberto nas tabelas acima:** empresa errada, versão antiga, chave repetida, corrida, vínculo perdido, CSRF e comunicação de erro.

## Limites que permanecem

- Revisão adversarial independente ainda não feita sobre este commit.
- A queda das permissões de preparar e revisar ao retomar vínculo suspenso reaproveita o mecanismo das permissões bancárias, mas não tem teste próprio de catálogo nesta etapa.
- O papel de execução define `canteiro.actor_id`; as conferências por autoria protegem contra erro da aplicação, não contra uso indevido da credencial.
- Planilha XLSX não é aceita (issue 19). Uso dos preços em orçamento fica para as issues 18 e 24.
- Mês corrente fixo no fuso de São Paulo.
- PostgreSQL 16.15 local, diferente do 17.7 da CI.
- Os avisos de `cargo deny` continuam pendentes de decisão própria.

## Correção da revisão independente 016

A revisão independente do commit `da35d51` apontou 2 bloqueantes, 5 importantes e 8 menores. Todos foram corrigidos na árvore sobre `e620704`, com a migração nova `0029_catalog_review.sql` (nenhuma migração anterior foi editada) e o registro na decisão [0014](../decisoes/0014-catalogos-custos.md), seção "Correção da revisão independente", itens R1 a R9, pendentes de confirmação. Registros em [pos-revisao](issue-016/local/pos-revisao/).

| Achado | Correção | Teste |
|---|---|---|
| B1 nova conferência deixava quem enviou o arquivo disponibilizar | A importação guarda `source_import_id` e `file_uploaded_by`; a nova conferência herda o autor do arquivo, que não muda. A aplicação e o gatilho recusam quem criou a edição, criou a importação, enviou o arquivo ou enviou o mesmo arquivo em outra importação da edição | Aplicação `catalog_review_fixes_keep_the_reviewer_independent_and_explain_each_refusal` (A envia, B registra a conversão e confere de novo, A recebe `catalog_segregation` com a explicação). Banco `catalog_review_fixes_hold_in_the_database_against_direct_sql`, por SQL direto com e sem origem declarada: 42501 |
| B2 código repetido consumia gigabytes | Mensagem cita até 3 linhas ("linhas 2, 3, 4 e outras 19.997"); cada mensagem até 300 caracteres e cada linha até 2.000; o banco recusa elemento acima de 500 ou conjunto acima de 4.000 (`catalog_problems_fit` no CHECK) | `repeated_code_messages_stay_small_with_twenty_thousand_lines` com 20.000 duplicatas; banco com mensagem de 501 caracteres e conjunto de 4.001 recusados (23514) |
| I1 importação e edição disponibilizadas não amarradas | Restrição adiada `catalog_editions_import_published`; descarte recusado para importação usada por edição disponibilizada; regra de unidade e categoria a partir das edições disponibilizadas | Banco: publicar a edição sem publicar a importação falha no fim da transação; descartar a importação disponibilizada recebe 42501 (texto corrigido na revisão 018: o código real é 42501, "Importação usada por edição disponibilizada não é descartada." na mesma transação da disponibilização e "Mudança de situação da importação não permitida." depois dela; os dois casos são conferidos pelo texto exato) |
| I2 origem e licença mudavam nas edições antigas; auditoria incompleta | A edição guarda origem e licença ao disponibilizar (`published_source_name`, `published_license_*`), congeladas; a tela lê da edição; `UpdateCatalog` audita antes e depois de todos os campos | Aplicação: troca de origem e prazo não muda a edição disponibilizada e a auditoria traz a origem antes e depois e o prazo de desatualização (os nove campos são gravados; o teste confere esses dois). Banco: alterar a fotografia da edição recebe 42501; para a origem guardada, a recusa vem antes do gatilho, porque o papel de execução nem tem permissão de alterar a coluna ("permission denied for table catalog_editions", conferido pelo texto exato; texto corrigido na revisão 018) |
| I3 fator mal formado | O fator passa pela mesma leitura de milhar do preço, com até 10 casas | `factor_rejects_misgrouped_thousands` ("1,000.5", "1.2.3,5", "10.00,5" recusados; "1.000,5" aceito); aplicação com "1,000.5" recusado |
| I4 importação pronta sem saída | Conflito de unidade ou categoria conferido também na disponibilização, com o código e o caminho ("Conferir o mesmo arquivo de novo" depois de registrar a conversão); nova conferência permitida para importação pronta em conflito | Aplicação: duas edições, a segunda recebe `catalog_unit_conflict` citando o código e consegue conferir de novo |
| I5 validação afirmava mais do que mostrava | Esta seção lista exatamente o que foi visto; SQL de reversão e checksum anexados; delegação explicada | Ver abaixo |
| M1 série sem o local | `same_series` inclui o local | `series_includes_the_locality_label` |
| M2 competência futura | Recusada na aplicação ("posterior ao mês corrente") e no gatilho | Aplicação e banco |
| M3 quem só consulta lia importações por SQL | Políticas `catalog_import_read` e `catalog_row_read`: importações e linhas fora de edição disponibilizada só para quem prepara ou revisa. Metadados da edição em preparação continuam legíveis a quem consulta, exceção registrada na 0014 | Banco, por SQL direto com quem só consulta |
| M4 mensagens com formatação de depuração e célula inteira | Célula entre aspas simples, sem caracteres de controle, cortada em 60 caracteres | `cells_in_messages_are_quoted_plainly_and_cut` |
| M5 hash na tela e jargão | Hash em detalhe recolhido "Identificação técnica do arquivo"; rótulos do histórico e mensagem da convenção com ponto refeitos | Navegador: relatório `hashText` falso |
| M6 arredondamento da conversão | `calculos.md` §3.0 e nota da linha convertida "arredondado a 6 casas" | Sem teste próprio: texto conferido no código; as capturas não têm linha convertida |
| M7 comparação cortada a 360 px | Leitura em cartões abaixo de 600 px | Navegador: relatório `cellsOut` vazio; captura conferida |
| M8 quem alterou o catálogo depois da edição | Recusado na aplicação e no gatilho quando o catálogo foi alterado depois da criação da edição. Revisão 018 (M3): a regra passou a ler o registro de alterações (0032), e nem data antiga informada nem alteração posterior de outra pessoa a contornam | Aplicação e banco (`catalog_review_fixes_keep_the_reviewer_independent_and_explain_each_refusal`, `catalog_review_fixes_hold_in_the_database_against_direct_sql`) |

**Delegação.** As permissões de catálogo vêm só de `organization_capabilities`, concedidas pelo administrador; `actor_has` lê só essa tabela, e nenhum mecanismo de delegação de acesso a obras (migrações 0021, 0022 e 0024) alimenta essas permissões. O comentário do teste de banco que falava em delegação foi corrigido.

### Provas de falha antes

Os testes novos foram escritos primeiro e executados contra o código anterior à correção (sem a 0029, com `migration.rs` e a lista de versões anteriores), depois restaurados:
- [antes-unit.log](issue-016/local/pos-revisao/antes-unit.log): 4 falhas (célula com `\u{a0}`, fator "1,000.5" aceito, capital e interior na mesma série, mensagem de 128.952 caracteres com pico de memória de 2.646.828 kB para 20.000 duplicatas); 6 aprovados;
- [antes-db.log](issue-016/local/pos-revisao/antes-db.log): disponibilização sem origem declarada aceita (esperado 42501);
- [antes-app.log](issue-016/local/pos-revisao/antes-app.log): fator "1,000.5" aceito como "1 t = 1,0005 kg";
- [antes-app-b1.log](issue-016/local/pos-revisao/antes-app-b1.log): variante temporária sem o bloco do I3, que mostra B1: sem impedimento de disponibilização para quem enviou o arquivo.

Cada teste para na primeira asserção que falha; as demais regras corrigidas não têm prova de falha individual. As asserções de navegador (`cellsOut`, `hashText`) não foram executadas antes da correção.

### Migração e base de desenvolvimento

A 0029 foi aplicada uma vez na base de desenvolvimento e não foi alterada depois ([dev-migrate.log](issue-016/local/pos-revisao/dev-migrate.log)). Para responder ao I5 sobre a reversão da 0026, [dev-sqlx-migrations.txt](issue-016/local/pos-revisao/dev-sqlx-migrations.txt) mostra as linhas 26 a 29 de `_sqlx_migrations`: o checksum da 26 é o SHA-384 do arquivo atual, o que prova que a 0026 reaplicada é a versão do repositório. O SQL usado na reversão está em [dev-revert-0026.sql](issue-016/local/pos-revisao/dev-revert-0026.sql), com os comandos (o registro anterior só trazia as respostas do psql).

### Resultados da rodada pós-revisão

Roteiro em [resumo.txt](issue-016/local/pos-revisao/resumo.txt), sobre a árvore de trabalho que vira o commit "fix: corrigir achados da revisão da issue 16":

| Gate | Resultado |
|---|---|
| fmt, `cargo xtask check`, clippy SSR e WASM com `-D warnings` | aprovados |
| testes nativos do workspace | 345 aprovados, 0 falhas, 230 ignorados |
| persistência com PostgreSQL real | 84 aprovados, migrações 1 a 29 |
| aplicação com PostgreSQL real | 106 aprovados em 641,55 s |
| migração da base de desenvolvimento, `cargo xtask build` | aprovados |
| HTTP | 19 aprovados |
| navegador | composições 47,68 s e histórico 64,87 s na primeira rodada; catálogos aprovado na terceira rodada (37,82 s), ver abaixo |
| orçamento | WASM 849.320 de 1.048.576 B (antes 849.557), JS 9.271, CSS 15.364 |
| `cargo deny` | rc=1 só nos avisos já conhecidos (chrono, chrono-tz, serde_json, url); bans, licenças e fontes aprovados |

Catálogos no navegador: a primeira rodada ([e2e-catalogs-rodada1.log](issue-016/local/pos-revisao/e2e-catalogs-rodada1.log)) falhou porque o teste ainda procurava o texto antigo "mais de uma vez" da mensagem de código repetido, trocado pelo B2. A asserção passou a conferir o texto novo completo, e a mensagem com duas linhas passou a dizer "linhas 3 e 4" em vez de "linhas 3, 4" (o teste unitário que conferia "linhas 2, 4" foi ajustado para "linhas 2 e 4"; nenhum requisito mudou). A segunda rodada usou por engano o servidor compilado antes da mudança ([registro](issue-016/local/pos-revisao/e2e-catalogs-rodada2-servidor-antigo.log)); depois de `cargo xtask build` a terceira passou. Depois dessa mudança foram repetidos os testes unitários de catálogo da aplicação (10 aprovados), fmt, `cargo xtask check`, clippy SSR e o orçamento; as suítes de aplicação, HTTP, composições e histórico não foram repetidas, porque a mudança só altera o texto de mensagens de linhas repetidas.

Capturas da terceira rodada, todas as oito abertas e conferidas: [arquivo com problemas 360](issue-016/local/pos-revisao/capturas/catalogs-import-problems-360.png) e [1280](issue-016/local/pos-revisao/capturas/catalogs-import-problems-1280.png) (célula entre aspas, "linhas 3 e 4", hash recolhido); [conflito 360](issue-016/local/pos-revisao/capturas/catalogs-conflict-360.png) e [1280](issue-016/local/pos-revisao/capturas/catalogs-conflict-1280.png) (comparação em cartões a 360); [edição disponibilizada 360](issue-016/local/pos-revisao/capturas/catalogs-edition-published-360.png) e [1280](issue-016/local/pos-revisao/capturas/catalogs-edition-published-1280.png); [comparação 360](issue-016/local/pos-revisao/capturas/catalogs-comparison-360.png) e [1280](issue-016/local/pos-revisao/capturas/catalogs-comparison-1280.png) (a 360 as colunas Depois e Diferença aparecem nos cartões). Observação sem correção nesta etapa: a 360 px a tabela de itens da edição quebra o código "CIM-001" em duas linhas, sem cortar informação.

A seção "Limites que permanecem" acima continua valendo, salvo o primeiro item: a revisão independente foi feita e esta seção responde a ela.
