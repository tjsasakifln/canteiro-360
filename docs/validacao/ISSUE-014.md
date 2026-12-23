# Validação da issue #14

## Objeto

ART, RRT, licenças, seguros, garantias e CNO por referência de acesso, atuações por atividade, exigências por atividade e evento e exceções com fundamento. Inclui a migração `0022_technical_obligations.sql`, o domínio `canteiro_domain::technical`, os atos `manage_technical` e `approve_technical_exception` em `canteiro_domain::access`, os contratos `canteiro_contracts::technical`, a persistência, o serviço de aplicação, as rotas `/api/obrigacoes-tecnicas/*`, a tela `/obrigacoes-tecnicas`, o aviso da decisão e a auditoria na cadeia da issue 9. Regras: RT-04, ORC24, ORC25, BR11, BR12 e BR13.

Base: `87b0035` (correção da revisão da issue 13), registrada em [base-commit.txt](issue-014/local/base-commit.txt). O objeto testado é a árvore de trabalho sobre essa base, integrada no commit seguinte do ramo `claude/charming-curie-n1nhbt`. Guia em [obrigações técnicas](../obrigacoes-tecnicas.md); fontes em [normas técnicas](../fontes/normas-tecnicas.md); decisões pendentes de confirmação em [0011](../decisoes/0011-obrigacoes-tecnicas.md).

## Critérios observáveis

| Critério | Verificação implementada |
|---|---|
| ART de orçamento não satisfaz automaticamente exigência de execução | Domínio: `budget_art_never_satisfies_execution`. Aplicação: `technical_criteria_activity_designation_sicop_and_substitution` (pendência "uma atividade não substitui a outra" e resumo "bloqueado"). Navegador: mesma pendência e resumo na avaliação do início da execução |
| Profissional com atuação expirada não compõe evento futuro sem novo vínculo | Domínio: `ended_designation_does_not_compose_a_future_event_without_a_new_one`. Aplicação: fim retroativo recusado; depois do fim, o dia seguinte fica pendente ("terminou"), o próprio dia continua atendido; nova atuação só vale a partir do seu início; atuação aberta repetida `technical_duplicate` |
| Dispensa de campo em fonte SICOP não é exibida como dispensa legal universal | Domínio: `sicop_form_absence_is_never_a_legal_exemption`, `generic_justifications_are_refused`. Aplicação: fundamento com SIC-012 ou SIC-048 recusado com mensagem "SICOP ... não dispensa"; justificativa genérica recusada; pedido sem decisão mantém a pendência; fontes do SICOP nunca marcadas como base legal; normas marcadas como não conferidas. Navegador: lista de normas para fundamento sem fontes SIC; justificativa curta recusada |
| Documento substituído conserva vigência e responsável anteriores; documento fictício bloqueado | Domínio: `substitution_keeps_the_previous_record_for_earlier_dates`, `placeholder_numbers_are_refused`, `records_without_document_invalidated_or_from_the_wrong_council_do_not_count`. Aplicação: antes da data de efeito vale o anterior, depois o novo; o anterior continua ativo, com período e nota "Substituído por"; ligação repetida recusada; invalidação reabre a pendência sem apagar; números "0000000", "123456", "TESTE-01", "ART 0000000001" recusados; mesmo número normalizado `technical_duplicate`; arquivo de outro número `technical_document_reused`; RRT com profissional do CREA e ART com profissional do CAU recusados; recusas não gravam nada (contagem antes e depois). Banco: `technical_rows_are_isolated_immutable_unique_and_need_their_own_file`, `checks_relations_designations_and_obligations_keep_their_history`. Navegador: número de teste recusado com o campo mantido |

Também verificado: ORC24 (relatório mostra profissional, registro e quem digitou separado) na aplicação e no navegador; ORC25 (finalizar avisa, aprovar bloqueia) no domínio e na aplicação; BR12 (registro tardio gera aviso) no domínio; registro sem documento não comprova; consulta ao conselho é ato separado e a mensagem de gravação diz que anexar não é consulta.

Autorização e segregação (`technical_exceptions_segregation_wrong_company_replay_and_concurrency`): atos novos recusados fora dos papéis previstos; administrador sem direito técnico automático; empresa errada, pessoa sem vínculo e referência de outra empresa com `technical_unavailable`; exigência de uma referência não alcançada pela outra, sem herança; quem pediu, quem recebeu dele Aprovar exceção técnica por delegação e quem delegou Gerir obrigações técnicas a quem pediu recebem `conflict_of_interest`; dois aprovadores ao mesmo tempo, só um vale; quem pediu recebe um aviso; repetição com a mesma chave devolve o resultado, outro conteúdo com a mesma chave `operation_key_reused`; versão antiga `version_conflict`; repetição depois de perder o vínculo `technical_unavailable`; revogar a exceção faz a exigência voltar a valer. Banco: `exceptions_need_another_person_outside_delegation_with_a_current_grant` (instrução direta do papel de execução). HTTP: `technical_http_requires_csrf_and_key_and_hides_other_companies` (sem CSRF 403, sem chave 400, campo desconhecido 400, acima de 64 KiB 413, consulta inválida recusada, outra empresa e inexistente com a mesma resposta 404, também na escrita).

## Método

Execução local com dados fictícios, PostgreSQL 16.15 local, Chrome for Testing e ChromeDriver da mesma versão, pelo roteiro de verificações em sequência. Capturas abertas e conferidas: 5 (pendência bloqueada a 360 e 1280 px e exceção aprovada a 360 e 1280 px, na execução do teste de navegador anterior ao roteiro final; tela vazia a 360 px na execução do roteiro final). As capturas do roteiro final também passaram pelo relatório automático: sem rolagem horizontal, todos os campos com rótulo, sem identificadores repetidos.

## Resultados locais comprovados

| Verificação | Resultado observado |
|---|---|
| `cargo fmt --all --check`, `cargo xtask check` | Aprovados (72 issues, 192 regras; política sobre 1128 arquivos) |
| Clippy SSR com todos os alvos e WASM hidratado | Aprovados com `-D warnings` |
| Conjunto nativo | 304 aprovados, zero falhas, 181 ignorados (antes 293 e 174); domínio técnico com 11 testes novos |
| Persistência com PostgreSQL | 62 aprovados (3 novos), migrações 1 a 22 |
| Aplicação com PostgreSQL | 85 aprovados em 629,01 s, execução serial (2 novos) |
| Migração do banco de desenvolvimento | Aprovada, usuário de execução conferido |
| API HTTP | 16 aprovados em 301,97 s (1 novo) |
| Compilação otimizada e limites | WASM 750.859 de 1.048.576 bytes (antes 720.084); JS 9.186 de 81.920; CSS 14.007 de 61.440 |
| Navegador | Obrigações técnicas 53 s (novo); projetos 70 s; permissões 68 s; carteira 25 s; cadastros 26 s; documentos 25 s; histórico 72 s; todos aprovados |
| `cargo deny --locked check` | Falha em avisos publicados depois da base (RUSTSEC-2026-0592, 0649, 0650, 0659, 0543, 0555); proibições, licenças e origens aprovadas. Ver limites |

Registros: [verificações](issue-014/local/gates.txt), [nativo](issue-014/local/native.full.log), [persistência](issue-014/local/persistence.full.log), [aplicação](issue-014/local/application.full.log), [HTTP](issue-014/local/http.full.log), [compilação](issue-014/local/build.json), [limites](issue-014/local/budget.log), [dependências](issue-014/local/deny.log), [relatório da tela](issue-014/local/technical-interface.json), [servidor](issue-014/local/technical-interface-server.log), [navegador](issue-014/local/technical-interface-driver.log).

Capturas: [vazia 360 px](issue-014/local/technical-empty-360.png), [pendência bloqueada 360 px](issue-014/local/technical-pending-blocked-360.png), [pendência bloqueada 1280 px](issue-014/local/technical-pending-blocked-1280.png), [exceção aprovada 360 px](issue-014/local/technical-exception-approved-360.png), [exceção aprovada 1280 px](issue-014/local/technical-exception-approved-1280.png).

## Revisão adversarial própria

| Achado | Correção | Reteste |
|---|---|---|
| Número "ART 0000000001" passava pela regra de marcador | Regra de dígitos repetidos considera o dígito dominante | Domínio e aplicação |
| A chave estrangeira composta da exceção (exigência e versão) impediria retirar a exigência, que muda de versão | Chave simples e gatilho que confere a exigência ativa na mesma versão ao decidir; a aplicação confere o mesmo antes | Banco |
| Pendência mostrava a falta de documento de um registro da atividade certa antes do aviso de atividade trocada, conforme a ordem | Mostra primeiro o registro sem atividade trocada e depois o de menos pendências | Domínio e aplicação |
| A auditoria da atuação usava o profissional como objeto | Objeto é a atuação; profissional nos dados | Aplicação |
| Mensagem "ART ... gravado" com concordância errada | "Registro gravado: ART ..." | Navegador |
| Aba de fontes aparecia duas vezes, com identificadores repetidos | Uma só seção, visível sem referência ou na aba Fontes | Navegador (sem identificadores repetidos) |

Também revisado: delegação (as duas direções, por banco e aplicação); instrução direta do papel de execução (privilégios por coluna, sem exclusão, linhas imutáveis, decisão conferida no banco); exposição de dados pessoais (quem só consulta não recebe e-mails nem listas de profissionais e documentos; profissionais só com a capacidade de consultar cadastros); empresa errada; acesso direto por identificador; versão antiga; duplicidade de número, de arquivo, de ligação, de atuação e de pedido; concorrência na decisão; comunicação de erro (sem nomes internos nem travessões, campos mantidos após recusa). Não há valor monetário decisório: o valor segurado ou garantido é decimal exato informativo.

## Limites que permanecem

- Revisão adversarial independente ainda não feita sobre este commit.
- Textos oficiais de CONFEA 1.137/2023, CAU 91/184 e CNO não acessados (rede bloqueada): localizações marcadas como pendentes de conferência; prazo do RRT por grupo não calculado.
- Avaliação no evento real depende das issues 18, 21, 34 e 39; cenários compostos na issue 70.
- `cargo deny`: avisos de serde_json, url, chrono e chrono-tz publicados depois da base; atualização não feita, decisão pendente (0011, T13).
- Não houve verificação com leitor de tela; navegação por teclado coberta pelo teste de navegador (Tab e Enter em todos os botões).

## Correção da revisão independente 014

Objeto: commit de correção sobre `2a72f76` (base da revisão), migração nova `0024_technical_review.sql`; `0022` e `0023` não foram alteradas. Data: 23/12/2026. PostgreSQL local 16.15; a integração contínua usa 17.7, e a diferença não foi exercitada localmente. As decisões novas estão em [0011](../decisoes/0011-obrigacoes-tecnicas.md), T14 a T20, pendentes de confirmação.

### Prova de falha antes da correção

Os testes novos foram escritos primeiro e executados contra `2a72f76` com as migrações 1 a 23:

- Banco: 9 de 9 testes novos falharam, cada um na afirmação pretendida ([registro](issue-014/local/pos-revisao/antes-persistencia.log)).
- Aplicação: 4 de 4 testes novos falharam no primeiro ponto conferido: plural "exigência(s)", e-mails visíveis a quem só consulta, segunda licença com o mesmo número recusada como duplicada, retirada de exigência de norma aceita ([registro](issue-014/local/pos-revisao/antes-aplicacao.log)). Os pontos seguintes do mesmo teste não foram observados separadamente antes da correção, porque o teste para na primeira falha.

### Achados, correções e testes

| Achado | Correção | Teste |
|---|---|---|
| I-1 Retirada dispensava a exigência por uma só pessoa | Motivo com ao menos 40 caracteres, sem frase genérica, em toda retirada. Norma ou contrato: só com exceção aprovada para a versão vigente, sem prazo, com fundamento em norma ou contrato, decidida por outra pessoa fora de delegação com quem retira; a exceção que fundamentou não é revogada. Política própria: recusada para quem tem pedido aberto. Aplicação e banco (T14) | Banco: `review_014_retirement_follows_the_exception_path` (papel de execução); aplicação: `review_014_retirement_follows_the_exception_path` (`technical_retire_basis`, `invalid_input`, `technical_state`) |
| I-2 Número normalizado livre | Restrição `number_normalized = regexp_replace(number, '[^0-9A-Z]', '', 'g')` | `review_014_normalized_number_is_derived_from_the_number` |
| I-2 Encerramento retroativo | Fim do registro e da atuação a partir de `canteiro.technical_today()` (São Paulo) | `review_014_record_end_is_not_retroactive`, `review_014_designation_end_is_not_retroactive` |
| I-2 Prazo de exceção no passado | Prazo não anterior a hoje no pedido | `review_014_exception_deadline_is_not_in_the_past` |
| M-1 Corrida "um arquivo, um número" | Trava consultiva pelo resumo do arquivo, na aplicação e no gatilho, antes da conferência | Banco: `review_014_same_file_race_is_serialized`; aplicação: `review_014_issuers_and_concurrent_file_and_substitution` (uma gravação, outra `technical_document_reused`) |
| M-1 Substituições cruzadas | Trava dos dois registros em ordem e recusa de substituição inversa ou de registro já substituído | Aplicação: mesmo teste (uma aceita, outra `technical_duplicate`) |
| M-2 Efeitos retroativos | Exceção vale do dia da decisão até a véspera da revogação; mensagem de revogação diz isso. Início retroativo de atuação continua permitido e documentado (T16) | Domínio: `exceptions_apply_from_the_decision_until_the_revocation`; aplicação: `review_014_exception_time_registration_date_and_plural` |
| M-3 Tempestividade sumia sem data | Data de registro obrigatória em ART e RRT (aplicação e banco); registro antigo sem data mostra que não foi conferido; campo marcado como obrigatório na tela | Domínio: `missing_registration_date_is_said_not_hidden`; banco: `review_014_art_and_rrt_need_the_registration_date`; aplicação: teste de M-2; navegador: preenche a data |
| M-4 E-mails no histórico | Autor dos eventos técnicos mostrado como "Equipe técnica da referência" a quem não gere nem aprova na referência | `review_014_history_hides_technical_authors_from_viewers` |
| M-5 Número sem emissor | Unicidade de licença, seguro e garantia por emissor normalizado; mensagem diz "do mesmo emissor" ou "no mesmo conselho e UF" | Banco: `review_014_license_number_is_unique_per_issuer`; aplicação: teste de M-1 |
| M-6 Nota do SICOP sem uso | Função removida (T19); filtro de fontes por campo próprio (`origin_source`) e não pelo rótulo | Domínio (asserções removidas), navegador |
| M-7 Validação afirmava mais | Esta seção lista só capturas abertas na versão guardada; teclado vale "nos botões percorridos pelo teste"; o 400 do relatório é a recusa proposital do número de teste ("Nada foi gravado"); no teste de corrida da decisão, o perdedor só pode receber `technical_state` ou `version_conflict` | `technical_exceptions_segregation_wrong_company_replay_and_concurrency` |
| M-8 Plural entre parênteses | "1 exigência pendente" / "N exigências pendentes" | Teste de M-2; captura de pendência bloqueada |
| N-1 (013) Teste não isolava a regra | Responsável de E-02 sem ligação com quem aceita; a recusa vem só da delegação | `delegation_never_bypasses_segregation_and_replays_recheck_access` |
| N-2 (013) Delegação no banco | Gatilho `check_grant_delegation`: um salto, outra pessoa, mesma referência, sem ampliar atos, alçada ou período, origem não revogada (T20) | `review_013_delegation_is_one_hop_within_the_source` |

Ficam só na aplicação, como diz [obrigações técnicas](../obrigacoes-tecnicas.md): frase genérica no motivo, data de registro não futura e a escolha entre itens oferecidos. As conferências de autoria do banco usam `canteiro.actor_id`, que o papel de execução também consegue definir; protegem contra erro da aplicação, não contra uso indevido dessa credencial.

### Resultados depois da correção

| Verificação | Resultado |
|---|---|
| `cargo fmt --all --check`, `cargo xtask check` | Aprovados (72 issues, 192 regras; política sobre 1183 arquivos) |
| Clippy SSR com todos os alvos e WASM hidratado | Aprovados com `-D warnings` |
| Conjunto nativo | 306 aprovados, zero falhas, 195 ignorados |
| Persistência com PostgreSQL | 72 aprovados, migrações 1 a 24 ([registro](issue-014/local/pos-revisao/persistencia.log)) |
| Aplicação com PostgreSQL | 89 aprovados em 570,82 s, execução serial ([registro](issue-014/local/pos-revisao/aplicacao.log)) |
| Migração do banco de desenvolvimento | Aprovada até 0024 |
| API HTTP | 16 aprovados em 275,82 s ([registro](issue-014/local/pos-revisao/http.log)) |
| Compilação otimizada e limites | WASM 753.820 de 1.048.576 bytes; JS 9.181 de 81.920; CSS 14.026 de 61.440 ([compilação](issue-014/local/pos-revisao/build.log), [limites](issue-014/local/pos-revisao/budget.log)) |
| Navegador | Obrigações técnicas 37,63 s e documentos 17,77 s, aprovados ([técnico](issue-014/local/pos-revisao/e2e-technical.log), [documentos](issue-014/local/pos-revisao/e2e-documents.log)); as demais telas não mudaram e não foram executadas de novo |

Limites de taxa do banco de desenvolvimento apagados antes da API e de cada navegador, como no roteiro.

Capturas desta execução abertas e conferidas na versão guardada: [pendência bloqueada 1280 px](issue-014/local/pos-revisao/technical-pending-blocked-1280.png) (mostra "bloqueado por 1 exigência pendente.") e [exceção aprovada 360 px](issue-014/local/pos-revisao/technical-exception-approved-360.png). Guardadas e não abertas: [vazia 360 px](issue-014/local/pos-revisao/technical-empty-360.png), [pendência bloqueada 360 px](issue-014/local/pos-revisao/technical-pending-blocked-360.png), [exceção aprovada 1280 px](issue-014/local/pos-revisao/technical-exception-approved-1280.png). [Relatório da tela](issue-014/local/pos-revisao/technical-interface.json).

Não verificado: a dica nova de retirada e o rótulo "obrigatória em ART e RRT" não aparecem nas capturas; o teclado não percorre Encerrar, Invalidar, Ligar, Revogar nem Retirar; revisão independente desta correção ainda não feita.
