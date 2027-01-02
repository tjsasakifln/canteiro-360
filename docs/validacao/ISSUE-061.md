# Issue 61: API e integrações externas controladas

Proposta para a etapa [61](../issues/061.md), regra OP22 (adaptada). As escolhas de autorização e limites seguem a [decisão 0003](../decisoes/0003-integracoes.md), que ainda aguarda confirmação do responsável pelo produto. A referência técnica da API está em [integracoes.md](../integracoes.md).

## Onde conferir

Em `/privado/integracoes`, só para administradores com segundo fator:

1. **Criar conexão**: acesso de sistema à API, provedor de assinatura ou aviso para sistema externo, com conta, permissões, obras liberadas e validade. O segredo aparece uma vez, na própria resposta.
2. **Cartão de cada conexão**: conta, tipo, situação, responsável, identificação visível da credencial, último uso, consultas do dia, permissões, obras e histórico. Trocar segredo, suspender, reativar e revogar.
3. **Pedir assinatura**: escolha da obra ou contrato, da revisão de documento (com resumo SHA-256), de quem assina e da conexão.
4. **Operações externas recentes** e **Exportação completa**, com download registrado.

## Critérios e testes

Testes de aplicação e persistência rodam contra PostgreSQL real, em bancos temporários criados a partir das migrações. Nenhum serviço externo é chamado: o provedor é simulado em memória e os avisos de saída vão para um receptor HTTP em 127.0.0.1 que confere a assinatura. Segredos dos testes são gerados em tempo de execução.

| Critério | Teste | Resultado |
|---|---|---|
| Aviso falso, repetido ou fora de ordem não muda estado indevidamente | `op22_webhook_forged_expired_repeated_out_of_order_and_superseded_revision` | Assinatura errada, horário fora da janela e endereço inexistente recebem `webhook_unauthorized` idêntico e não gravam recibo, evento nem assinatura. O mesmo evento repetido devolve `repetido`; com outro conteúdo é recusado. Dois avisos iguais em transações simultâneas: um aplica, o outro é repetição. Aviso de sequência anterior que chega depois fica como `anterior` e a situação não volta. Pedido de outra empresa ou de outra conexão recebe `api_not_found`. |
| Integração de A não consulta dados de B, nem por exportação | `op22_api_isolates_company_released_scope_id_swap_and_rate_limit` | Obra de B, obra de A não liberada e identificador inventado recebem `api_not_found` com a mesma mensagem. A credencial de B não enxerga A. Credencial malformada, de geração anterior ou inventada recebe `api_unauthorized` idêntico. Liberar obra de outra empresa na criação é recusado. A exportação de A não contém identificador nem texto de B, traz manifesto com SHA-256 de cada arquivo e assinatura conferida; B e quem não administra não baixam. A 61ª chamada no minuto recebe `rate_limited`. |
| Assinatura referencia o resumo da revisão e não valida documento substituído | teste de avisos acima e `op22_connection_secret_once_repeat_version_concurrency_and_public_accounts` | Pedido com resumo diferente do da revisão ativa é recusado. Aviso de assinado com resumo de outro arquivo é recusado e não registra assinatura. Depois de revisão nova, a assinatura fica na revisão 1 e a tela mostra "Assinada na revisão 1. A revisão atual é a 2 e não tem esta assinatura."; assinatura tardia da revisão 1 não passa para a 2. |
| Tempo esgotado permite consultar o resultado antes de repetir o efeito | `op22_timeout_looks_up_before_repeat_reconciles_and_blocks_revoked_destination` | Com resposta perdida, a próxima ação é consulta e o provedor recebe um só envio. O banco recusa um segundo envio sem consulta mesmo chamado diretamente. Indisponível e não encontrado na consulta: reenvio com a mesma chave de idempotência. Processo interrompido com chamada em curso vira tentativa sem resposta. A reconciliação aplica o estado do provedor e não volta atrás. Destino revogado antes do envio não recebe nada e a tentativa fica bloqueada. |
| Conexão mostra conta, escopo e situação; segredo fora do front-end e do endereço | teste de conexão acima, HTTP e navegador | O segredo aparece uma vez; a repetição do mesmo envio devolve o recibo sem ele; o banco não guarda o segredo em claro (credencial de API só como resumo). Trocar o segredo invalida o anterior na hora. Versão antiga recebe `version_conflict`; duas suspensões simultâneas da mesma versão: uma passa, a outra conflita. Revogação é definitiva pela regra do banco. Contas e nomes que citam SICOP ou SGPe são recusados. |
| Defesas do banco | `integration_tables_force_rls_refuse_rewrite_and_hide_directory` (persistência) | RLS forçada nas 11 tabelas novas. O papel de execução não tem UPDATE, DELETE nem TRUNCATE, não insere tentativas direto e não acessa fila, diretório de credenciais nem vigia de assinaturas. Nenhuma função nova é executável por PUBLIC. O administrador do banco não apaga histórico. Guardas de imutabilidade nas 8 tabelas de histórico. |
| HTTP | `integration_api_header_only_same_401_404_rate_limit_and_secret_once` | Página com cabeçalhos privados. Origem ausente ou de outro site recebe `origin_invalid`; CSRF errado recebe `csrf_invalid`; nada é criado. Criar responde 200 com o segredo, sem redirecionamento; repetir redireciona sem o segredo; GET e JSON seguintes não o contêm. Sem credencial, com cookie de sessão ou com credencial errada: 401 igual. Credencial no endereço: 400 `api_query_refused`. Obra de outra empresa e identificador inventado: 404 igual. Permissão não concedida: 403. Aviso sem assinatura: 401. Limite: 429 com `Retry-After: 60`, e a credencial verdadeira divide o limite do mesmo prefixo. |
| Navegador | `integrations_journey::integrations_show_secret_once_refuse_public_accounts_and_isolate_by_keyboard` | Por teclado, em 360 e 1.280 pixels. Conta de sistema público recusada com o preenchimento mantido. Segredo mostrado uma vez e fora do endereço; a credencial consulta só a obra liberada, 404 na outra, 400 com parâmetro. Pedido de assinatura pela revisão. Suspensão com histórico e 401 em seguida. Exportação com link e resumo SHA-256. Ao fim, as duas conexões criadas são revogadas pela tela, a credencial recebe 401 e nenhuma conexão fica com a ação Revogar disponível. |

## Provas com a regra desativada

Cópias de segurança no diretório temporário da sessão, restauração por `cp` com caminho completo e conferência do SHA-256. Os testes usam bancos temporários criados e descartados por teste.

**(a) Conferência da assinatura do aviso recebido.** A conferência só existe na aplicação; não há camada de banco para ela. Desativada a chamada a `verify_webhook` em `webhook_receive`. O teste de avisos falhou na própria asserção de recusa do aviso forjado: `unexpected successful authorization`.

| Arquivo | Antes | Desativado | Restaurado |
|---|---|---|---|
| `crates/application/src/auth/organizations/integrations/api.rs` | `638b9e88d40d588b770f79225f784197394b81c11d13268498343e9ff207545b` | `7428546ce0f37220e202eb76826af2419969835cb651e41883950b4c7172b81e` | `638b9e88d40d588b770f79225f784197394b81c11d13268498343e9ff207545b` |

**(b) Isolamento da API por empresa e obra liberada.** Desativadas juntas a conferência das obras liberadas na aplicação e o filtro por empresa nas duas consultas de documentos e assinaturas da persistência. O teste de isolamento falhou na própria asserção de recusa para a obra de B (`Option::unwrap()` em `None` na linha que espera o erro): a consulta passou a responder com sucesso.

Primeira tentativa, descartada: também desligar a RLS das tabelas de documentos por linha acrescentada à 0066. O banco temporário não subiu (tempo esgotado na preparação do teste), antes de chegar à regra; por isso a RLS das tabelas de documentos, criada por migrações anteriores, continuou ligada na prova válida. Com ela ligada, a consulta de documentos de B volta vazia, mas a resposta é sucesso em vez de 404, o que já revela a existência do registro e faz o teste falhar.

| Arquivo | Antes | Desativado | Restaurado |
|---|---|---|---|
| `crates/application/src/auth/organizations/integrations/api.rs` | `638b9e88d40d588b770f79225f784197394b81c11d13268498343e9ff207545b` | `d860c489fbc32a8547acbb5956b6d2967429dca9313917d2524b9627d8e5c2f2` | `638b9e88d40d588b770f79225f784197394b81c11d13268498343e9ff207545b` |
| `crates/persistence/src/integrations.rs` | `29bf5dd433da682753724e6dc6ec4347306d2d3a5ca2aa06227a97827f6199de` | `3089ec49a39e026c6b17eba8ea3e58171ca826b0b5605c0c788242de1c824b63` | `29bf5dd433da682753724e6dc6ec4347306d2d3a5ca2aa06227a97827f6199de` |
| `0066_integracoes_externas.sql` (tentativa descartada) | `008fcb0fff7d9eaa787d4fe994088e51c3064fbc55dc1f3610f0b05090e258f2` | `3c61b69675bda9ae0c9e3c3e86da72a68213138cfea795b37ea66c4e4c664fa3` | `008fcb0fff7d9eaa787d4fe994088e51c3064fbc55dc1f3610f0b05090e258f2` |

Depois das provas, `cargo fmt` reformatou arquivos desta etapa; os SHA-256 finais estão na seção seguinte.

SHA-256 finais, no commit desta etapa:

- `crates/application/src/auth/organizations/integrations/api.rs`: `97582825d4565cca12c390de45d16b84ba6aa5b5155317175377f536a0e43a27`
- `crates/persistence/src/integrations.rs`: `29bf5dd433da682753724e6dc6ec4347306d2d3a5ca2aa06227a97827f6199de`
- `crates/persistence/migrations/0066_integracoes_externas.sql`: `008fcb0fff7d9eaa787d4fe994088e51c3064fbc55dc1f3610f0b05090e258f2`

## Verificação final

Executada em uma passagem, depois da última alteração de código, sobre o commit base `020aecf` mais as alterações desta etapa. Depois dela só mudaram este documento e as capturas, copiadas da própria passagem; `cargo xtask check` foi repetido sobre os documentos finais.

| Comando | Resultado |
|---|---|
| `cargo fmt --all -- --check` | ok |
| `cargo xtask check` | ok |
| `cargo clippy --locked --workspace --all-targets -- -D warnings` | ok |
| `cargo clippy` da interface em wasm32 com a feature `hydrate` | ok |
| `cargo test --locked --workspace` | 557 passaram, 0 falharam, 201 ignorados |
| Testes de persistência ignorados | 53 passaram, 0 falharam |
| Testes de aplicação ignorados, `--test-threads=1` | 114 passaram, 0 falharam |
| Migração do banco de desenvolvimento, com a 0066 | ok |
| `cargo test --locked -p canteiro-api --test auth -- --ignored --test-threads=1` | 12 passaram, 0 falharam |
| `cargo xtask build` e `cargo xtask budget` | WASM 579.453 de 1.048.576 B em Brotli, JS 9.086 de 81.920 B, CSS 12.740 de 61.440 B |
| Passo da integração contínua que compila o verificador independente em WASM | ok, antes dos testes de navegador |
| `cargo test --locked -p canteiro-e2e -- --ignored --nocapture`, sem filtro | 22 passaram, 0 falharam |

## Capturas

| Tela | 360 | 1.280 |
|---|---|---|
| Página inicial, sem conexões | [360](issue-060-069/integracoes-inicio-360.png) | [1.280](issue-060-069/integracoes-inicio-1280.png) |
| Conta de sistema público recusada, com o preenchimento mantido | [360](issue-060-069/integracoes-recusa-sistema-publico-360.png) | [1.280](issue-060-069/integracoes-recusa-sistema-publico-1280.png) |
| Segredo mostrado uma única vez | [360](issue-060-069/integracoes-segredo-unico-360.png) | [1.280](issue-060-069/integracoes-segredo-unico-1280.png) |
| Pedido de assinatura registrado | [360](issue-060-069/integracoes-assinatura-pedida-360.png) | [1.280](issue-060-069/integracoes-assinatura-pedida-1280.png) |
| Conexão suspensa e exportação gerada | [360](issue-060-069/integracoes-exportacao-360.png) | [1.280](issue-060-069/integracoes-exportacao-1280.png) |

Nenhum segredo entra no repositório, nem em imagem. Na captura do segredo, o campo mostra o texto fictício `c360_exemplo_ficticio_mascarado`. A jornada lê e confere o valor real antes (prefixo, ausência no endereço, consulta à API), troca o valor exibido pelo WebDriver logo antes da captura, confere que o campo mostra o texto fictício e que o valor real não está mais na página, e só então captura. A identificação visível da credencial continua aparecendo, porque ela não autentica sozinha. As conexões criadas pela jornada são revogadas ao fim. As conexões deixadas por execuções anteriores na base local de desenvolvimento foram revogadas com motivo registrado.

As capturas das integrações foram geradas de novo por uma execução isolada da jornada (`cargo test --locked -p canteiro-e2e --test measurements -- --ignored integrations`: 1 passou) depois dessa mudança, e conferidas visualmente. A passagem completa seguinte, sem filtro, está registrada em [ISSUE-060](ISSUE-060.md), na seção da segunda revisão.

## Limites e o que não foi provado

Registro original, preservado. Os limites atualizados depois da revisão independente estão na seção seguinte.

- Nenhum provedor real de assinatura, e-mail transacional ou serviço financeiro foi conectado. O contrato de adaptador foi exercitado só pelo provedor simulado e pelo receptor local. E-mail transacional e adaptadores financeiros e documentais da lista de entregas não têm implementação nesta etapa.
- O processo de tarefas em segundo plano não chama o envio nem a reconciliação. As funções existem e são testadas chamadas pelo teste.
- A API é só de leitura. Nenhuma mutação externa foi implementada.
- Não houve revisão adversarial independente desta etapa até este registro.
- Sucesso dos testes não significa aprovação comercial; o aceite da versão publicada pertence à issue 72.

## Revisão independente e correções

Uma revisão adversarial independente desta etapa apontou 1 achado bloqueante (B1), 8 importantes (I1 a I8) e 10 menores (M1 a M10). Cada achado foi conferido no código antes da correção; todos se confirmaram. As mudanças de banco estão na migração nova `0068_revisao_integracoes.sql`; as migrações 0064 a 0067 não foram editadas.

### Achado, correção e teste

| Achado | Correção | Teste |
|---|---|---|
| B1. Envio e reconciliação sem chamador; tela prometia "Aguardando envio" e "Novo envio programado" | `canteiro-jobs` passa a executar a fila de operações externas e a reconciliação. Adaptadores HTTP no crate de tarefas seguem um contrato JSON publicado em [integracoes.md](../integracoes.md): provedor de assinatura genérico (envio com o arquivo da revisão, consulta de resultado e situação) e aviso assinado para sistema documental ou financeiro. Provedor configurado só por `CANTEIRO_SIGNATURE_PROVIDER_URL` e `CANTEIRO_SIGNATURE_PROVIDER_TOKEN`, nunca no repositório. Sem provedor, o formulário vira "Registrar pedido de assinatura" e a situação diz "Envio automático não configurado neste servidor..."; com provedor, "Na fila..." ou "Nova tentativa a partir de" com o horário gravado. E-mail ao responsável quando a operação termina sem sucesso, pela fila e transporte de e-mail existentes (tipo `integration_attention`). | Adaptadores contra servidor falso em 127.0.0.1 (7 testes do crate de tarefas: contrato, cabeçalhos e HMAC, arquivo em base64, 409, 4xx, 429, 5xx, sem servidor, servidor lento, consulta, situação, aviso de saída, endereços internos). `op22_superseded_concurrent_workers_repeated_create_and_mail` (tela sem provedor e e-mail), `op22_delivery_configured_shows_queue_and_next_attempt` (tela com provedor), jornada no navegador. |
| I1. Troca de segredo por outra administradora não reassumia | Responsável passa a ser quem gravou a geração atual do segredo, na aplicação e nas funções do banco (credencial, aviso recebido, fila, reconciliação). A troca de segredo exige papel administrativo também no banco. | `op22_responsible_by_generation_demotion_rotation_reconcile_and_mail`: a segunda administradora rebaixa quem criou; API e aviso recebem 401; ela troca o segredo, a API volta a responder com a credencial nova, a antiga não, e o responsável mostrado é ela. |
| I2. Aviso recebido e reconciliação ignoravam responsável rebaixado | Conferência do responsável administrador em `webhook_connection`, no recebimento, em `start_external_attempt` (tentativa bloqueada), no registro de pedido novo e em `claim_signature_check`. | Mesmo teste: depois do rebaixamento, pedido na fila fica `blocked`, nada é consultado (`status_calls` 0), pedido novo é recusado com explicação. |
| I3. Reconciliação consultava conexão suspensa, revogada ou vencida e pedidos encerrados | Só consulta pedido já recebido pelo provedor, de conexão ativa com responsável administrador. Revogada ou vencida encerra a vigilância; suspensa pausa. Operação recusada, bloqueada, substituída ou esgotada encerra a vigilância (gatilho `after_external_attempt`), inclusive as já existentes (bloco da 0068). | Mesmo teste: suspensa não é consultada e recusa aviso; revogada deixa zero vigilâncias abertas. |
| I4. Limite por prefixo contado antes da conferência | Falhas contam depois da conferência, em balde próprio por identificação; sucessos contam por conexão e por empresa. O mesmo para avisos recebidos (falhas por endereço, aceitos por conexão). | `op22_api_isolates_company_released_scope_id_swap_and_rate_limit`: 65 tentativas inválidas com a identificação de uma credencial nova; a credencial verdadeira continua respondendo. HTTP: 429 para as inválidas e 200 para a verdadeira. |
| I5. Teste de fora de ordem passava pelo estado final | Caso novo com pedido em andamento: sequência 5 `sent` e depois 4 `sent`. | `op22_webhook_forged_expired_repeated_out_of_order_and_superseded_revision`: a 4 responde `anterior` e só a 5 fica registrada. |
| I6. Sem espera entre tentativas | Espera gravada com cada tentativa (`retry_after`) e na fila (`available_at`): 30 s, 2 min, 10 min, 30 min, 2 h. A reserva só pega operação pronta. | `op22_timeout_looks_up_before_repeat_reconciles_and_blocks_revoked_destination`: depois de tempo esgotado, a fila não repete de imediato e a espera está gravada; teste de domínio dos intervalos. |
| I7. Exportação montada toda em memória, fora de um retrato único | Leitura em transação própria `REPEATABLE READ, READ ONLY`; estimativa de tamanho antes de montar; acima de 64 MiB nada é gerado e a mensagem informa o tamanho e orienta a exportação assistida. O limite de 64 MiB em memória continua (ver limites). | Teste de exportação existente e teste de lista de permissão. |
| I8. Chamada mais longa que a reserva | Cada chamada externa limitada a 30 s na aplicação (20 s no cliente HTTP), reserva de 2 min; resultado tardio é descartado e registrado no log; constante conferida em tempo de compilação. | Dois processos simultâneos com provedor lento: um só envio (`op22_superseded...`). |
| M1. Documentação diferente do HTTP | Documentação e decisão corrigidas: 413 para corpo grande, 400 para formato ou evento diferente, cabeçalho de evento do aviso de saída igual à chave de idempotência, aviso de saída sem consulta. | Teste HTTP com 413. |
| M2. `Retry-After` fixo e mensagem do login | Espera igual aos segundos que faltam na janela que estourou; mensagem própria da API. | Aplicação (`retry_after` entre 1 e 60, "Aguarde") e HTTP. |
| M3. Lista negra deixava passar `token_hash` | Lista de permissão de tabelas e exclusão de colunas de resumo, segredo, senha, conteúdo cifrado e segundo fator, listadas no dicionário. | `every_company_table_has_an_export_decision` (persistência) e varredura de todas as colunas do ZIP no teste de exportação. |
| M4. Revisão substituída antes do envio era enviada; arquivo não ia ao provedor | O banco e a aplicação conferem a revisão ativa antes do envio; desfecho "Revisão substituída antes do envio; nada foi enviado". O arquivo da revisão vai no envio. | `op22_superseded...`: nenhum envio ao provedor e operação encerrada com esse texto. |
| M5. Dois "Criar" simultâneos davam 503 | Trava por empresa e chave antes da busca da operação, para todos os comandos da tela. | Dois "Criar" simultâneos: mesmo identificador, um repetido, uma conexão. |
| M6. "Consultas hoje" no fuso do servidor | Meia-noite em `America/Sao_Paulo`; rótulo "Consultas hoje, horário de Brasília". | Revisado no código e na captura. |
| M7. Aviso recusado repetido respondia `repetido` | Repetição devolve o desfecho guardado. | Teste de avisos: o segundo envio igual responde `recusado`. |
| M8. SSRF pelo nome | Resolvedor que descarta endereços não públicos, recusa de IP interno na URL, sem redirecionamento e sem proxy no envio de avisos. | `outbound_notice_never_reaches_internal_addresses` e `only_public_addresses_are_reachable`. |
| M9. "Sicoplast" recusado | Recusa por palavra inteira na aplicação e nos CHECK do banco. | Teste de domínio `public_system_is_refused_by_whole_word_only`. |
| M10. Lacunas de teste | Download por membro sem papel administrativo e por administradora sem segundo fator, ambos `integration_manager`; nenhum segredo revelado no ZIP. | Teste de exportação. |

### Provas com a regra desativada

Cópias em `/tmp/claude-0/s/405996446382/scratchpad/s61/proof/`, restauração por `cp` com caminho completo, bancos temporários criados a partir das migrações e descartados por teste. As alterações temporárias da migração valeram só para esses bancos; a base de desenvolvimento não as recebeu.

**I4. Falhas em balde próprio.** A regra existe só na aplicação. Desativada fazendo as falhas contarem no mesmo balde dos sucessos e os sucessos por identificação. O teste falhou na própria asserção da regra: `credencial verdadeira bloqueada por quem só conhece o prefixo: Some("rate_limited")`.

| Arquivo | Antes | Desativado | Restaurado |
|---|---|---|---|
| `crates/application/src/auth/organizations/integrations/api.rs` | `ded535dcb1b01d4e45d247813d3dc333f020e6ae9a7aa2211f4d9b85f139b3c2` | `583f5b038af72c019c7e69f50b221d8ca7d87fe9a54cbe49e44e887d94249ae8` | `ded535dcb1b01d4e45d247813d3dc333f020e6ae9a7aa2211f4d9b85f139b3c2` |

**I5. Sequência anterior não aplicada.** Desativadas juntas a comparação de sequência na aplicação e a guarda de sequência do banco (substituída temporariamente, ao fim da 0068, por versão sem a conferência). O teste falhou na asserção do aviso de sequência 4: `left: "aplicado"`, `right: "anterior"`.

| Arquivo | Antes | Desativado | Restaurado |
|---|---|---|---|
| `crates/application/src/auth/organizations/integrations/api.rs` | `ded535dcb1b01d4e45d247813d3dc333f020e6ae9a7aa2211f4d9b85f139b3c2` | `be8763d7a839f7742b4155c00a0cc9d50c9c6cdf8773184d1854ecec786b8c93` | `ded535dcb1b01d4e45d247813d3dc333f020e6ae9a7aa2211f4d9b85f139b3c2` |
| `crates/persistence/migrations/0068_revisao_integracoes.sql` | `ae783301b92f0674aa9bf6b527604077846ea4ab4b9423728b545a506b5ff164` | `523169ceb7c3f2ebe8e981f57d06116612a9340a0f4af9d876e373cd2f8310c5` | `ae783301b92f0674aa9bf6b527604077846ea4ab4b9423728b545a506b5ff164` |

**I6. Espera entre tentativas.** A regra existe só no banco. Desativadas juntas a gravação da espera e o filtro da reserva por operação pronta. O teste falhou na asserção de que a fila não repete de imediato: `assertion failed: !f.service.external_run_next(&sim, &transport).await.unwrap()`.

| Arquivo | Antes | Desativado | Restaurado |
|---|---|---|---|
| `crates/persistence/migrations/0068_revisao_integracoes.sql` | `ae783301b92f0674aa9bf6b527604077846ea4ab4b9423728b545a506b5ff164` | `e9d0831f12eee8003a3a96e95cd62acafbf75124ee13a9a14abcdc3f83b25bca` | `ae783301b92f0674aa9bf6b527604077846ea4ab4b9423728b545a506b5ff164` |

SHA-256 finais no commit, iguais aos de antes das provas (nenhum `cargo fmt` mexeu nesses arquivos depois):

- `crates/application/src/auth/organizations/integrations/api.rs`: `ded535dcb1b01d4e45d247813d3dc333f020e6ae9a7aa2211f4d9b85f139b3c2`
- `crates/persistence/migrations/0068_revisao_integracoes.sql`: `ae783301b92f0674aa9bf6b527604077846ea4ab4b9423728b545a506b5ff164`

### Verificação final da revisão

Executada em uma passagem, depois da última alteração de código, sobre o commit base `7a153ab` mais as alterações desta revisão. Depois dela só mudaram este documento, a decisão 0003, `integracoes.md` e as capturas, copiadas da própria passagem.

| Comando | Resultado |
|---|---|
| `cargo fmt --all -- --check` | ok |
| `cargo xtask check` | ok (repetido sobre os documentos finais: ok) |
| `cargo clippy --locked --workspace --all-targets -- -D warnings` | ok |
| `cargo clippy` da interface em wasm32 com a feature `hydrate` | ok |
| `cargo test --locked --workspace` | 568 passaram, 0 falharam, 209 ignorados |
| Testes de persistência ignorados | 54 passaram, 0 falharam |
| Testes de aplicação ignorados, `--test-threads=1` | 121 passaram, 0 falharam |
| Migração do banco de desenvolvimento, com a 0068 | ok |
| `cargo test --locked -p canteiro-api --test auth -- --ignored --test-threads=1` | 12 passaram, 0 falharam |
| `cargo xtask build` e `cargo xtask budget` | WASM 579.453 de 1.048.576 B em Brotli, JS 9.086 de 81.920 B, CSS 12.740 de 61.440 B (a tela de integrações é renderizada no servidor; o WASM não mudou) |
| Passo da integração contínua que compila o verificador independente em WASM | ok, antes dos testes de navegador |
| `cargo test --locked -p canteiro-e2e --no-fail-fast -- --ignored --nocapture`, sem filtro | 22 passaram, 0 falharam |

### Capturas

As cinco capturas das integrações foram geradas de novo pela jornada desta passagem, porque a tela mudou (formulário "Registrar pedido de assinatura", situação honesta sem provedor configurado, coluna "Aviso ao responsável" e "Consultas hoje, horário de Brasília"). Os links da seção Capturas acima apontam para os arquivos atualizados. O segredo continua mascarado pelo mesmo procedimento; a identificação visível da credencial e o endereço público de avisos aparecem, porque não autenticam sozinhos. As conexões criadas pela jornada foram revogadas por ela; a base de desenvolvimento foi conferida sem conexão ativa ao fim (7 conexões ativas deixadas por execuções de testes HTTP, todas fictícias, foram revogadas com motivo registrado; 0 ativas depois).

### Limites atualizados

- Nenhum provedor de assinatura nomeado foi contratado, configurado ou testado, e não houve credencial de sandbox. O adaptador segue um contrato genérico publicado e foi testado só contra servidor falso em 127.0.0.1. Escolha do provedor real e verificação contra ele: pendente do responsável pelo produto (decisão 0003).
- Não há adaptador financeiro dedicado; o aviso HTTP assinado é o meio de integração documental e financeira nesta etapa. Se a issue exigir adaptador específico de banco ou ERP, isso depende de decisão do responsável pelo produto.
- O e-mail ao responsável usa o transporte de e-mail existente; sem `CANTEIRO_AUTH_MAIL_CREDENTIAL` nada sai, e nenhum envio real de e-mail foi feito nos testes.
- O processo `canteiro-jobs` com os adaptadores não foi executado ponta a ponta contra o banco; a lógica da fila foi testada pelas funções da aplicação com provedor simulado, e os adaptadores, isoladamente, contra o servidor falso.
- Chamada mais longa que 30 segundos é cortada; não houve teste com espera real de 30 segundos, só a conferência da constante e o teste com provedor lento.
- A exportação continua montada na requisição e guardada no banco, com limite de 64 MiB. Acima disso depende do suporte. A recusa com a estimativa de tamanho não tem teste automatizado com volume real acima de 64 MiB.
- Pedido bloqueado enquanto o responsável não administrava não é reenviado depois da troca de segredo; é preciso pedir de novo.
- A decisão 0003 segue pendente de confirmação do responsável pelo produto. Sucesso dos testes não significa aprovação comercial; o aceite da versão publicada pertence à issue 72.
