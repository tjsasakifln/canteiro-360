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
| `cargo fmt --all -- --check`, `cargo xtask check` | Aprovados (72 issues, 192 regras; política sobre 1039 arquivos) |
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
