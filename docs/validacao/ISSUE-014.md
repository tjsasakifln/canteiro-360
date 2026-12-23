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
