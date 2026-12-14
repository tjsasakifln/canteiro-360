# Validação da issue #9

## Objeto

Auditoria encadeada e protegida, controle otimista de versão, bloqueios transacionais, chaves de operação idempotente, outbox transacional com consumidor deduplicado no crate `jobs`, alocação de edição com prazo e recuperação, relatório cronológico (REL02) e tela `/historico` com comparação de versões. Aplicado ao cadastro da empresa e aos atos de vínculos, papéis, políticas, delegações e pedidos de alçada das issues 7 e 8. A auditoria anterior dessas issues foi copiada para a nova cadeia pela migração 0006.

Base: `30fd26dfefc2a354234238f0003e23abdf612d5c` (PR #81 integrada). O commit desta etapa é o primeiro commit posterior a essa base no ramo `claude/charming-curie-n1nhbt`; o [manifesto local](issue-009/local/manifest.json) registra a base e os hashes dos arquivos de evidência. Guia do módulo em [auditoria e concorrência](../auditoria-concorrencia.md) e decisões em [0002](../decisoes/0002-auditoria-concorrencia.md).

## Critérios observáveis

| Critério | Verificação implementada |
|---|---|
| Dois usuários editando a versão 1 recebem conflito recuperável, sem sobrescrita silenciosa | Aplicação: `history_two_editors_on_version_one_get_a_recoverable_comparison_without_overwrite` (alocação exclusiva, perda da alocação, renovação, queda de sessão, vencimento, cancelamento, conflito com fotografia atual e autor da versão salva). Domínio: comparação campo a campo e rebase sem perder rascunho. HTTP: resposta 409 com a versão atual. Navegador: comparação, manter rascunho e salvar por cima com motivo |
| Mesma chave devolve o mesmo resultado e um único evento efetivo | Aplicação: `history_same_key_returns_the_same_result_once_and_different_input_conflicts` com chaves concorrentes em renomeação e concessão (uma concessão, uma mensagem no outbox, um evento). Persistência: `operation_key_waits_for_the_first_commit_and_keeps_identity_after_result_expiry`. HTTP: repetição pelo cabeçalho `Idempotency-Key` com `replayed` verdadeiro |
| Falha entre commit e envio mantém evento pendente; reexecução não duplica | Aplicação: `outbox_failure_between_commit_and_delivery_stays_pending_and_rerun_does_not_duplicate` (falha recuperável, queda entre entrega e confirmação, destinatário ausente, limite de tentativas, nova tentativa autorizada com versão, mensagem de outra empresa). Persistência: `outbox_is_deduplicated_leased_and_delivered_once_after_a_lost_acknowledgement` |
| Usuário operacional não altera nem remove auditoria; relatório mantém o encadeamento | Persistência: `legacy_history_is_chained_in_order_and_runtime_cannot_rewrite_it` (UPDATE, DELETE e TRUNCATE recusados ao usuário de execução, cadeia migrada verificada) e `concurrent_audit_writes_receive_gapless_sequences_and_rollback_releases_the_head`. Aplicação: `history_report_is_chronological_authorized_exported_and_chain_verified`. Navegador: relatório em ordem, versão salva por autor e exportação |
| Mesma chave com conteúdo diferente retorna conflito, nunca o sucesso antigo | Domínio: classificação por hash canônico. Aplicação e HTTP: segunda chamada com outra entrada recebe `idempotency_conflict` |
| Resultado repetido revalida acesso; revogado e outra empresa não consultam efeito anterior | Aplicação: `history_replay_revalidates_access_and_never_crosses_person_or_company` (outra pessoa, outra empresa, administrador rebaixado, membro removido). Persistência: RLS isola chaves por empresa |

Também se verificam: autorização no servidor em cada comando, CSRF, contexto de empresa alterado, motivo obrigatório (3 a 500 caracteres), nome idêntico recusado, membro sem administração vendo apenas eventos dos próprios escopos, neutralização de fórmulas na exportação e datas exibidas no horário de Brasília.

## Método

Implementação, testes e revisão adversarial executados localmente com dados fictícios. PostgreSQL local 16.15; a configuração de CI usa PostgreSQL 17.7. A migração não usa recurso exclusivo da versão 17, mas a diferença fica registrada e a CI é a referência para 17.7. O percurso de navegador rodou no Chrome for Testing 156.0.8078.80 completo, com ChromeDriver da mesma versão. As capturas foram abertas e conferidas pela revisão principal.

## Resultados locais comprovados

| Verificação | Resultado observado | Cobertura ou limite da evidência |
|---|---|---|
| `cargo fmt`, `cargo xtask check` | Aprovados | Plano com 72 issues e 192 regras; política de arquivos sobre o repositório |
| Clippy SSR com todos os alvos e WASM hidratado | Aprovados com `-D warnings` | Verificação estática |
| Conjunto nativo do projeto | 180 testes aprovados, zero falhas, 89 ignorados | Os ignorados exigem PostgreSQL ou navegador e foram executados nas linhas seguintes |
| Persistência com PostgreSQL | 37 testes aprovados, incluindo os 5 novos cenários de histórico | Cadeia, imutabilidade, sequência sem lacunas, chaves, outbox, alocação e migrações 1 a 6 |
| Aplicação com PostgreSQL | 31 testes aprovados em 222,69 s, incluindo os 5 novos percursos | Execução serial |
| Migração do banco de desenvolvimento | Aprovada | Usuário de execução conferido após a migração 0006 |
| API HTTP | 9 testes aprovados em 100,86 s, incluindo o novo percurso de histórico | Sessão, CSRF, chave, conflito 409 e relatório |
| Compilação otimizada e limites | Aprovados | WASM 857.065 de 1.048.576 bytes; JS 8.766 de 81.920; CSS 11.155 de 61.440 ([compilação](issue-009/local/build.json), [medidas](issue-009/local/budget.json)) |
| Navegador: histórico | 1 cenário aprovado em 39,17 s | Dois navegadores, queda de sessão, recuperação da alocação, recusa por CSRF e por contexto, comparação, manter rascunho, salvar, relatório, visão de membro, 360 e 1280 px |
| Navegador: organizações e permissões (regressão) | 1 aprovado em 36,96 s e 1 aprovado em 43,26 s | Percursos das issues 7 e 8 após a migração da auditoria |

Logs: [nativo](issue-009/local/native.log), [persistência](issue-009/local/persistence.log), [aplicação](issue-009/local/application.log), [HTTP](issue-009/local/http.log), [navegador](issue-009/local/browser.log). O [relatório do navegador](issue-009/local/history-interface.json) registra ambiente, percursos, larguras e rótulos.

| Tela | 360 px | 1280 px |
|---|---|---|
| Comparação de conflito | [Captura](issue-009/local/history-conflict-360.png) | [Captura](issue-009/local/history-conflict-1280.png) |
| Administrador após salvar | [Captura](issue-009/local/history-administrator-360.png) | [Captura](issue-009/local/history-administrator-1280.png) |
| Membro sem administração | [Captura](issue-009/local/history-member-360.png) | [Captura](issue-009/local/history-member-1280.png) |

Nas seis larguras a rolagem horizontal não excede a largura da janela. Os 2 campos editáveis da comparação têm rótulo; as demais telas não têm campos editáveis.

## Revisão adversarial

| Ponto | Resultado |
|---|---|
| Concorrência | Duas edições na mesma versão: a segunda recebe conflito com a versão atual e quem a salvou. Chaves iguais concorrentes produzem um efeito. Gravações simultâneas de auditoria recebem sequência sem lacuna |
| Empresa errada | RLS e verificação da aplicação recusam chaves, eventos, alocações e mensagens de outra empresa |
| Versão antiga | Salvar e nova tentativa de entrega exigem a versão atual |
| Mesma chave com outra entrada | Conflito explícito, sem devolver o resultado anterior |
| Usuário revogado ou rebaixado | Repetição revalida sessão, vínculo, papel e MFA antes de devolver o resultado |
| Acesso direto por identificador | Alocação de outra pessoa não é renovada (RLS); o identificador da alocação é aleatório de 122 bits, então o cancelamento por terceiro exige adivinhação impraticável |
| Comunicação de erro | Mensagens em português explicam a consequência e a ação; a tela recarrega o contexto em CSRF, contexto alterado, alocação perdida e conflito |
| Rascunho | Conflito e perda de alocação preservam o texto digitado; a comparação mostra o que foi salvo e por quem |

Correções feitas durante a revisão: códigos internos e datas ISO apareciam no relatório (substituídos por rótulos e horário de Brasília); criação, seleção e exportação passaram a gravar auditoria estruturada; o foco no título do conflito passou a aguardar a renderização.

## Limites

- As telas `/organizacoes` e `/permissoes` ainda não enviam `Idempotency-Key`; o servidor aceita a chave e a nova tela de histórico a usa. Criação de empresa, pedido de acesso e aceite de convite não usam chave.
- A nova tentativa de entrega não usa chave; a versão da mensagem impede duplicação.
- O outbox entrega apenas avisos internos. Correio eletrônico e integrações externas ficam para as etapas que as introduzirem.
- A cabeça da cadeia por empresa serializa a gravação de auditoria; o volume suportado deve ser medido nas etapas com carga financeira.
- Avisos de membros removidos deixam de ser lidos por eles.
- Cenários compostos com contratos, medições e pagamentos pertencem à issue 70. Esta etapa não declara prontidão comercial (issue 72) nem execução de CI; o resultado remoto deve ser conferido pelo commit da execução.
