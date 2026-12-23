# Validação da issue #13

## Objeto

Projetos com escopo revisado, entregas, marcos, responsáveis, partes interessadas, decisões e estados de elaboração, execução e encerramento. Inclui a migração `0019_projects.sql`, o domínio `canteiro_domain::projects`, o ato `manage_project` e a referência `project` em `canteiro_domain::access`, o serviço de aplicação, as rotas `/api/projetos/*`, a tela `/projetos` e a auditoria na cadeia da issue 9.

Base: `cf738ab` (correção da revisão da issue 12). O commit desta etapa é o primeiro posterior a essa base no ramo `claude/charming-curie-n1nhbt`. Guia em [projetos](../projetos.md); decisões pendentes de confirmação do responsável pelo produto em [0010](../decisoes/0010-projetos.md). OP23 é decisão do produto, sem atribuição ao SICOP.

## Critérios observáveis

| Critério | Verificação implementada |
|---|---|
| Projeto pode ser criado antes de existir contrato ou obra | Aplicação: `projects_are_visible_only_by_exact_grant_and_never_cross_companies` (projeto sem obra criado pelo administrador; só administrador cria; código repetido `project_duplicate`; obra fora do acesso do gestor mantida e não revelada). Banco: `project_rows_are_isolated_complete_segregated_and_permanent` (referência de projeto só com cadastro, sem obra mãe; contrato sempre nulo). HTTP e navegador: criação sem obra e sem contrato |
| Entrega sem responsável ou critério não é liberada como compromisso aprovado | Domínio: `approval_blockers_cover_missing_data_reason_and_locked_deliverables`. Aplicação: rascunho incompleto grava e a aprovação recebe `scope_blocked` com o código da entrega. Banco: gatilho diferido recusa aprovar revisão com entrega sem responsável ou sem critério, mesmo por instrução direta. Navegador: aviso "Defina o responsável de: E-02" no rascunho e na recusa da aprovação |
| Alteração de escopo aprovado cria revisão sem reescrever a versão inicial | Aplicação: `scope_revisions_need_another_approver_and_approved_content_never_changes` (revisão 2 substitui a 1, que continua consultável igual ao aprovado; motivo obrigatório; código cancelado não volta; editor com vínculo de aprovador recebe `conflict_of_interest`; versão antiga `version_conflict`; repetição com a mesma chave; duas aprovações e dois rascunhos simultâneos: só um vale). Banco: conteúdo, marcos, entregas e critérios de revisão aprovada não mudam nem são excluídos |
| Aceitar entrega não gera medição, fatura ou transferência de direitos | Aplicação: `acceptance_is_segregated_keeps_the_revision_and_has_no_financial_effect` (contagem antes e depois: uma decisão de aceite e uma de devolução, nenhum aviso de saída nem pedido de alçada; aceite grava revisão, responsável e critérios; quem registrou ou responde pela entrega recebe `conflict_of_interest`; critério não atendido, lista diferente da revisão e revisão errada recusados; devolução sem motivo recusada; dois aceites simultâneos: um vale; entrega aceita não muda em nova revisão; decisão não se altera nem se exclui). Navegador: mensagem "O aceite não gera medição, fatura nem transferência de direitos" |

Também verificado: acesso à obra não libera o projeto; Gerir projeto recusado em obra e em papel que não seja gestor ou responsável técnico; projeto de outra empresa ou inexistente com a mesma resposta (`404` no HTTP); busca não encontra o nome da obra que a pessoa não vê; profissional dos cadastros como responsável sem conta; iniciar execução e encerramento com estado e motivo; decisão depois do encerramento recusada.

Experiência: visão por entregas e próximos compromissos, botões só dos atos da pessoa, explicação no lugar do botão quando a pessoa não pode decidir, foco no título ao abrir projeto, campos mantidos após recusa, edição das linhas do escopo sem perder o foco ao passar de um campo a outro pelo teclado.

## Método

Execução local com dados fictícios, PostgreSQL 16.15 local, Chrome for Testing 156.0.8078.80 e ChromeDriver da mesma versão. Capturas abertas e conferidas: lista vazia a 360 px, rascunho bloqueado a 360 e 1280 px, aceite a 360 e 1280 px; as demais conferidas pelo relatório automático (sem rolagem horizontal, todos os campos com rótulo, sem identificadores repetidos).

## Resultados locais comprovados

| Verificação | Resultado observado |
|---|---|
| `cargo fmt --all -- --check`, `cargo xtask check` | Aprovados (72 issues, 192 regras; política sobre 1042 arquivos) |
| Clippy SSR com todos os alvos e WASM hidratado | Aprovados com `-D warnings` |
| Conjunto nativo | 289 aprovados, zero falhas, 170 ignorados (exigem PostgreSQL ou navegador) |
| Persistência com PostgreSQL | 58 aprovados (1 novo), migrações 1 a 19 |
| Aplicação com PostgreSQL | 80 aprovados em 486,51 s, execução serial (3 novos) |
| Migração do banco de desenvolvimento | Aprovada, usuário de execução conferido |
| API HTTP | 15 aprovados em 262,71 s (1 novo) |
| Compilação otimizada e limites | WASM 719.750 de 1.048.576 bytes (antes 668.808); JS 9.184 de 81.920; CSS 13.730 de 61.440 |
| Navegador | Projetos 52,19 s (novo); permissões 51,06 s; histórico 52,63 s; carteira 23,90 s; todos aprovados |

Registros: [relatório da tela](issue-013/local/projects-interface.json), [compilação](issue-013/local/build.json), [servidor](issue-013/local/projects-interface-server.log), [navegador](issue-013/local/projects-interface-driver.log).

Capturas: [vazia 360 px](issue-013/local/projects-empty-360.png), [criado 1280 px](issue-013/local/projects-created-1280.png), [rascunho bloqueado 360 px](issue-013/local/projects-draft-blocked-360.png), [rascunho bloqueado 1280 px](issue-013/local/projects-draft-blocked-1280.png), [aprovado 1280 px](issue-013/local/projects-approved-1280.png), [aceite 360 px](issue-013/local/projects-acceptance-360.png), [aceite 1280 px](issue-013/local/projects-acceptance-1280.png), [aceito 360 px](issue-013/local/projects-accepted-360.png), [aceito 1280 px](issue-013/local/projects-accepted-1280.png).

## Revisão adversarial própria

| Achado | Correção | Reteste |
|---|---|---|
| A lista de revisões anteriores incluía a revisão vigente | Lista só substituídas e descartadas | Aplicação |
| Encerrar projeto sem escopo aprovado era impedido pelo banco, contra a regra de encerrar com pendências | `CHECK` permite encerrar em elaboração | Aplicação |
| Auditoria registrava "substitui 0" na primeira revisão | Campo nulo, exibido como "Não informado" | Revisão do histórico |
| Cada mudança num campo de linha do escopo redesenhava todas as linhas e tirava o foco do campo seguinte | Linhas redesenhadas só quando entram ou saem | Navegador: Tab do título para a disciplina mantém o foco |
| O foco no título do projeto era pedido antes do detalhe existir | Foco depois da resposta do servidor | Navegador |
| A decisão de aceite aparecia para o responsável pela entrega, que o servidor recusa | Indicador `own` por entrega e explicação no lugar da decisão | Aplicação e navegador |
| A comparação com a revisão vigente aparecia sem revisão vigente | Só aparece com revisão vigente | Captura |

Também revisado: empresa errada (RLS e aplicação), acesso direto por identificador, versão antiga, duplicidade de código, chave repetida, concorrência na aprovação, no rascunho e no aceite, delegação para contornar a segregação e comunicação de erro. Não há valor monetário nesta etapa.

## Limites que permanecem

- Revisão adversarial independente ainda não feita sobre este commit.
- CI usa PostgreSQL 17.7; a execução local usou 16.15 (a migração não usa recurso exclusivo da 17).
- Leitor de tela não exercitado; a verificação de acessibilidade foi por rótulos, foco e teclado.
- Vínculo com contrato e cenários compostos ficam para a issue 70 (decisão 0010, P10).

## Correção da revisão independente 013

Objeto: árvore de trabalho sobre `3552074` (branch `claude/charming-curie-n1nhbt`), antes do commit "fix: corrigir achados da revisão da issue 13". Revisão de origem: achados I-1 a I-4, M-1 a M-7 e N-1 (este sobre `cf738ab`). Registros completos em [pos-revisao](issue-013/local/pos-revisao/).

| Achado | Correção | Teste |
|---|---|---|
| I-1 delegação contornava a segregação | Na aprovação e no aceite ficam impedidos também quem concedeu ou recebeu, por delegação, Gerir projeto, Registrar execução ou Dar aceite técnico de quem editou ou entregou, inclusive por vínculo já revogado ou vencido (`decision_grant` com `via`; `canteiro.delegation_peers`). Decisão 0010, P4 e P5 | Aplicação: `delegation_never_bypasses_segregation_and_replays_recheck_access` |
| I-2 diretório de e-mails, cadastros e profissionais a quem gere um projeto | Responsável: só quem vê o projeto, mais o atual; administrador com segundo fator vê todos. Partes e profissionais só com a capacidade de consulta de cadastros. P8 | Aplicação: `people_lists_emails_discarded_drafts_and_enterprises_are_restricted` |
| I-3 SQL direto do papel de execução | Migração 0021: editores só acrescentam e incluem quem grava; conteúdo só por editor; quem entregou fica fixo; aceite exige decisão na mesma transação; vínculo usado conferido (pessoa, ato, referência, vigência); revisão vigente só aponta para revisão aprovada | Banco, papel de execução: `direct_sql_cannot_bypass_editors_delegation_delivery_or_current_revision` |
| I-4 cobertura | Entregador com Dar aceite técnico recebe `conflict_of_interest` (dois vínculos), delegação nos dois sentidos, mesma chave com conteúdo diferente (`operation_key_reused`), repetição após revogar Consultar | Aplicação, mesmos dois testes |
| M-1 busca pelo nome da obra | Projeto visível ligado a obra não visível: zero, e um depois de conceder a obra | Aplicação, segundo teste |
| M-2 comentário sobre papel de execução | Comentário corrigido; o papel de execução é exercitado no teste de banco | Leitura |
| M-3 e-mails a quem só consulta | E-mails só para quem gere, aprova ou aceita; os demais veem rótulo neutro. P12 | Aplicação, segundo teste |
| M-4 rascunho descartado | Visível só a quem gere ou aprova. P13 | Aplicação, segundo teste |
| M-5 empreendimento fora do alcance | Só os oferecidos a quem grava; identificador oculto não é enviado. P14 | Aplicação, segundo teste |
| M-6 texto da tela | "Nenhuma revisão substituída ou descartada." | Captura aberta (abaixo) |
| M-7 validação | Esta seção lista só o que foi executado e visto; a afirmação anterior sobre delegação não tinha teste e passa a ter | Registros guardados |
| N-1 revisão de rateio ou trechos sem linhas | 0021: rateio só avança com cabeçalho; trechos só com linhas ou limpando a revisão; lista vazia em obra sem trechos é recusada na aplicação | Banco: `confirmed_revisions_do_not_accept_new_lines_and_grants_follow_the_rules` |

Antes da correção (testes novos sobre o código anterior): banco 1 aprovado e 2 reprovados ([antes-banco.log](issue-013/local/pos-revisao/antes-banco.log)); aplicação 3 aprovados e 2 reprovados ([antes-aplicacao.log](issue-013/local/pos-revisao/antes-aplicacao.log)).

Depois da correção ([gates.txt](issue-013/local/pos-revisao/gates.txt)):

| Etapa | Resultado |
|---|---|
| Formatação, `xtask check`, clippy WASM | Aprovados |
| Clippy servidor | Reprovado na primeira execução (`cloned_ref_to_slice_refs` num teste novo); corrigido e aprovado em [clippy-ssr-rerun.log](issue-013/local/pos-revisao/clippy-ssr-rerun.log) |
| Testes nativos | 293 aprovados, 174 dependentes de banco ignorados nesta etapa |
| Banco (PostgreSQL 16.15) | 59 aprovados em 16,76 s |
| Aplicação com banco, serial | 83 aprovados em 575,44 s |
| Migração do banco de desenvolvimento | Aprovada |
| API HTTP | 15 aprovados em 334,16 s |
| Compilação otimizada e limites | WASM 720.084 de 1.048.576 bytes; JS 9.184 de 81.920; CSS 13.730 de 61.440 |
| Navegador | Projetos aprovado (63,58 s); carteira aprovado (22,08 s) |
| `cargo deny` | Reprovado em avisos de segurança publicados depois da base, sem relação com esta correção: `serde_json` 1.0.154 (RUSTSEC-2026-0649, 0650 e 0659, corrigidos até 1.0.157), `url` 2.5.8 (RUSTSEC-2026-0592, corrigido em 2.5.9), `chrono` e `chrono-tz` sem manutenção. O `Cargo.lock` não mudou desde `3552074`; as versões são fixadas no `Cargo.toml`. Atualizar depende de decisão do responsável ([deny.log](issue-013/local/pos-revisao/deny.log)) |

Capturas abertas e conferidas nesta correção (três): [projeto aceito 360 px](issue-013/local/pos-revisao/evidencias/projects-accepted-360.png) (texto de M-6 visível), [rascunho bloqueado 1280 px](issue-013/local/pos-revisao/evidencias/projects-draft-blocked-1280.png), [painel da carteira 360 px](issue-013/local/pos-revisao/evidencias/portfolio-panel-360.png). As demais capturas da pasta foram geradas pela mesma execução e não foram abertas.

Limites: revisão independente desta correção ainda não feita; leitor de tela não exercitado; a capacidade de consulta de cadastros como condição para escolher parte e profissional é decisão registrada (0010, P8) e pode ser revista pelo responsável pelo produto.
