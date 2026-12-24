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
| Editar sem alocação ou permissão falha no servidor; expiração da alocação não perde rascunho | Banco `sheet_changes_need_manager_grant_live_lease_and_a_new_version`: sem reserva, reserva vencida, reserva de quem só consulta, gestor inativado, sem avanço de versão e versão + 2 recusados por SQL direto; a reserva vigente de outra pessoa não é tomada nem apagada. Aplicação `budget_access_company_version_replay_races_lease_and_manager_are_enforced`: sem reserva `edit_lost`, reserva vencida `edit_lost`, reserva de outra pessoa `edit_allocated`, não gestor `budget_forbidden`, gestor inativado `budget_forbidden` e reserva encerrada. HTTP `budgets_http_reads_need_a_session_and_commands_need_csrf_key_and_lease`: comando forjado sem reserva 403. Navegador: erro com o formulário preenchido (captura `erro-mantido`); a tela guarda os campos para qualquer erro, incluindo `edit_lost` |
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
| Dados pessoais | Quem consulta vê e-mails de gestores e de quem edita (O16); não vê a lista de profissionais. O histórico não mostra identificadores internos (teste `budget_events_have_readable_labels_and_values`) |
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
