# Validação da issue #18

## Objeto

Orçamentos, variações e estrutura de serviços:
- orçamento com responsável técnico, gestores, variações por obra e revisão temporal em conferência;
- planilha com grupo, etapa, subetapa, serviço, unidade, quantidade, preço e totais;
- reserva de edição e operações de copiar, recortar, colar, excluir, localizar e desfazer;
- cronograma orçamentário com início, prazo, períodos de 30 dias, calendário civil registrado, linearização e fechamento em 100%.

Inclui:
- a migração `0031_budgets.sql` e os GRANTs em `migration.rs`;
- o domínio `canteiro_domain::budget`;
- os contratos `canteiro_contracts::budgets`;
- a persistência `canteiro_persistence::budgets`;
- o serviço de aplicação `organizations/budgets.rs` e os rótulos do histórico em `history.rs`;
- as rotas `/api/orcamentos/contexto` e `/api/orcamentos/comando`;
- a tela `/orcamentos`, o link no menu e `style/budgets.css`.

Origem das regras: ORC02, ORC06, ORC11, ORC12, ORC13, ORC15 e ORC19 (SIC-001, SIC-012 e SIC-027), conforme a matriz. Papéis, prazos, limites e desempates são decisões do produto em [0016](../decisoes/0016-orcamentos.md), pendentes de confirmação. A política `C360-ORCAMENTO-1` está em [calculos.md](../regras/calculos.md), §3.2. O guia é [orçamentos](../orcamentos.md).

Base: `6b8316c` (correção da revisão 017), registrada em [base-commit.txt](issue-018/local/base-commit.txt). O objeto testado é a árvore de trabalho sobre essa base, integrada no commit seguinte do ramo `claude/charming-curie-n1nhbt`. Os números abaixo vêm da rodada final de gates sobre essa árvore, registrada em [resumo.txt](issue-018/local/resumo.txt).

## Critérios de aceite

| Critério | Onde é verificado |
|---|---|
| Etapas da mesma obra não viram variações artificiais; duas variações mantêm escopos distintos | Banco `budgets_creation_reading_and_variations_hold_against_direct_sql`: variação para obra vinculada aceita, mesma obra recusada (23505) e obra solta recusada (23514), também por SQL direto. Aplicação `budget_structure_totals_move_copy_delete_and_schedule_follow_the_acceptance`: segunda variação na mesma obra recebe `variation_same_work` com a orientação de usar grupos; as variações A e B têm planilhas e totais próprios; copiar de A para B registra a origem e recortar entre revisões é recusado |
| Total de grupos reconcilia com orçamento; calendário fecha 100% | Domínio `group_totals_reconcile_with_the_revision_total`, `line_total_truncates_to_cents_once` (3,333333 × 0,335 = R$ 1,11) e `closure_and_period_values_close_exactly`. Banco: total da linha diferente de `trunc(Q × PU, 2)` recusado (1,12 contra 1,11). Aplicação: total R$ 136,11 igual à soma dos grupos; mover etapa entre grupos mantém R$ 37,03, com o grupo A em R$ 0,00 e o B em R$ 37,03. Navegador: total R$ 26,11 e "Fecha 100%" depois de linearizar |
| Editar sem alocação ou permissão falha no servidor; expiração da alocação não perde rascunho | Banco `sheet_changes_need_manager_grant_live_lease_and_a_new_version`: sem reserva, reserva vencida, reserva de quem só consulta, gestor inativado, sem avanço de versão e versão + 2 recusados por SQL direto; a reserva vigente de outra pessoa não é tomada nem apagada. Aplicação `budget_access_company_version_replay_races_lease_and_manager_are_enforced`: sem reserva `edit_lost`, reserva vencida `edit_lost`, reserva de outra pessoa `edit_allocated`, não gestor `budget_forbidden`, gestor inativado `budget_forbidden` e reserva encerrada. HTTP `budgets_http_reads_need_a_session_and_commands_need_csrf_key_and_lease`: comando forjado sem reserva 403 (revisão 018: esse 403 vinha de quem não é gestor; o caso do gestor sem reserva está em "Correção da revisão 018"). Navegador: erro com o formulário preenchido (captura `erro-mantido`); a tela guarda os campos para qualquer erro, incluindo `edit_lost` (revisão 018: era inferência do código; o teste com reserva vencida está em "Correção da revisão 018") |
| Eliminar serviço usado exige tratamento explícito e não quebra referência | Aplicação: excluir sem confirmação devolve `delete_confirm_required` com a redução no total e nada muda; serviço com cópia em outro orçamento devolve `item_in_use`; confirmado, a cópia continua com o próprio valor e a origem fica marcada como excluída. Banco: exclusão física recusada (42501), código imutável e nível com conteúdo não removido. Cobertura parcial declarada em O11: hoje o único dependente é a cópia; medição, contrato e documentos definitivos ficam para as issues 23, 24, 32 e 70 |
| Linearizar três períodos dá 33,34%; 33,33%; 33,33%, e a ordem do banco não muda o desempate | Domínio `three_equal_periods_linearize_with_the_residual_on_the_first_in_any_input_order` (todas as permutações) e `linearization_weights_days_and_always_sums_one_hundred` (entrada invertida). Aplicação: 90 dias a partir de 01/01/2027 geram três períodos, último dia 31/03/2027, e linearizar grava `["33.34","33.33","33.33"]`; desfazer volta a zero e linearizar de novo dá o mesmo resultado. Navegador: células 33,34; 33,33; 33,33 (captura `edicao-cronograma`) |

Experiência exigida:
- **Planilha inicia em consulta:** quem só consulta não vê Editar e vê "Em consulta" (captura `consulta`).
- **Modo de edição evidente:** `#ob-allocation[data-editing]`, o texto "Você está editando", a reserva com horário e o botão Concluir edição.
- **Total e pendências sempre visíveis:** o resumo e a lista de pendências ficam acima da planilha em consulta e em edição, também em 360 px.

Regras rastreáveis:

| Regra | Verificação |
|---|---|
| ORC02 | A seleção de orçamento e revisão é guardada por pessoa. Aplicação: a aba antiga, ainda na revisão A, grava só em A, com a versão de A; a reserva de A não grava em B (`edit_lost`). A tela mostra empresa ativa, orçamento, variação e revisão |
| ORC06 | Ver o critério 1 |
| ORC11 | Disputa pela reserva: exatamente uma de duas aberturas simultâneas vence, e a outra recebe `edit_allocated` com o responsável. A retomada depois do vencimento fica auditada |
| ORC12 | Domínio `moving_a_stage_keeps_the_total_and_refuses_self_descendant_and_level`. Aplicação: mover grupo para dentro da própria etapa dá `move_into_self`; nível inválido dá `invalid_level`; mover etapa preserva serviços e numeração (2.1) |
| ORC13 | Aplicação `catalog_codes_moves_between_groups_and_deletion_preview_follow_the_rules`: inclusão pelo código grava preço 12,345678, edição e origem; código inexistente recusado; sem Consultar catálogos dá `budget_catalog_denied`. Cópia de outra revisão com origem |
| ORC15 | Recortar e colar não duplica quantidades e desfazer restaura; a prévia de exclusão aparece antes de gravar; revisão fora de conferência não é editável (domínio `only_the_revision_in_review_without_contract_is_editable` e banco) |
| ORC19 | Critério 5; calendário civil sem justificativa recusado (domínio, banco e aplicação); mudar o prazo com percentuais pede `schedule_reset_required`; percentual com 3 casas recusado |

## Testes negativos exigidos pelo brief

| Cenário | Onde |
|---|---|
| Empresa errada | Aplicação: outra empresa recebe `budget_unavailable`. HTTP: `open_edit` de outra empresa 404 com o mesmo texto de inexistente |
| Acesso direto por identificador | HTTP: orçamento de outra empresa, inexistente e malformado dão o mesmo 404. Aplicação: identificador inventado `budget_unavailable`; vínculo só no contrato não lê. Banco: quem tem vínculo em outro orçamento não lê orçamento, revisões, linhas, níveis, cronograma, variações e gestores |
| Versão antiga | Aplicação `version_conflict`; banco versão + 2 recusada |
| Duplicidade e repetição | Aplicação e HTTP: mesma chave e mesmo conteúdo devolve a resposta gravada; mesma chave com outro conteúdo dá `operation_key_reused`; sem chave `operation_key_required`. Repetir a chave depois de o gestor ser inativado dá `budget_forbidden` (o direito é conferido antes da chave) |
| Concorrência em duas transações | Banco `two_transactions_racing_for_the_same_revision_version_keep_one_change`; aplicação: duas gravações na mesma versão, uma passa e a outra recebe `version_conflict`; duas aberturas de edição, uma vence |
| Vínculo perdido | Aplicação: sem vínculo na empresa nada é visto; gestor inativado perde a reserva |
| CSRF | HTTP: comando sem CSRF 403; campo desconhecido 400 sem gravar; parâmetro de consulta desconhecido 400 |

## Revisão adversarial própria

| Ponto | Achado e tratamento |
|---|---|
| Reserva tomada por SQL direto | Encontrado: o papel de execução podia atualizar ou apagar a reserva vigente de outra pessoa em `edit_allocations` e, em seguida, gravar a planilha como se tivesse a reserva. Corrigido com o gatilho `guard_budget_allocation` (só depois do vencimento; o administrador só apaga, ao inativar gestor). Prova antes da correção em [prova-reserva-sem-gatilho.txt](issue-018/local/prova-reserva-sem-gatilho.txt) |
| Dados lidos por quem não consulta o orçamento | Encontrado: as tabelas filhas (linhas, níveis, operações, cronograma, gestores e variações) tinham só o isolamento por empresa, e qualquer membro da empresa lia por SQL direto. Corrigido com as políticas restritivas `budget_reader` nas filhas. Prova em [prova-leitura-filhas-sem-politica.txt](issue-018/local/prova-leitura-filhas-sem-politica.txt) |
| Restrição adiada e savepoint | Encontrado durante os testes: a conferência por `xmin` falhava depois de `ROLLBACK TO SAVEPOINT`. Trocada por `updated_at = now()` gravado pelo gatilho da revisão e pela mesma pessoa. Duas transações da mesma pessoa no mesmo microssegundo ainda dependem da versão esperada e da trava da linha (decisão 0016) |
| Segregação | Criar orçamento, indicar e inativar gestor exige administrador com verificação em duas etapas; o administrador não edita a planilha sem ser gestor (HTTP 403 `budget_forbidden`) |
| Dados pessoais | Quem consulta vê e-mails de gestores e de quem edita (O16); não vê a lista de profissionais. O histórico não mostra identificadores internos (teste `budget_events_have_readable_labels_and_values`). Revisão 018 (I1): gestores inativados, motivo e identificadores apareciam a quem consulta; corrigido, ver "Correção da revisão 018" |
| Prévia de exclusão | Encontrado: a exclusão sem cópia gravava direto, sem a prévia de impacto da ORC15. Corrigido com `delete_confirm_required` e teste |
| Validação que afirma mais do que executa | O critério 4 está marcado como parcial; desempenho com 10.000 itens não foi medido |

Alterações da migração 0031: foi alterada só em bancos de teste descartáveis até ser aplicada ao banco de desenvolvimento, com o sha256 registrado em [migracao-0031-sha256.txt](issue-018/local/migracao-0031-sha256.txt). Depois disso não mudou; a rodada final confere o mesmo hash antes de começar.

## Resultados

Rodada final ([resumo.txt](issue-018/local/resumo.txt), logs na mesma pasta), com o hash da 0031 conferido antes:

| Etapa | Resultado |
|---|---|
| `cargo fmt --check`, `cargo xtask check` | rc=0 |
| clippy SSR (`--all-targets -D warnings`) e WASM (`hydrate`) | rc=0 |
| Testes nativos do workspace | 372 aprovados, 0 falhas, 240 ignorados (os de banco e navegador, executados nas etapas seguintes). Inclui os 9 de `crates/domain/tests/budget.rs` e `budget_events_have_readable_labels_and_values` |
| Persistência com PostgreSQL (`--ignored`) | 88 aprovados, 0 falhas; inclui os 3 de orçamento |
| Aplicação com PostgreSQL (`--ignored --test-threads=1`) | 110 aprovados, 0 falhas; inclui os 3 de orçamento |
| Migração no banco de desenvolvimento | rc=0 (0031 aplicada antes da rodada, sem mudança depois) |
| HTTP (`canteiro-api --test auth`) | 20 aprovados, 0 falhas; inclui `budgets_http_reads_need_a_session_and_commands_need_csrf_key_and_lease` |
| Navegador | `budgets`, `compositions`, `catalogs`, `history`, `inbox`, `technical`, `organizations` e `projects`: 8 de 8 aprovados |
| Orçamento de tamanho | WASM 890.967 de 1.048.576 B (margem 157.609 B, acima dos 100 KB de alerta); JS 9.260 de 81.920 B; CSS 15.847 de 61.440 B |
| `cargo deny check` | rc=1 apenas pelos mesmos avisos conhecidos da issue 17 (chrono e chrono-tz sem manutenção; quatro avisos de dependências), comparados linha a linha; nenhum aviso novo |

Capturas em [capturas](issue-018/local/capturas), abertas e conferidas em 360 e 1280 px:
- `consulta`: quem só consulta, sem Editar, com empresa ativa, total, pendências e cronograma não definido;
- `erro-mantido`: quantidade `1.234` recusada com o motivo e o formulário preenchido;
- `edicao-cronograma`: edição com total R$ 26,11, preços R$ 0,335 e R$ 2,50, cronograma de 90 dias com 33,34; 33,33; 33,33, valores por período e "Fecha 100%".

A inspeção das capturas levou a correções antes da rodada final: botões sem estilo, preço unitário sem duas casas (R$ 2,5), rótulos repetidos ("Contrato Contrato"), data de início no formato ISO, término exclusivo mostrado como último dia (01/04 em vez de 31/03) e tabela comprimida em 360 px (agora rola na horizontal dentro da região). O teste de navegador confere a ausência de rolagem horizontal da página e os nomes acessíveis dos campos em [budgets-interface.json](issue-018/local/capturas/budgets-interface.json).

## O que não foi verificado

- Tempo de resposta com 10.000 itens e 2.000 níveis (limites da aplicação). Não houve medição.
- Renovação automática da reserva a cada 120 s no navegador durante uma sessão longa. O navegador testa abrir, editar e liberar. No serviço, renovar estende o vencimento sem gravar auditoria, e renovar reserva vencida ou desconhecida dá `edit_lost`.
- Leitores de tela reais. A verificação de acessibilidade é a automática do teste de navegador (nomes acessíveis e foco), mais o uso por teclado nas ações testadas.
- Bloqueio de aprovação com cronograma diferente de 100%: pertence à issue da aprovação.
- Dependentes posteriores do critério 4 (issues 23, 24, 32 e 70).

## Decisões pendentes

Todas as decisões O1 a O16 de [0016](../decisoes/0016-orcamentos.md) aguardam confirmação do responsável pelo produto. Em especial:
- O7: prazo da reserva e quem pode encerrar a reserva de outra pessoa;
- O11: cobertura parcial do critério 4;
- O14: calendário civil como adaptação;
- O16: exibição de e-mails a quem só consulta.

## Correção da revisão 018

A revisão independente ([revisao-018.txt](issue-018/local/correcao/revisao-018.txt)) apontou um bloqueante, quatro importantes e quatro menores na issue 18, três menores na correção 016 e dois achados na correção 017. As seções acima continuam como foram registradas; onde a revisão mostrou que elas afirmavam mais do que os testes mostravam, a linha corrigida está aqui. Objeto testado: a árvore de trabalho sobre `9188606`, integrada no commit "fix: corrigir achados da revisão da issue 18". A migração nova é `0032_budget_review.sql` (sha256 em [migracoes-sha256.txt](issue-018/local/correcao/gates/migracoes-sha256.txt)); 0001 a 0031 não mudaram.

### Issue 18

| Achado | O que foi feito | Prova |
|---|---|---|
| B1 a tela não excluía serviço sem cópia | `delete_confirm_required`, `item_in_use` e `schedule_reset_required` ficam numa lista única do contrato (`CONFIRMATION_CODES`), lida pela tela para abrir a confirmação; qualquer código novo que peça confirmação entra nela | Navegador `budgets`, passos 2b e 3b: excluir EST-4 sem cópia mostra "Excluir 1 serviço(s) reduz o total da revisão em R$ 1,00" e o botão Excluir; Cancelar mantém o total R$ 27,11 e a linha; confirmar volta a R$ 26,11 (capturas `exclusao-previa`). Com cópia num orçamento B criado no teste, a prévia mostra "1 cópia(s) em outros orçamentos" e "Excluir mantendo as cópias"; o total vai a R$ 1,11 e a cópia continua com R$ 25,00 (capturas `exclusao-com-copia`). Aplicação `review_018_manager_data_levels_origin_confirmation_and_variation_race`: o código de confirmação está na lista |
| B1 (pedido junto) expiração da reserva não perde o rascunho | Teste novo | Navegador, passo 3c: o serviço EST-5 (4 × 1,50) é preenchido, a reserva é encurtada para 30 s pelo próprio serviço de renovação e o teste espera 32 s; o envio mostra que a reserva venceu e que o rascunho continua, a planilha volta à consulta sem gravar (captura `reserva-vencida`); depois de Editar planilha, o formulário volta com EST-5, 4 e 1,50 (captura `rascunho-retomado`), o reenvio grava e o total fica R$ 7,11 |
| I1/O16 dados pessoais para quem só consulta | Quem não edita nem administra vê só gestores ativos, sem identificador interno e sem motivo de inativação; o identificador do responsável técnico vai só a quem edita. No histórico, para quem não é administrador com segundo fator, o e-mail do gestor nos eventos de gestor vira "Gestor do orçamento" e o motivo da inativação vira "Registrado; visível ao administrador". Decisão 0016, O16, atualizada | Aplicação, mesmo teste: o estado e o histórico de quem consulta não contêm o e-mail do gestor inativado nem o motivo; três eventos de gestor aparecem sem e-mail. Prova antes: [aplicacao-antes](issue-018/local/correcao/aplicacao-antes), variantes 01, 06 e 07 |
| I2 origem continuava depois de mudar o preço | Coluna `origin_unit_price` guarda o preço de referência na inclusão; a tela mostra "Catálogo, preço alterado (referência R$ x)" quando o preço difere. O banco confere, na inclusão, que a linha do catálogo tem o código e o preço da edição e que a cópia tem código, unidade, quantidade e preço da linha de origem; o preço de referência não muda | Banco `budget_review_fixes_hold_in_the_database_against_direct_sql` (catálogo com preço inventado e cópia com valores trocados recusados pela mensagem exata). Aplicação: editar o preço muda a origem exibida. Prova antes: variante 03 da aplicação e regras 45, 52 e 54 do banco |
| I3 serviço direto no grupo e numeração repetida | Domínio `check_item_level` e erro `item_in_group`; a aplicação confere em incluir, incluir do catálogo, colar linhas e colar; a tela só oferece etapa e subetapa; gatilho `guard_budget_item_level`. Numeração única por pai: serviços primeiro, depois os subníveis | Domínio `services_stay_in_stages_and_numbers_never_repeat`. Banco: serviço em grupo recusado com "O serviço fica em etapa ou subetapa, não direto no grupo." (regra 53). Aplicação: serviço no grupo recusado. Prova antes: variante 02 da aplicação |
| I4 provas "antes" que não batiam | Refeitas com uma regra desligada por vez, sobre os arquivos de teste atuais, guardados com cópia e sha256 | [regra-desligada](issue-018/local/correcao/regra-desligada) (banco, 56 regras) e [aplicacao-antes](issue-018/local/correcao/aplicacao-antes) (aplicação, 8 correções); detalhes abaixo |
| M1 reserva prorrogável e apagada pelo administrador | `guard_budget_allocation` passou a valer em INSERT, UPDATE e DELETE: renovação e aquisição com o horário do banco, vencimento até 300 s adiante, sem trocar de objeto, sem tomar a reserva vigente de outra pessoa; o administrador só apaga a reserva vigente de quem deixou de ser gestor | Banco, mesmo teste: prorrogar para 2099, começar no futuro, mudar de objeto, encurtar a reserva alheia e apagar a reserva de gestor ativo recusados pela mensagem (regras 46 a 49) |
| M2 validação afirmava mais | Casos acrescentados e texto corrigido | HTTP `budgets_http_reads_need_a_session_and_commands_need_csrf_key_and_lease`: gestor com vínculo de edição e sem reserva envia a mudança e recebe `edit_lost`, com "Reabra a edição" e a versão 1 intacta. Navegador: reserva vencida (passo 3c). Banco: quem tem vínculo em outro orçamento conta zero nas seis tabelas filhas (operações, cronograma, períodos, células, linhas e níveis) |
| M3 soma da prévia ignorava estouro | `total_of` devolve erro com `try_fold`, como `rules::totals` | Revisão de código; o estouro exige valores fora dos limites de entrada, por isso não há teste que o provoque pela aplicação |
| M4 corrida ao criar variação | `CreateVariation` trava o orçamento antes de ler as variações; a violação de unicidade restante vira `variation_same_work` com mensagem própria | Aplicação, mesmo teste: gestor e administrador-gestor, cada um com a própria sessão, criam ao mesmo tempo variações para a mesma obra (uma grava, a outra recebe `variation_same_work`) e para obras diferentes (as duas gravam). Com o orçamento travado por outra transação, a criação espera. Prova antes: variante 04 da aplicação, sem a trava, falha na corrida entre obras diferentes |

### Correção 016

| Achado | O que foi feito | Prova |
|---|---|---|
| M1 teste com `is_some()` e código 23514 | Os dois casos conferem o texto exato; a validação da 016 cita 42501 | Banco `catalog_review_fixes_hold_in_the_database_against_direct_sql`; [ISSUE-016](ISSUE-016.md), linhas de I1 e I2 |
| M2 licença congelada fora da tela | `EditionDetail.published_license` e `#ct-edition-published-license`: "Licença registrada ao disponibilizar: ..."; decisão 0014, R4 | Aplicação: depois de trocar a licença do catálogo, a edição antiga mostra a licença guardada e não a nova |
| M3 segregação contornável por `updated_at` e pela troca do último autor | `updated_at` só pelo banco (sem privilégio de coluna, gatilho `stamp_cost_catalog`); cada alteração do catálogo grava quem a fez em `cost_catalog_changes`; a disponibilização consulta todas as alterações desde a criação da edição; decisão 0014, R9 | Banco: data informada recusada (42501); alteração em nome de outra pessoa recusada; registro forjado, apagado ou alterado recusado; quem alterou antes continua impedido depois de outra pessoa alterar (regras 44, 55 e 56). Aplicação: o mesmo, pela regra da aplicação (variante 05) |

Pontos da 016 com ressalva: I1 (importação e edição amarradas) e I2 (origem e licença congeladas) ficam fechados pelos itens M1 e M2 acima; M8 fica fechado por M3. A ressalva da revisão 017 sobre o I1 da 016 (o teste não exercitava a edição disponibilizada com a importação ainda pronta, descartada na mesma transação) está coberta pelo caso com o texto "Importação usada por edição disponibilizada não é descartada.".

### Correção 017

| Achado | O que foi feito | Prova |
|---|---|---|
| I1 custo direto sem amarração no banco | `composition_cost` refaz no banco o custo direto a partir dos componentes da revisão e dos preços da edição, com o arredondamento da política (`pricing_round_ratio`); o gatilho `check_composition_cost` recusa custo e memória que não batem, incluindo valor ou categoria de uma linha | Banco `composition_review_fixes_hold_in_the_database_against_direct_sql`: custo 50, custo 1, memória `["30","30"]` e categoria trocada recusados pela mensagem exata (regras 50 e 51) |
| M1 hash dependente do texto de exibição | Esquema v3 do hash de entradas: prefixo `canteiro-composition-v3`, campos estruturados por linha com decimais normalizados, sem resultados; decisão 0015, P25 | Aplicação `review_018_input_hash_is_rebuilt_from_structured_fields`: o teste refaz o hash a partir dos campos lidos do banco e compara com o gravado. Prova antes: variante 08 (prefixo v2) falha |

### Provas de falha

Banco ([roteiro](issue-018/local/correcao/regra-desligada/roteiro.sh)): numa cópia do repositório, cada regra (mensagem de `RAISE` ou política) é desligada sozinha em 0031 ou 0032, os testes de banco de catálogos, composições e orçamentos rodam e a migração é restaurada e conferida por sha256 ([restauracao.txt](issue-018/local/correcao/regra-desligada/restauracao.txt)). As cópias dos arquivos de teste e seus hashes estão na mesma pasta; as linhas citadas nos resultados são dessas cópias. A referência sem regra desligada passa os 15 testes. Cada uma das 56 regras desligada faz falhar ao menos um teste ([regras.txt](issue-018/local/correcao/regra-desligada/regras.txt), resultados `01` a `56`). Na primeira rodada, 19 regras de 0031 (01, 02, 03, 09, 11, 12, 14, 15, 17, 20 a 28 e 32) e 4 de 0032 (47, 48, 52 e 56) não faziam falhar nenhum teste: outra camada recusava antes, com o mesmo código, ou nenhum teste provocava o caso. O teste `each_reachable_budget_rule_refuses_with_its_own_message` e os casos novos de catálogo e reserva passaram a conferir a mensagem de cada uma, e a rodada foi refeita do zero com os arquivos de teste finais

Aplicação ([roteiro](issue-018/local/correcao/aplicacao-antes/roteiro.sh), [correcoes.txt](issue-018/local/correcao/aplicacao-antes/correcoes.txt)): cada correção é desfeita sozinha no arquivo da aplicação, o teste que a cobre roda e o arquivo é restaurado e conferido por sha256 ([restauracao.txt](issue-018/local/correcao/aplicacao-antes/restauracao.txt), 8 de 8 iguais). As oito variantes falham: gestores inativados visíveis (01), serviço no grupo (02), origem sem o preço alterado (03), criação de variação sem a trava do orçamento, três de três execuções (04), segregação pela última alteração do catálogo (05), e-mail do gestor no histórico (06), motivo da inativação no histórico (07) e hash com o prefixo v2 (08). Na primeira rodada, a variante 04 passava cinco de cinco: a corrida usava duas abas da mesma pessoa, e a sessão serializava as duas. O teste passou a usar duas pessoas e a conferir que a criação espera a trava do orçamento

### Limites conhecidos

- O histórico ainda mostra a quem consulta o e-mail de quem fez cada ato e os identificadores dos eventos de concessão de acesso. Registrado em O16 como pendente de decisão do produto.
- M3 (estouro na soma da prévia) não tem teste que o provoque: os limites de entrada não deixam a soma chegar lá.
- As regras imutáveis atrás do privilégio de coluna só são alcançáveis pelo dono das tabelas; o teste as confere assim, com a pessoa e a empresa da transação definidas.

### Resultados da rodada de gates

Rodada completa ([resumo.txt](issue-018/local/correcao/gates/resumo.txt), logs na mesma pasta), com o sha256 de 0031 e 0032 registrado antes:

| Etapa | Resultado |
|---|---|
| `cargo fmt --check`, `cargo xtask check` | rc=0 |
| clippy SSR (`--all-targets -D warnings`) e WASM (`hydrate`) | rc=0 |
| Testes nativos do workspace | 373 aprovados, 0 falhas, 244 ignorados (banco e navegador, executados a seguir) |
| Persistência com PostgreSQL | 90 aprovados, 0 falhas |
| Aplicação com PostgreSQL (`--test-threads=1`) | 112 aprovados, 0 falhas |
| Migração no banco de desenvolvimento | rc=0 (0032 aplicada nesta rodada, já na versão final) |
| HTTP (`canteiro-api --test auth`) | 20 aprovados, 0 falhas |
| Navegador | `compositions`, `catalogs`, `history`, `inbox`, `technical`, `organizations` e `projects` aprovados na rodada. `budgets` falhou no passo 3c: depois de a reserva vencer, a tela volta à consulta e o formulário sai da página, e o teste procurava o campo. O comportamento é o esperado (os valores ficam guardados e voltam ao reabrir a edição); o teste foi corrigido para conferir isso e as capturas `rascunho-retomado` foram acrescentadas. Reexecutado sozinho: aprovado (`e2e-budgets-2`), seguido de `fmt` e clippy do pacote de navegador, rc=0 |
| Orçamento de tamanho | WASM 891.090 de 1.048.576 B; JS 9.284 de 81.920 B; CSS 15.847 de 61.440 B |
| `cargo deny check` | rc=1 apenas pelos avisos conhecidos (serde_json, url, chrono e chrono-tz); nenhum aviso novo |

Capturas em [capturas](issue-018/local/correcao/capturas), abertas e conferidas em 360 e 1280 px: `exclusao-previa` (prévia com Excluir e Cancelar), `exclusao-com-copia` (prévia com a cópia e "Excluir mantendo as cópias"), `reserva-vencida` (aviso de reserva vencida com o rascunho guardado, planilha em consulta) e `rascunho-retomado` (formulário com EST-5, 4 e 1,50 depois de reabrir a edição).
