# Validação da issue #19

## Objeto

Importação e exportação da planilha orçamentária em CSV e XLSX:
- formato versionado `C360-ORCAMENTO-1`, mapeamento de colunas e convenção numérica;
- envio para a fila, leitura segura sem executar fórmulas, prévia de diferenças e relatório de rejeições por célula;
- exclusão explícita de linhas, confirmação única e atômica do lote identificado;
- exportação reconciliável com versão, filtro, total, data de emissão e resumo dos dados.

Inclui:
- o crate `canteiro-spreadsheet` (leitura de XLSX e CSV com limites, escrita de XLSX e CSV);
- a migração `0033_budget_sheet_files.sql` e os GRANTs em `migration.rs`;
- a persistência `canteiro_persistence::budget_sheets` e a fila `BudgetSheetJobs`;
- o formato `organizations/budget_sheet_format.rs` e o serviço `organizations/budgets/sheet_files.rs`;
- o leitor da fila no serviço de tarefas (`crates/jobs`);
- as rotas `/api/orcamentos/planilha/comando` e `/api/orcamentos/planilha/exportar`;
- a seção "Exportar e importar planilha" da tela `/orcamentos`, os rótulos do histórico e `style/budgets.css`.

Origem das regras: ORC27 (SIC-016, p. 5, figura da planilha), conforme a matriz, só como a existência de "Importar do Excel". Formato, campos, validações, limites, fila e mensagens são decisões do produto em [0017](../decisoes/0017-planilhas-orcamentarias.md), pendentes de confirmação. UX07 é decisão do produto. O guia é [orçamentos](../orcamentos.md), seção "Exportar e importar planilha".

Base: `9db8cd5` (correção da revisão 018), registrada em [base-commit.txt](issue-019/local/gates/base-commit.txt). O objeto testado é a árvore de trabalho sobre essa base, integrada no commit seguinte do ramo `claude/charming-curie-n1nhbt`. Os números abaixo vêm da rodada final de gates sobre essa árvore, registrada em [resumo.txt](issue-019/local/gates/resumo.txt).

## Critérios de aceite

| Critério | Onde é verificado |
|---|---|
| `1.234,56` com a convenção brasileira preserva `1234.56` | Formato `brazilian_text_keeps_the_exact_value_and_point_convention_refuses_it`: o texto vira `1234.56`, o total da linha é truncado (413,57), e a convenção com ponto rejeita a mesma célula. Aplicação `budget_sheet_import_is_previewed_atomic_and_resent_without_duplicates`: o serviço gravado tem quantidade `1234.56` e total `2901.21` (1234,56 × 2,35 truncado). Navegador `budget_sheet_files_work_in_the_browser`: a planilha mostra 1.234,56 e o total R$ 2.931,21 |
| Linha inválida impede a confirmação integral e mostra célula e causa, sem gravar parte | Formato `invalid_unit_names_the_cell_and_children_of_rejected_lines_are_rejected`: 999 serviços válidos e um com a unidade `mt` dão `E1003 (Unidade): a unidade "mt" não está cadastrada`; filhos de linha rejeitada também são rejeitados. Aplicação, mesmo teste: a confirmação recebe `import_rejected_rows` ("Nenhuma linha foi importada"), e a revisão continua com 0 serviços; depois da exclusão explícita da linha 1003, a prévia antiga recebe `import_preview_changed` e a nova importa 999 serviços de uma vez, com uma só operação e um só registro de auditoria. Navegador: a prévia mostra "Linha 6 (item 1.1.3): E6 (Unidade)…", Importar fica desabilitado com o motivo, e a importação só acontece depois de "Excluir as linhas rejeitadas" (capturas `importacao-rejeitada` e `importacao-pronta`) |
| Fórmula externa, macro e conteúdo executável não são executados | Crate `cells_keep_the_exact_text_and_formulas_are_never_evaluated` e `macros_password_and_hostile_archives_are_refused` (macro, `vbaProject`, contêiner com senha, bomba de compressão de 50 MB, caminho com `..`, DOCTYPE com entidade externa numa pasta completa, ZIP com lixo, linhas e colunas demais). Aplicação `budget_sheet_files_never_run_formulas_or_macros`: `.xlsm`, `.xls` e executável recusados no envio; macro dentro de `.xlsx` recusada na leitura com o motivo; fórmula com vínculo externo rejeita a linha (`G5 … outro arquivo`); fórmula interna usa o valor guardado (6) com aviso; texto `=HYPERLINK(…)` fica literal; a exportação CSV o neutraliza com apóstrofo e o XLSX exportado não tem nenhuma fórmula |
| Exportar e reimportar conserva hierarquia, unidades, quantidades, preços e totais em 10.000 serviços | Unidade `ten_thousand_services_round_trip_in_xlsx_and_csv` (XLSX, CSV brasileiro e CSV com ponto; mesma revisão tudo sem mudança; revisão vazia tudo incluído, campo a campo, e a mesma soma). Aplicação `ten_thousand_services_exported_and_reimported_keep_hierarchy_values_and_totals`, no banco: 10.000 serviços em 5 grupos, 100 etapas e 200 subetapas importados; exportados e reenviados na mesma revisão dão 0 inclusões, 0 alterações, 0 rejeições e 10.305 sem mudança nos três formatos; o XLSX importado noutra variação reproduz linha a linha tipo, número, profundidade, código, título, unidade, quantidade, preço e total, e o mesmo total da revisão. Conferência independente em [xlsx](issue-019/local/xlsx/): o XLSX da amostra de 10.000 serviços, aberto pelo openpyxl e convertido pelo LibreOffice, coincide célula a célula com o CSV com ponto (0 diferenças; os 910 textos que começam com `=` só diferem pelo apóstrofo do CSV), sem nenhuma fórmula |

Experiência exigida:
- **A prévia mostra inclusões, alterações e rejeições; importar é decisão única sobre lote identificado:** contagens por tipo, linhas rejeitadas primeiro, alterações com campo, antes e depois ("Preço unitário: 3,35 → 99,99"), lote identificado pelo nome e pelo SHA-256, e um botão Importar lote que leva a versão e o resumo da prévia vistos.
- **UX07, campos reconhecidos, linhas válidas, rejeições e efeito esperado:** "Campos reconhecidos e colunas do arquivo", contagens de linhas lidas e válidas, rejeições e o efeito ("Ao importar, de uma vez: … Total da revisão: R$ 0,00 para R$ 2.931,21").
- **Corrigir e reenviar não duplica:** aplicação, o mesmo arquivo com lote aberto devolve o mesmo lote; reenviar o arquivo corrigido inclui só a linha que faltava (1 inclusão e 1.001 sem mudança); a terceira vez não tem nada a importar.
- **Acompanhar depois de sair da tela:** navegador, a pessoa envia, sai para a lista, a fila lê, e ao voltar a prévia está pronta (captura `importacao-fila`). A tela acompanha sozinha a cada 2 s.
- **A exportação informa versão, filtro, total e data:** a tela diz revisão, versão, serviços, níveis, total e filtro; o arquivo traz também a data de emissão e o SHA-256 dos dados (captura `importacao-concluida`; `exported_metadata_carries_version_filter_total_and_issue_date`).

Regras rastreáveis:

| Regra | Verificação |
|---|---|
| ORC27 | Ver os critérios 2 e 3: 999 válidas e uma unidade inválida importam zero linhas até a correção ou a exclusão explícita, com número e motivo, sem executar fórmulas |
| UX07 | Ver "Experiência exigida" |
| ORC26 (relacionada, issue 8) | A exportação confere o acesso a cada pedido e não gera endereço reaproveitável: vínculo só no contrato e outra empresa recebem `budget_unavailable` (aplicação) e o mesmo 404 de inexistente (HTTP). O cenário com orçamentista externo vencido está na issue 70 |

## Testes negativos exigidos

| Cenário | Onde |
|---|---|
| Empresa errada | Aplicação: outra empresa recebe `budget_unavailable` ao agir sobre o lote e ao exportar. HTTP: exportação por outra empresa dá 404 com o mesmo corpo da revisão inexistente. Banco: outra empresa não lê nenhuma linha de lote |
| Acesso direto por identificador | Aplicação: o administrador abre o orçamento com o identificador do lote de outra pessoa e não vê o lote; quem só consulta recebe `budget_forbidden`. Banco: o lote não aparece para o administrador nem para outra pessoa da empresa por SQL direto, e o descarte de lote alheio não altera nenhuma linha |
| Versão antiga | Aplicação: uma alteração da planilha depois da prévia faz a confirmação receber `version_conflict`; mudar as linhas excluídas faz a prévia antiga receber `import_preview_changed` |
| Mesma chave com outro conteúdo | Aplicação: a mesma chave com o mesmo pedido devolve a resposta gravada (`replayed`); com outras linhas, `operation_key_reused` |
| Concorrência | Aplicação: duas confirmações da mesma prévia ao mesmo tempo, uma passa e a outra é recusada; 20 serviços e uma só operação de importação. Banco: um segundo leitor da fila não reserva o lote, e a leitura com a reserva de outro leitor não grava |
| Vínculo perdido | Aplicação: gestor inativado recebe `budget_forbidden` ao confirmar e deixa de ver o lote; reserva vencida dá `edit_lost`. Banco: sem vínculo, o lote some da leitura da própria pessoa; reserva vencida impede excluir linhas e ajustar o lote |
| CSRF e limites HTTP | HTTP `budget_sheet_files_over_http_need_csrf_limits_and_isolation`: envio sem CSRF 403 sem gravar; corpo acima do limite 413 com a explicação de 10 MiB; o endereço de arquivo recusa outro comando (400); sem sessão 401; formato desconhecido 400; a exportação sai como anexo com `no-store`, `nosniff` e CSP `sandbox` |
| SQL direto com o papel de execução | Banco `sheet_imports_hold_against_direct_sql`: lote na fila por quem só consulta, sem reserva, em nome de outra pessoa ou já pronto, recusados; mesmo arquivo aberto duas vezes (23505); a pessoa não marca pronto nem grava linhas, nem durante a leitura; não troca o arquivo nem apaga o lote; a fila não aplica nem troca a convenção; células não mudam; aplicar sem a operação de importação recusado; lote decidido não volta nem muda a data da decisão |

Revisão adversarial própria:
- **Segregação:** a importação é ato do gestor que detém a reserva; não há aprovação envolvida. Outro gestor, o administrador e quem só consulta não veem nem decidem o lote. A leitura na fila não aplica.
- **Dados pessoais:** o nome do arquivo enviado não vai para a auditoria (teste na aplicação); a exportação não traz quem emitiu; o histórico mostra rótulos legíveis, sem identificadores internos (teste na aplicação). As células lidas ficam guardadas como dados do orçamento, visíveis só para quem enviou.
- **Decimal exato:** nenhuma conversão por ponto flutuante; total da linha truncado em 2 casas pela regra da issue 18; mais de 15 dígitos significativos no XLSX e casas além da escala são rejeitados, nunca arredondados.
- **Achados corrigidos durante a revisão:** a leitura de 10.000 serviços passava do limite de 5 s por instrução por causa das regras de leitura da 0031 (P18 da decisão 0017); os testes do DOCTYPE e do lote decidido passavam mesmo sem a regra e foram reforçados (ver "Regras desligadas"); a mensagem de efeito repetia "R$"; a linha excluída aparecia sem item nem conteúdo; o total dos metadados do CSV brasileiro saía com ponto.

## Regras desligadas

Cada regra foi desligada sozinha no código guardado, o teste que a cobre foi rodado e o arquivo foi restaurado e conferido pelo SHA-256 ([regra-desligada](issue-019/local/regra-desligada/), um registro por regra com o trecho original, o trecho desligado, o comando e o resultado). A rodada final foi feita com os testes desta versão, depois do reforço de M08 e M11 e das asserções de auditoria e histórico; a rodada anterior está em `rodada-anterior/`. Resultado final: as 11 regras falham ao menos um teste e todos os arquivos foram restaurados iguais.

| Regra | Resultado |
|---|---|
| M01 Confirmar com linha rejeitada | falha |
| M02 Confirmar com prévia alterada | falha |
| M03 Confirmar com versão antiga | falha |
| M04 Aceitar fórmula com vínculo externo | falha |
| M05 Arredondar casas além da escala | falha |
| M06 CSV sem neutralizar fórmula | falha |
| M07 Ler bomba de compressão | falha |
| M08 Aceitar DOCTYPE | passou com o teste antigo (`rodada-anterior/M08-doctype-aceito-teste-fraco.log`: a pasta do teste era incompleta e falhava por outro motivo); com a pasta completa, falha |
| M09 Pessoa grava linhas do lote | falha |
| M10 Lote alheio visível | falha |
| M11 Lote decidido muda | passou com o teste antigo (`rodada-anterior/M11-decidido-muda-teste-fraco.log`: a volta para pronto era recusada por outra regra); com a mudança da data da decisão, falha |

## Desempenho

Aplicação, perfil de depuração: envio, leitura na fila, prévia e aplicação de 10.000 serviços levaram cerca de 40 s no total, todos os passos dentro dos limites de transação do produto (5 s por instrução e 15 s por transação). A meta de 5 s do plano para a aplicação, em compilação otimizada, não foi medida separadamente.

## Gates

Rodada final sobre a árvore integrada ([gates](issue-019/local/gates/), um registro por etapa):

| Etapa | Resultado |
|---|---|
| `cargo fmt --check`, `cargo xtask check` | rc=0 |
| Clippy SSR e WASM, com avisos como erro | rc=0 |
| Testes nativos | 386 passaram, 0 falharam, 251 ignorados (os de banco, rodados nas etapas seguintes) |
| Persistência, banco descartável | 91 passaram, 0 falharam |
| Aplicação, banco descartável | 116 passaram, 0 falharam |
| Migração do banco de desenvolvimento | rc=0; a 0033 foi aplicada antes da rodada, sem edição posterior (SHA-256 em `migracoes-sha256.txt`) |
| HTTP | 21 passaram, 0 falharam |
| Navegador | orçamentos 2 (inclui `budget_sheet_files_work_in_the_browser`), composições, catálogos, histórico, pendências, técnico, organizações e projetos 1 cada; todos passaram |
| Orçamento de tamanho | WASM 906.759 de 1.048.576 B em Brotli; JS 9.272 de 81.920 B; CSS 16.123 de 61.440 B |
| `cargo deny` | rc=1 só pelos avisos conhecidos: serde_json (três), url (um), chrono e chrono-tz sem manutenção |

Capturas em [capturas](issue-019/local/capturas/), em 360 e 1280 px: `fila` (lote na fila, a pessoa pode sair), `rejeitada` (célula e causa, Importar desabilitado com o motivo), `pronta` (efeito depois da exclusão explícita) e `concluida` (planilha importada e exportação com versão, filtro, total e formato). Foram abertas e conferidas; em 360 px a tabela da prévia rola na horizontal, com as contagens e o efeito acima dela. O registro `budget-sheet-files.json` traz os textos verificados pelo teste.

## Não verificado

- Compilação otimizada do tempo de aplicação de 10.000 serviços (ver "Desempenho").
- Arquivos reais de clientes e arquivos exportados pelo SICOP: o formato aceito é o do produto, sem promessa de compatibilidade universal (ORC27).
- Leitores de tela reais; a verificação é por teclado, rótulos e nomes acessíveis no navegador automatizado.
- O seletor de arquivo do navegador aparece no idioma do Chrome de teste ("Choose File"); o texto vem do navegador, não do produto.

## Correção da revisão 019

Objeto testado: a árvore de trabalho sobre `1445375` com a migração `0034_budget_sheet_review.sql` e as correções abaixo; o commit da correção registra a versão. O texto acima continua como registro da entrega original. Pontos que ele afirmava a mais (revisão 019, M7): "a leitura com a reserva de outro leitor não grava" era conferido pela consulta da persistência, não pelo banco (corrigido por P19); "as células lidas ficam guardadas, visíveis só para quem enviou" não valia por SQL direto e não tinha prazo (corrigido por P19 e P20); a mensagem "10 MiB, inclusive descompactado" era falsa (corrigida); o tempo por passo não foi medido.

Provas "antes" em [correcao/antes](issue-019/local/correcao/antes/): cada arquivo de teste usado está copiado ao lado do resultado, com o SHA-256 em `arquivos.sha256`, e foi rodado sobre `1445375` sem a correção.

| Achado | O que foi feito | Teste e prova antes |
|---|---|---|
| B1 expoente extremo | número só no formato `[+-]dígitos[.dígitos][E±1 a 3 dígitos]` na leitura; expoente lido em 64 bits, acima de 40 rejeita a célula | `hostile_exponents_and_long_mantissas_are_refused_without_panic` (unidade) e `stored_hostile_numbers_reach_preview_exclude_and_confirm_without_panic` (célula guardada pela prévia, Excluir e Confirmar); antes: pânico "attempt to negate with overflow" nos dois |
| I1 amplificação | limites de textos compartilhados (1.000.000) e de texto nas células (16 MiB, contado antes de copiar); lista de excluídas com teto de 800; mensagem corrigida | `shared_strings_cannot_multiply_the_file_in_memory` em processo próprio: pico de memória 13 MiB, limite do teste 160 MiB; antes: leitura aceita |
| I2 Total | Total lido sem escala nem limite de dígitos, só aviso | `informative_total_with_many_digits_only_warns`; antes: linha rejeitada |
| I3 guarda | P20 | `sheet_import_retention_holds_in_the_database` (função nova; não existe antes) |
| I4 fila sem autor | P19 | `sheet_queue_acts_only_for_the_author_with_its_own_lease`; antes: 15 regras não valeram (sem autor lia, reservava, gravava e marcava pronto; SHA-256 de outro arquivo aceito) |
| M1 valor recusado pelo banco | leitor confere linhas crescentes, faixa e nome da aba; gravação recusada vira recusa do lote | `row_numbers_and_sheet_name_outside_the_format_refuse_the_file` (antes: linha repetida aceita) e `Saved::Refused` no teste de guarda |
| M2 vínculo externo | P22 | `external_links_by_defined_name_part_or_dde_are_recognized` (antes: `SOMA(HIDDEN_RANGE)` tratado como vínculo) e `budget_sheet_files_never_run_formulas_or_macros` |
| M3 `#` depois do cabeçalho | linhas são dados | `hash_codes_after_the_header_are_data_rows`, `hash_rows_after_the_header_are_kept_by_the_reader`; antes: linhas sumiam |
| M4 reserva de 15 dígitos | lida nas duas convenções | ida e volta XLSX com ponto decimal; antes: rejeitada |
| M5 duplo envio | volta ao ponto de salvamento e devolve o lote aberto | `double_upload_of_the_same_file_opens_the_same_lot` passa antes e depois: os envios já se enfileiram pela trava da reserva de edição; a correção cobre o caso se a trava mudar |
| M6 aplicação forjada | P25 | `applied_imports_and_revision_leases_hold_in_the_database`; antes: total forjado e operação reaproveitada aceitos |
| M8 conteúdo não revisável | P24, link "Baixar o relatório completo da prévia (CSV)" | `hidden_rows_are_warned_and_the_full_preview_report_is_downloadable` (aviso, relatório, recusa a consulta, administrador e outra empresa) e o navegador confere o link; API nova, sem versão antes |
| 018 M1 e-mail do gestor | autor mostrado como "Gestor do orçamento" a quem não é administrador completo | `review_018_manager_data_levels_origin_confirmation_and_variation_race` com ato do gestor inativado; antes: e-mail visível |
| 018 M2 reserva por SQL | P26 | `applied_imports_and_revision_leases_hold_in_the_database` e `sheet_changes_need_manager_grant_live_lease_and_a_new_version` (quem só consulta não reserva); antes: as três formas aceitas |
| 018 M3 prova do hash | variante refeita com a montagem antiga das linhas (fórmula e conversão em texto) e o prefixo `v3` mantido | [aplicacao-antes-m3](issue-018/local/correcao/aplicacao-antes-m3/): o teste falha; arquivo restaurado igual |

Mudanças de expectativa em testes existentes, por regra nova e não para fazer passar: a fórmula `1+1` do teste do leitor com relação de vínculo externo passa a ser externa (P22); a fila que tenta aplicar recebe 23514 em vez de 42501 (a recusa vem da regra "só o lote pronto é aplicado", que agora é alcançada primeiro); quem só consulta não reserva mais a revisão (P26).

Regras desligadas uma por vez ([correcao/banco-antes](issue-019/local/correcao/banco-antes/), roteiro, variante, resultado e hash da migração restaurada): 17 variantes da 0034 e das políticas recriadas pela 0033; 16 falham. A que passa, "lote sem autor muda", é redundante: sem autor a política `own_import` já esconde o lote, e desligar a política (variante 01) faz o teste falhar.

Gates da correção ([correcao/gates](issue-019/local/correcao/gates/)): fmt, `xtask check`, clippy SSR e WASM rc=0; nativos 396 passaram, 0 falharam, 257 ignorados; persistência 94 passaram; aplicação 119 passaram; migração do banco de desenvolvimento rc=0 (0034 aplicada uma vez, sem edição posterior; SHA-256 em `migracoes-sha256.txt`); HTTP 21 passaram; navegador: orçamentos 2, composições, catálogos, histórico, pendências, técnico, organizações e projetos 1 cada, todos passaram; WASM 907.214 de 1.048.576 B em Brotli, JS 9.272, CSS 16.123; `cargo deny` rc=1 só pelos avisos conhecidos (serde_json, url, chrono e chrono-tz). Capturas em [correcao/capturas](issue-019/local/correcao/capturas/), abertas e conferidas em 360 e 1280 px: o link do relatório aparece acima da tabela da prévia.

Não verificado nesta correção: tempo por passo em compilação otimizada (M7 c); a rota HTTP do relatório só pelo link no navegador e pelo serviço, sem teste HTTP próprio; o aviso de colunas ocultas e de formatos só no teste do leitor e na aplicação, sem captura.
