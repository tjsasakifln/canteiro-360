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

- Nenhum provedor real de assinatura, e-mail transacional ou serviço financeiro foi conectado. O contrato de adaptador foi exercitado só pelo provedor simulado e pelo receptor local. E-mail transacional e adaptadores financeiros e documentais da lista de entregas não têm implementação nesta etapa.
- O processo de tarefas em segundo plano não chama o envio nem a reconciliação. As funções existem e são testadas chamadas pelo teste.
- A API é só de leitura. Nenhuma mutação externa foi implementada.
- Não houve revisão adversarial independente desta etapa até este registro.
- Sucesso dos testes não significa aprovação comercial; o aceite da versão publicada pertence à issue 72.
