# Validação da issue #15

## Objeto

Caixa de pendências e avisos: itens por pessoa com responsabilidade explícita, prioridade por prazo e impacto, lembretes, preferências, encaminhamento, link que só lê, envio pela saída transacional e os primeiros eventos reais (pedido de exceção técnica, fim de vigência de registro técnico, convite criado e aceito). Inclui:
- a migração `0025_inbox.sql`;
- o domínio `canteiro_domain::notifications`;
- os contratos `canteiro_contracts::inbox`;
- a persistência `canteiro_persistence::inbox`;
- o serviço de aplicação;
- a varredura no `canteiro-jobs`;
- as rotas `/api/pendencias/*`;
- as telas `/pendencias` e `/pendencias/{empresa}/{item}`.

Nenhuma regra vem do SICOP nem de norma; as decisões são do produto, em [0013](../decisoes/0013-pendencias-avisos.md), pendentes de confirmação. Guia em [pendências e avisos](../notificacoes.md).

Base: `3708b3e` (correção da revisão da issue 14), em [base-commit.txt](issue-015/local/base-commit.txt). O objeto testado é a árvore de trabalho sobre essa base, integrada no commit seguinte do ramo `claude/charming-curie-n1nhbt`.

## Critérios de aceite

| Critério | Onde é verificado |
|---|---|
| Evento repetido não gera duas cobranças | Aplicação `inbox_exception_request_reaches_only_eligible_deciders_once`: a repetição com a mesma chave não cria item nem aviso; um evento por dever; 2 avisos para 2 decisores. Banco: `inbox_rows_are_unique_per_duty_immutable_when_closed_and_owned_by_the_recipient` (segundo item aberto do mesmo dever recusado, 23505; evento repetido recusado) e `inbox_same_event_in_two_transactions_is_recorded_once` (corrida entre duas transações: 1 e 0 linhas). Encaminhar para quem já tem o item não soma ocorrência (aplicação, comandos) |
| Link de aprovação não executa ato por GET nem contorna autenticação | Aplicação `inbox_link_is_read_only_revalidates_access_and_texts_carry_no_object_data`: abrir o item, a caixa e o resumo não muda nada no banco (contagem de efeitos); o destino não contém ato. HTTP `inbox_http_reads_without_effect_and_commands_need_csrf_and_key`: as três rotas GET sem sessão dão 401; duas leituras não mudam versão; inexistente, malformado e de outra empresa dão a mesma resposta 404; comando sem CSRF 403, sem chave 400, com campo desconhecido 400. Navegador: abrir o link duas vezes não muda os grupos |
| Revogação de acesso invalida o destino sem expor dados no texto | Aplicação, mesmo teste do critério 2: após revogar o vínculo do aprovador, o item some na leitura, o link dá `inbox_unavailable`, o aviso pendente é encerrado como `not_pending` sem envio, a varredura retira o item com auditoria de sistema, e o texto entregue não contém obra, pessoa, justificativa nem identificadores. Navegador: quem só consulta, ao abrir o link de outra pessoa, vê "não está disponível", sem dados do item |
| Falha do provedor não perde a pendência; registrado e comunicado separados | Aplicação `inbox_provider_failure_keeps_the_item_and_separates_recorded_from_communicated`: com o destino fora do ar o item continua aberto, o estado passa de "na fila" a "nova tentativa" e "não entregue"; o reenvio pelo histórico entrega uma vez. Navegador: o cartão mostra "Registrada na sua caixa em" e, à parte, "Aviso entregue em" |

Experiência exigida:
- **Prioridade:** grupos por prazo e ordem por impacto; domínio em `crates/domain/tests/notifications.rs`.
- **Resolver e encaminhar no contexto:** o botão abre Obrigações técnicas já na referência; o encaminhamento é feito no próprio item. Navegador: a segunda aprovadora abre a tela técnica pelo botão.
- **Silenciar não essencial:** a aprovação essencial não oferece silenciar; o acompanhamento de convite é silenciado e reativado; a preferência de prazos é marcada; a de aprovações não aparece.

Também verificado na aplicação:
- **Segregação** (`inbox_decider_linked_to_the_requester_by_delegation_is_left_out` e o teste do critério 1):
  - quem pede não recebe, nem quando tem as duas funções;
  - quem recebeu de quem pede, por delegação, Gerir obrigações técnicas não recebe e não é oferecido nem aceito no encaminhamento;
  - o administrador sem o ato na obra não recebe;
  - quem só consulta não recebe.
- **Comandos** (`inbox_commands_check_owner_version_key_essential_and_forward_eligibility`):
  - item de outra pessoa pelo identificador recusado com `inbox_unavailable`;
  - versão antiga recusada com `version_conflict`;
  - a mesma chave com outro conteúdo recusada com `operation_key_reused`, e a repetição devolve o mesmo resultado;
  - silenciar item essencial recusado com `essential_cannot_be_muted`;
  - marcar como lido o que não é aviso recusado com `only_notices_dismissed`;
  - encaminhar para quem só consulta, para o gestor sem o ato ou para si mesmo é recusado;
  - contexto antigo recusado com `context_changed`;
  - duas abas silenciando ao mesmo tempo: uma vence;
  - preferência com versão;
  - aceite do convite resolve o acompanhamento e gera aviso informativo que pode ser marcado como lido.
- **Lembretes** (`inbox_reminders_follow_the_deadline_once_a_day_and_close_with_the_record`): etapa atual só, uma vez por dia, encerrado com o registro.

## Método

Execução local com dados fictícios. Banco PostgreSQL 16.15 local; a CI usa 17.7. Chrome for Testing e ChromeDriver da mesma versão. Antes da execução HTTP e de cada teste de navegador, a tabela `canteiro_auth.rate_limits` do banco de desenvolvimento foi limpa (registrado no início de cada log).

A migração 0025 foi editada antes do commit, para registrar o encaminhamento em item existente e corrigir a referência da decisão. Por isso, no banco de desenvolvimento, as três tabelas e as duas funções da 0025 e a linha 25 de `_sqlx_migrations` foram removidas como superusuário e a migração foi aplicada de novo. As mensagens da saída transacional não podem ser removidas e ficaram; as do tipo `inbox_notice` sem item são encerradas como `not_pending`.

Capturas abertas e conferidas, todas da execução final:
- aprovação a 1280 px;
- encaminhamento a 360 px;
- conflito de versão a 360 px;
- link indisponível a 360 px;
- caixa de quem convidou a 1280 px.

Na execução anterior também foram conferidas a aprovação a 1280 px e o encaminhamento a 360 px. As capturas foram conferidas também pelo relatório automático: sem rolagem horizontal, campos com rótulo, sem identificadores repetidos e sem alvo de toque menor que 44 px.

## Resultados locais comprovados

| Verificação | Resultado observado |
|---|---|
| `cargo fmt --all --check`, `cargo xtask check` | Aprovados (72 issues, 192 regras; política sobre 1242 arquivos) |
| Clippy SSR com todos os alvos e WASM hidratado | Aprovados com `-D warnings` |
| Conjunto nativo | 310 aprovados, zero falhas, 205 ignorados (antes 306 e 195) |
| Persistência com PostgreSQL | 74 aprovados (2 novos), migrações 1 a 25 |
| Aplicação com PostgreSQL | 95 aprovados em 556,89 s, execução serial (6 novos; 2 testes da issue 9 ajustados, ver abaixo) |
| Migração do banco de desenvolvimento | Aprovada |
| API HTTP | 17 aprovados em 310,68 s (1 novo) |
| Compilação otimizada e limites | WASM 770.973 de 1.048.576 bytes (antes 753.820); JS 9.178 de 81.920; CSS 14.340 de 61.440 |
| Navegador | Pendências 61 s (novo, reexecutado após o último ajuste de tela); obrigações técnicas 40 s; empresas 42 s; histórico 64 s; todos aprovados |
| `cargo deny --locked check` | Mesmos avisos publicados depois da base registrados na issue 14 (decisão 0011, T13); nada novo |

Registros: [resumo](issue-015/local/resumo.txt), [nativo](issue-015/local/native.log), [persistência](issue-015/local/persistence.log), [aplicação](issue-015/local/application.log), [HTTP](issue-015/local/http.log), navegador ([pendências](issue-015/local/e2e-inbox.log), [técnica](issue-015/local/e2e-technical.log), [empresas](issue-015/local/e2e-organizations.log), [histórico](issue-015/local/e2e-history.log)), [compilação](issue-015/local/build.json), [limites](issue-015/local/budget.log), [dependências](issue-015/local/deny.log), [relatório da tela](issue-015/local/inbox-interface.json).

Os clippy e o navegador de pendências da tabela vêm da reexecução após o último ajuste de tela, que ocultou a preferência de aprovações. Os demais vêm do roteiro completo, que rodou antes desse ajuste; o ajuste mexe só na tela.

Capturas:
- [aprovação 1280 px](issue-015/local/inbox-approval-1280.png) e [360 px](issue-015/local/inbox-approval-360.png);
- [encaminhar 360 px](issue-015/local/inbox-forward-360.png);
- [link indisponível 360 px](issue-015/local/inbox-link-unavailable-360.png);
- [quem convidou 1280 px](issue-015/local/inbox-admin-1280.png) e [360 px](issue-015/local/inbox-admin-360.png);
- [conflito 360 px](issue-015/local/inbox-conflict-360.png).

## Revisão adversarial própria

| Achado | Prova antes | Correção | Reteste |
|---|---|---|---|
| A varredura não encontrava empresas: a função de definidor também passava pelo isolamento por empresa | Teste de lembretes com 0 lembretes | Política `owner_sweep` de leitura só para o dono do esquema, como a saída transacional | Aplicação, lembretes |
| A chave repetida com outro comando dava conflito de versão em vez de chave reutilizada, porque cada comando tinha um nome de operação | Teste de comandos recebia `version_conflict` | Um só nome de operação para os comandos da caixa | Aplicação, comandos |
| Encaminhar para quem já tinha o item contava como nova ocorrência e perdia quem encaminhou | Navegador mostrou "Repetido 2 vezes" sem "Encaminhado por" | Registro de quem encaminhou e do recado no item existente, sem somar ocorrência; gatilho só aceita o próprio encaminhador | Aplicação, banco e navegador |
| Aviso cancelado porque a pendência já não valia era auditado como falha de comunicação e mostrado no histórico como "serviço indisponível", com reenvio | Teste da issue 9 contou 3 falhas em vez de 1 | Auditoria `communication_cancelled`, texto próprio no histórico, reenvio recusado | Aplicação, histórico e pendências |
| Aviso informativo oferecia "Silenciar lembretes" sem ter lembretes | Captura a 1280 px | Só "Marcar como lido" | Navegador |
| Preferência de aprovações não tinha efeito | Captura a 1280 px | Opção oculta; texto explica | Navegador (sem `inbox-quiet-approval`) |
| A mensagem de conflito prometia manter o recado, mas a tela fechava o encaminhamento | Leitura do código | O encaminhamento acompanha a versão atual e mantém o recado | Navegador, conflito |
| Comentário de teste afirmava cobertura de delegação que o teste não fazia | Leitura do teste | Substituído por verificação real da mesma pessoa em duas funções; a delegação tem teste próprio | Aplicação |
| Testes da issue 9 contavam toda a saída transacional, que agora inclui avisos da caixa | Falha de contagem | O teste esvazia a fila da preparação e só reabre o que está pendente; nenhum requisito mudou | Aplicação |

Também revisado:
- **Segregação:**
  - quem pede, nas duas direções de delegação;
  - a mesma pessoa em duas funções;
  - encaminhamento que não amplia autoridade.
- **Instrução direta do papel de execução:**
  - sem exclusão;
  - identidade imutável;
  - item fechado imutável;
  - silenciar, marcar como lido e encaminhar só pela própria pessoa;
  - preferência só da própria pessoa;
  - isolamento por empresa.
- **Dados pessoais:**
  - quem só consulta não recebe itens;
  - o texto do aviso é fixo;
  - e-mails de candidatos ao encaminhamento só para o destinatário, que já tem o ato.
- **Já coberto nas tabelas acima:** empresa errada, versão antiga, chave repetida, concorrência, vínculo perdido, CSRF e comunicação de erro.

## Limites que permanecem

- A revisão adversarial independente foi feita depois deste registro; os achados e as correções estão na seção "Correção da revisão independente 015", abaixo.
- O papel de execução pode incluir itens para qualquer pessoa da empresa e define `canteiro.actor_id`. A proteção do banco é contra erro da aplicação, não contra uso indevido da credencial.
- As leituras da caixa gravam o limite de requisições (`canteiro_auth.rate_limits`), como as demais rotas. "Sem efeito" refere-se aos dados da empresa e da caixa.
- Canal externo (e-mail) não ligado. Fuso fixo de São Paulo.
- PostgreSQL 16.15 local, diferente do 17.7 da CI.
- Os avisos de `cargo deny` continuam pendentes de decisão própria.

## Correção da revisão independente 015

Objeto testado: árvore de trabalho sobre o commit base `da35d51` (registrado em `issue-015/local/pos-revisao/base.txt`), com a migração nova `0027_inbox_review.sql`. As migrações 0001 a 0026 não foram editadas. Commit da correção: "fix: corrigir achados da revisão da issue 15", logo após este registro.

### Testes escritos antes e falha contra o código anterior

Os testes novos foram escritos antes das correções e executados contra o código do commit base. Registros com URLs mascaradas:

| Registro | Resultado antes | O que falhou |
|---|---|---|
| `pos-revisao/antes-app.log` | 1 aprovado, 4 falharam | I-1: o item encerrado mostrou "Obra Fictícia Pendências" a quem perdeu o acesso; I-2: o histórico mostrou o recado a quem só consulta; M-1: a varredura parou com erro de armazenamento na empresa travada; M-4: texto antigo "ou item informativo". O teste de M-3 já passava: o comportamento estava certo, faltava o teste |
| `pos-revisao/antes-db.log` | 0 aprovado, 1 falhou | M-2: o papel de execução gravou aprovação com `essential=false` |
| `pos-revisao/antes-domain.log` | 3 aprovados, 2 falharam | M-5: aprovação essencial sem prazo abaixo de informativo com prazo; a ordem antiga do teste existente |

### Achados, correções e testes

| Achado | Correção | Teste |
|---|---|---|
| I-1. Item encerrado mostrava obra, número, e-mail e motivo a quem perdeu acesso | Encerrados passam pela mesma elegibilidade dos abertos. Sem acesso à origem, a pessoa vê só título genérico ("Pendência retirada", "Pendência encaminhada", "Aviso lido" ou "Pendência encerrada") e "Os detalhes não aparecem porque o seu acesso à origem mudou.", sem destino, recado, motivo, candidatos nem ocorrências (decisão 0013, N9) | Aplicação: `review_015_closed_items_hide_source_data_after_access_is_lost` |
| I-2. Histórico protegido mostrava recado, e-mail de quem encaminhou e identificador de quem recebeu | Eventos da caixa: autor aparece como "Pessoa com a pendência" para quem não é parte nem administrador completo; o recado sai para quem não é parte; "Encaminhado para" mostra o e-mail só às partes e ao administrador completo; rótulos legíveis para categoria, silenciada e motivo (N14) | Aplicação: `review_015_history_hides_forward_note_and_people_from_viewers` |
| M-1. Varredura limitada às 200 primeiras empresas, erro de uma travava as demais e, em `--once`, a entrega | Empresas paginadas por identificador (`inbox_sweep_tenants_after`), itens abertos paginados por (criação, id), erro isolado por empresa e contado em `failed`; em `--once`, a falha da varredura não impede a entrega (N16) | Aplicação: `review_015_sweep_pages_through_companies_and_isolates_a_failure` (página de 1 empresa, uma empresa travada) |
| M-2. Banco conferia menos do que o cabeçalho dizia | 0027: CHECK de `essential` pela categoria e impacto; gatilho de inclusão exige item aberto, versão 1, uma ocorrência, sem silenciar, fechar ou encaminhar, e `forwarded_by` igual à própria pessoa | Banco, com o papel de execução: `review_015_inbox_insert_keeps_essential_and_initial_state_coherent` |
| M-3. Critério 1 testado só pela chave de operação; N1 descrevia soma de ocorrências que não acontece | Teste chama o produtor duas vezes para a mesma origem; N1 corrigida: repetir o evento não muda nada, a soma fica para produtores com vários eventos por dever | Aplicação: `review_015_same_producer_event_twice_creates_one_item_and_one_notice` |
| M-4. Textos diferentes do que acontece | Aviso não enviado explica só a categoria silenciada; dica de encaminhamento própria para o acompanhamento de administrador; "Silenciar avisos informativos"; retirada distingue acesso mudado de origem cancelada; motivo substituído nos encerrados; N10 diz que o aviso inclui o nome da empresa | Aplicação: `review_015_texts_match_what_happens` (aviso não enviado e dica do acompanhamento de administrador); encerrados em `review_015_closed_items_hide_source_data_after_access_is_lost`; navegador: capturas `pos-revisao/capturas/inbox-admin-1280.png` e `inbox-approval-360.png`, abertas e conferidas |
| M-5. Informativo com prazo acima de aprovação essencial sem prazo | Grupo "Essenciais sem prazo" antes dos não essenciais com prazo; grupo "Próximos 7 dias, não essenciais". Ordem pendente de confirmação em N4 | Domínio: `review_015_essential_without_deadline_comes_before_non_essential_due_soon`; o teste existente `priority_orders_by_deadline_then_impact` mudou de ordem esperada por esta correção, com comentário |
| M-6. Responsabilidade fixada no evento | Documentado em 0013 (N15) e `notificacoes.md`: a varredura não cria itens para novos titulares nem para fatos anteriores à 0025. Quem pede exceção sem decisor recebe mensagem que diz isso e como resolver | Documentação. A mensagem para quem pede sem decisor foi conferida por leitura do código, sem teste automatizado próprio |
| M-7. Validação afirmava mais que os testes | (a) Delegação: um sentido (quem recebeu de quem pede) é testado na caixa; o outro sentido usa a mesma função `delegation_peers`, testada na issue 14, sem teste próprio na caixa. (b) Ressalva em `notificacoes.md`: membro da empresa do link com outra empresa selecionada recebe 409 com o nome da empresa, sem revelar o item. (c) Esta seção usa só o `resumo.txt` da execução abaixo, toda sobre a mesma árvore | Documentação |

### Resultados (execução única de `pos-revisao/resumo.txt`, mesma árvore de trabalho)

| Etapa | Resultado |
|---|---|
| `cargo fmt --check`, `cargo xtask check` | aprovados |
| clippy SSR e WASM com `-D warnings` | aprovados |
| `cargo test --workspace` | 329 aprovados, 0 falhas, 221 ignorados (exigem banco ou navegador e rodam abaixo) |
| Persistência com banco (`--ignored`) | 80 aprovados, 0 falhas |
| Aplicação com banco (`--ignored --test-threads=1`) | 103 aprovados, 0 falhas |
| Migração da base de desenvolvimento com a 0027 | aprovada |
| `cargo xtask build` | aprovado |
| HTTP (`canteiro-api --test auth`) | 18 aprovados |
| Navegador: pendências, histórico, obrigações técnicas, empresas, catálogos | 5 roteiros aprovados |
| `cargo xtask budget` | WASM 811591 de 1048576 B, JS 9264 B, CSS 14727 B |
| `cargo deny check` | falha só em `advisories`, os mesmos avisos já pendentes de decisão própria; bans, licenses e sources aprovados |

PostgreSQL 16.15 local, diferente do 17.7 da CI.
