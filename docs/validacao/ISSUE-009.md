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
| Mesma chave com conteúdo diferente retorna conflito, nunca o sucesso antigo | Domínio: classificação por hash canônico. Aplicação e HTTP: segunda chamada com outra entrada recebe `operation_key_reused` (texto corrigido após a revisão; o código sempre usou este identificador) |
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

## Correções pós-revisão

Objeto testado: commit posterior a `3d203d6` (issue 10 integrada) no ramo `claude/charming-curie-n1nhbt`, com a migração 0008. As evidências acima, da entrega original em `1e6afbb`, foram preservadas, exceto a correção anotada do código de conflito (`operation_key_reused`) na tabela de critérios; as novas estão em [pos-revisao](issue-009/local/pos-revisao/) com [manifesto](issue-009/local/pos-revisao/manifest.json). Decisões de produto adotadas em [0004](../decisoes/0004-correcoes-revisao-issue-009.md).

| Achado | Confirmação no código atual | Correção | Teste negativo |
|---|---|---|---|
| I1. Criação de empresa ignorava a chave e podia duplicar a empresa | Confirmado: `keyed_target` devolvia nada para a criação e a chave era descartada | Criação aceita a chave; identificador da empresa derivado da pessoa e da chave; inclusão sem duplicidade e reserva da chave na mesma transação; repetição revalida o vínculo e não repete o código. Comandos sem repetição protegida recusam a chave (400). A tela **Empresas** envia a chave na criação | Aplicação: `review_create_with_the_same_key_creates_one_company_and_unsupported_keys_are_refused` (repetição, duas abas simultâneas, outro nome com a mesma chave, outra pessoa, pessoa removida, cinco comandos sem suporte). HTTP: criação repetida e `clear_selection` com chave |
| I2. Renomear pela API de organizações contornava reserva, motivo e comparação | Confirmado | Comando `rename` retirado do contrato; o nome só muda pela edição protegida | Unidade: `public_commands_reject_unknown_identity_or_scope_fields` recusa `rename`. HTTP: `rename` recebe 400 e o nome não muda |
| I3. Membro via e-mail e horário de quem produziu a última versão, inclusive de pessoa de fora | Confirmado | Autor, horário e titular da edição enviados só a quem vê o histórico completo; o autor é sempre o ato que produziu a versão do cadastro. A tela oculta as linhas para os demais | `review_member_never_sees_who_saved_and_team_acts_do_not_conflict_with_the_name` |
| M1. Conflito do nome usava a versão geral da empresa | Confirmado | Versão própria do cadastro (migração 0008, com contagem das alterações já auditadas) e gravação condicionada a ela | Mesmo teste: convite e troca de código durante a edição não impedem salvar. Persistência: `profile_version_counts_past_renames_and_only_moves_on_the_expected_version` |
| M2. Segunda aba da mesma pessoa recebia recusa sem comparação | Confirmado com outra causa: a empresa já era bloqueada antes da comparação, mas a reserva era conferida antes da versão e a segunda aba recebia `edit_lost` sem a versão salva | Versão conferida antes da reserva; recusa de versão sempre volta com a fotografia atual | `review_two_tabs_of_the_same_person_get_the_comparison_and_cancel_tells_the_truth` |
| M3. Conferência completa da cadeia a cada leitura e dentro dos comandos | Confirmado | Conferência só quando pedida (`verify=true`, botão **Conferir encadeamento**), com cota de 6 por minuto; comandos nunca a executam | `history_report_is_chronological_authorized_exported_and_chain_verified`, HTTP e navegador |
| M4. Encerrar edição informava sucesso sem liberar nada | Confirmado | Mensagem própria quando a reserva já tinha terminado; a reserva atual é mantida | `review_two_tabs_of_the_same_person_get_the_comparison_and_cancel_tells_the_truth` |
| M5. Textos incompatíveis com o código | Confirmado | Código de conflito corrigido acima; "issues 6 a 8" corrigido para "issues 7 e 8" no guia e na decisão 0002 | Revisão documental |
| M6. Repetição em permissões revalidava só a consulta | Confirmado | A repetição revalida o direito exigido pelo ato original (propor, revisar, delegar, revogar delegação, decidir) | `access_replay_requires_the_same_right_as_the_original_act` |

Prova de que os testes novos detectam os defeitos: cada correção foi desfeita isoladamente no código e o teste correspondente foi executado. Oito mutações (I1 criação, I1 chave sem suporte, I3, M1, M2, M3, M4, M6) fizeram o teste falhar; o código foi restaurado em seguida ([registro](issue-009/local/pos-revisao/mutacoes.log)).

### Resultados locais

| Verificação | Resultado observado |
|---|---|
| `cargo fmt`, `cargo xtask check` | Aprovados (72 issues, 192 regras; política sobre 674 arquivos) |
| Clippy SSR com todos os alvos e WASM hidratado | Aprovados com `-D warnings` |
| Conjunto nativo | 198 aprovados, zero falhas, 104 ignorados (exigem PostgreSQL ou navegador) |
| Persistência com PostgreSQL 16.15 | 43 aprovados, migrações 1 a 8 |
| Aplicação com PostgreSQL | 38 aprovados em 300,21 s, execução serial |
| Migração do banco de desenvolvimento | Aprovada, usuário de execução conferido |
| API HTTP | 10 aprovados em 140,16 s |
| Compilação otimizada e limites | WASM 949.060 de 1.048.576 bytes; JS 9.177 de 81.920; CSS 12.148 de 61.440 |
| Navegador | Histórico 47,01 s; organizações 41,31 s; permissões 54,07 s; documentos 16,71 s; todos aprovados |

Capturas novas: [administrador 360 px](issue-009/local/pos-revisao/history-administrator-360.png), [administrador 1280 px](issue-009/local/pos-revisao/history-administrator-1280.png), [membro 360 px](issue-009/local/pos-revisao/history-member-360.png), [membro 1280 px](issue-009/local/pos-revisao/history-member-1280.png), [conflito 360 px](issue-009/local/pos-revisao/history-conflict-360.png), [conflito 1280 px](issue-009/local/pos-revisao/history-conflict-1280.png). Conferidas: o membro vê nome e versão do cadastro sem autor; o administrador vê o autor e o pedido de conferência do encadeamento.

### Limites que permanecem

- Os comandos com escopo das telas **Empresas** e **Permissões** continuam sem enviar a chave. A versão da empresa impede efeito duplicado; quem perde a resposta recebe recusa de versão antiga e, no convite e na troca de código, precisa gerar novo código. Registrado como pendência para ligar a chave nessas telas.
- Pedido de acesso e aceite de convite seguem sem chave e agora a recusam; o efeito continua único pela unicidade do pedido e pelo uso único do convite.
- Empresas criadas antes da migração 0008 sem evento de alteração de nome registram versão do cadastro 1. Empresas anteriores à migração 0006 aparecem como **Registro anterior**, sem autor: os eventos migrados dessas empresas ficam com outro tipo de entidade e a consulta do autor não os considera (corrigido em N1; a frase anterior desta linha afirmava o contrário).
- Renomeações gravadas entre `1e6afbb` e `2c8c5e6` registraram na auditoria a versão geral da empresa (por exemplo, "versão 7 para 8"). Depois da 0008, o cartão mostra a versão do cadastro (por exemplo, "Versão 2"). A auditoria não pode ser reescrita; o efeito se limita a bases que rodaram o commit intermediário (registrado em N3; o comentário da migração 0008 não é editado porque migrações aplicadas são imutáveis).
- Execução em CI (PostgreSQL 17.7) não foi feita nesta etapa; a referência remota deve ser conferida pelo commit.

## Achados menores da revisão das correções

Revisão das correções (`2c8c5e6`) sem bloqueantes nem importantes; cinco achados menores, tratados em commit próprio posterior a `7dd1650`.

| Achado | Tratamento |
|---|---|
| N1. A validação afirmava que empresas antigas mostravam o autor do evento de criação migrado | Texto corrigido em "Limites que permanecem": empresas anteriores à 0006 aparecem como registro anterior, sem autor. Código não alterado |
| N2. Repetição de **Decidir** não revalidava o limite de valor da alçada | A repetição monta o contexto do pedido e chama a mesma autorização do ato original (`authorize_approval` com o valor do pedido). Teste `access_replay_of_decision_delegation_and_revocation_revalidates_the_original_right`: decisão repetida após o limite cair de 5000 para 100 (redução simulada na base, pois o produto ainda não edita limites), delegação e revogação repetidas após revogar o vínculo de origem; todas recusadas com `access_denied` e sem gravação. Com a correção desfeita, o teste falhou na repetição da decisão |
| N3. Versões do cadastro mudam de significado para renomeações gravadas antes da 0008 | Limite registrado acima |
| N4. "Preservadas sem alteração" contradizia a edição anotada da linha do código de conflito | Frase corrigida |
| N5. O objeto testado não registrava o commit | Registrado: as evidências de [pos-revisao](issue-009/local/pos-revisao/) foram incluídas no commit `2c8c5e6f755f1e1a6cb4c59a0d66234d6b05d7fd`, que contém o código testado. O hash foi anotado depois, no manifesto e aqui; não há como provar retroativamente que a árvore não mudou entre a execução e o commit |

Resultados locais desta correção (base `7dd1650`, PostgreSQL 16.15, Chrome for Testing 156.0.8078.80): `cargo fmt` e `cargo xtask check` aprovados; Clippy com todos os alvos aprovado com `-D warnings`; conjunto nativo com 200 aprovados, zero falhas e 110 ignorados (exigem PostgreSQL ou navegador); aplicação com PostgreSQL, 43 aprovados em 271,43 s em execução serial (inclui o teste novo); API HTTP, 10 aprovados em 118,01 s; compilação otimizada aprovada (WASM 949.060 de 1.048.576 bytes); navegador, percurso de permissões aprovado em 43,38 s.

