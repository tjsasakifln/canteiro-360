# Issue 60: implantação assistida de obra existente

Proposta para a etapa [60](../issues/060.md), regras MED04 e BR27. A autorização segue a [decisão 0002](../decisoes/0002-implantacao-assistida.md), que ainda aguarda confirmação do responsável pelo produto.

## Onde conferir

Em **Privado → Implantação de obra existente** (`/privado/implantacao`) o trabalho segue em etapas:

1. **Carregar o arquivo.** Envio de arquivo ou texto colado no formato `canteiro-implantacao/1`.
2. **Conferir com o contrato.**
3. **Aprovar diferenças**, feita por outra pessoa.
4. **Aceitar**, ou então reverter ou descartar o lote.

A exportação de controle (CSV) fica no próprio lote.

## Critérios e testes

| Critério | Teste | Resultado |
|---|---|---|
| Truncagem diferente conserva o valor e a diferença fica explícita | `med04_truncated_history_keeps_informed_value_and_first_measurement_charges_only_increment` (aplicação, PostgreSQL real) e testes `med04` do domínio | Informado R$ 10,01 contra cálculo R$ 10,00. Diferença de R$ 0,01. O aceite é recusado sem aprovação. Quem carregou não aprova, mesmo com alçada de aprovação de medição, e a recusa vem da separação de funções (`SameActor`), não da falta de permissão; o gatilho do banco recusa a mesma aprovação inserida direto. Depois da aprovação, o valor guardado e exibido continua R$ 10,01. |
| Lote parcial inválido não libera a obra | `br27_invalid_partial_batch_blocks_whole_acceptance_and_repetition_does_not_duplicate` | Linhas recusadas com linha e coluna: linha 5 `referencia`, linha 6 `valor`. O aceite é recusado e a obra continua em implantação, sem data de corte. Enquanto há lote aberto, nenhuma medição é aceita. O descarte preserva as linhas. |
| O aceite não envia, não cobra e não transfere | mesmo teste MED04 | As contagens de saída de mensagens, avisos, títulos e movimentos financeiros ficam iguais antes e depois do aceite. |
| A primeira medição nova parte do acumulado legado | mesmo teste MED04, pelo cálculo e pela gravação reais da medição | O anterior é R$ 10,01 informado. O atual é R$ 30,00 e o período é R$ 19,99. A consolidação concilia. Uma medição dentro da data de corte é recusada. |
| Reenviar a mesma carga não duplica, e o arquivo volta depois de descarte ou reversão | teste BR27 parcial e `br27_same_file_reloads_after_discard_or_revert_and_resend_keeps_one_live_batch` | O mesmo SHA-256 devolve o mesmo lote vivo. Depois do descarte e depois da reversão, o mesmo conteúdo gera lote novo. Dois envios simultâneos do mesmo arquivo devolvem um só lote vivo. O conteúdo com CRLF é o mesmo lote. |
| A exportação reconstrói as relações | testes BR27 e jornada no navegador | O CSV traz os identificadores de lote, contrato, obra, linha e serviço, os valores, as recusas e as aprovações. |
| Reverter não destrói fato aprovado | `br27_concurrent_acceptance_other_company_id_swap_role_and_revert` e MED04 | A reversão grava um evento e mantém lote, linhas e histórico. É recusada depois de qualquer medição, ainda que rascunho, e depois de título financeiro, pedido ou aditivo posteriores ao aceite, com a mensagem que nomeia o ato. |
| Concorrência, versão antiga, outra empresa, troca de identificador, papel | teste BR27 concorrente e teste BR27 parcial | Em dois aceites simultâneos, um passa e o outro recebe conflito. Repetir a operação devolve `repeated`. Versão antiga gera conflito. Outra empresa e troca de identificador são negadas. Papel sem gestão é negado. O administrador do banco não apaga nem altera o histórico. |
| Defesas do banco | `implantation_tables_force_rls_refuse_rewrite_and_guard_new_acts` (persistência) | As tabelas têm RLS forçada. O papel de execução não tem UPDATE nem DELETE. As funções não são executáveis por PUBLIC. A guarda de atos existe em medições, pedidos, aditivos e pré-aditivos. |
| HTTP | `implantation_routes_enforce_origin_csrf_and_server_authorization` | Página e CSV com cabeçalhos privados. Escopo inventado recebe 403. Origem e CSRF são exigidos nos formulários e no envio de arquivo. Campo extra no envio recebe 400. |
| Navegador | `opening_journey::implantation_blocks_partial_batch_and_keeps_truncated_history_by_keyboard` | Percorrida por teclado em 360 e 1.280 pixels. O mesmo arquivo volta como lote novo depois do descarte. A página de medições mostra o acumulado vindo da implantação aceita. |

## Provas com a regra desativada

Cada prova usou cópia de segurança, restauração por `cp` e conferência do SHA-256.

**(a) Bloqueio do lote parcial.**

- Desativado `acceptance()` no domínio (`crates/domain/src/implantation.rs`).
- Desativada também a conferência de linhas válidas no gatilho de aceite da migração 0064. A migração alterada foi aplicada só aos bancos temporários que o teste cria e descarta. O banco de desenvolvimento não recebeu a versão alterada.
- Resultado: o teste BR27 parcial falhou na própria asserção de recusa do aceite. A mensagem foi `unwrap_err() on an Ok value: ImplantationReceipt { ..., state: Accepted }`.
- Com a migração restaurada e o domínio ainda desativado, o teste também falhou, pela ausência do aviso de bloqueio.

| Arquivo | Antes | Desativado | Restaurado |
|---|---|---|---|
| `crates/domain/src/implantation.rs` | `c9848cdb5b9c94bbfe2c7343d2d475ea7044024a6aa0e23caef68f7cabc56977` | `bbf7a7345bcf8ea684a2324092b337dcc0cb3caac4bd8373e83237fa2ff0bdf0` | `c9848cdb5b9c94bbfe2c7343d2d475ea7044024a6aa0e23caef68f7cabc56977` |
| `0064_implantacao_assistida.sql` | `93535011ea535da5083b9f0113b21baa613f590414b6cd00095d66e026322e60` | `3625cd8d02f3f1a3479170ac873327d21043d7ad0d74a4a522adb90ddbfde698` | `93535011ea535da5083b9f0113b21baa613f590414b6cd00095d66e026322e60` |

**(b) Acumulado legado como anterior da primeira medição.**

- `opening()` e `opening_totals()` passaram a devolver `None`.
- Resultado: o teste MED04 falhou em `previous_amount`, com `left: 0`, `right: 10.01`.

| Arquivo | Antes | Desativado | Restaurado |
|---|---|---|---|
| `crates/application/src/auth/organizations/implantation.rs` | `a3790c86e8fcbd1f7ba4f08b576efe8502ffe11a5b3ff712be4eee540320c934` | `d6fc5cbf64bb21a53e2f1f582db11f4682bf67d6b10db59d6a85ee2fccc31ae7` | `a3790c86e8fcbd1f7ba4f08b576efe8502ffe11a5b3ff712be4eee540320c934` |

## Revisão independente e correções

A revisão adversarial independente da etapa apontou sete achados importantes (I1 a I7) e nove menores (M1 a M9). Todos foram conferidos no código antes da correção; todos se confirmaram. M1 era uma corrida plausível e se confirmou com teste de duas transações. As mudanças de banco estão na migração nova `0065_revisao_implantacao.sql`; a migração 0064, já enviada, não foi alterada.

| Achado | Correção | Teste |
|---|---|---|
| I1. O mesmo arquivo não voltava depois de descarte ou reversão | A busca por SHA-256 só devolve lote vivo. A unicidade por SHA-256 saiu do banco; a guarda da carga, sob a trava da obra, impede dois lotes vivos. | `br27_same_file_reloads_after_discard_or_revert_and_resend_keeps_one_live_batch` |
| I2. O teste "quem carregou não aprova" passava por falta de permissão | O autor do lote recebe alçada de aprovação de medição; a recusa conferida é a de separação de funções, com a mensagem exata. Inserção direta da aprovação pelo mesmo autor é recusada pelo gatilho do banco. | teste MED04 |
| I3. O aceite não congelava a decomposição | Com lote carregado, conferido ou aceito, nova decomposição e aprovação de cronograma com outra decomposição são recusadas, na aplicação e no banco. Registrado na decisão 0002 como pendente de confirmação. | `med04_live_batch_freezes_global_plan_in_application_and_database` |
| I4. O saldo não chegava a outros consumidores do acumulado | Resumo da página de medições, memória de reprogramação e pré-aditivo usam o saldo aceito enquanto não há medição definitiva. A entrega mostra aviso. | `med04_negative_difference_and_informed_adjustment_reach_first_consolidation` (página de medições) e jornada no navegador |
| I5. A documentação dizia que o período era "só o acréscimo" | O cálculo não mudou (coerente com MED04). A decisão 0002 explica que a diferença aprovada entra no período. A tela de cálculo mostra que o anterior vem do valor informado e explica o efeito. | mesmo teste: informado R$ 9,99, atual R$ 30,00, período R$ 20,01 |
| I6. Reajuste informado sem teste de ponta a ponta | Teste novo | mesmo teste: reajuste R$ 0,50 entra no acumulado anterior da prévia de consolidação (R$ 10,49); base R$ 20,01; acumulado R$ 30,50; a consolidação conclui |
| I7. Guardas do banco sem teste de comportamento | A aplicação recusa pedido, aditivo e pré-aditivo com lote aberto, com mensagem própria. Testes do gatilho por inserção direta, e da reversão depois de título, pedido e aditivo. | `br27_open_batch_blocks_acts_and_posterior_acts_stop_revert` |
| M1. Corrida entre reversão e pedido ou título | Aceite e reversão tomam a trava exclusiva do contrato; títulos do contrato passam a tomar a trava compartilhada, como pedidos, aditivos e planos já tomavam. | mesmo teste: título em curso em outra transação; a reversão espera e é recusada com "título financeiro" |
| M2. Mensagem de reversão imprecisa | A mensagem diz que há medição registrada, ainda que rascunho ou descartada. A aplicação nomeia título financeiro, pedido ou aditivo. A ajuda cita todos. | testes MED04 e I7 |
| M3. CSV | Neutraliza também tabulação e retorno de carro iniciais; a detecção de número usa dígitos, sem `f64`. | `spreadsheet_formulas_are_neutralised_but_numbers_stay_numbers` |
| M4. SHA diferente entre colar e enviar | A aplicação normaliza CRLF para LF antes da leitura e do SHA-256, em qualquer canal. | teste I1 (conteúdo com CRLF devolve o mesmo lote) |
| M5. Lotes além de 50 | A lista mostra 50 com aviso; o lote escolhido fora da lista é buscado pelo identificador no escopo. | sem teste automatizado com mais de 50 lotes |
| M6. SHA-256 completo na tela | A tela mostra o código de conferência abreviado; o completo fica na exportação. | jornada no navegador |
| M7. HTTP sem caminho de sucesso | Não corrigido; coberto por aplicação e navegador. | limite registrado |
| M8. Soma que escondia estouro | Estouro no total de controle recusa a linha. | `control_total_overflow_rejects_the_line_instead_of_hiding_the_value` (domínio) |
| M9. Troca de identificador na mesma empresa | Teste novo: lote de outra obra da mesma empresa com o escopo desta obra é negado na ação, na página e na exportação. | teste I1 |

### Provas com a regra desativada

Script e cópias de segurança no diretório temporário da sessão. Cada arquivo foi copiado antes, a regra foi desligada em todas as camadas juntas, o teste rodou, e o arquivo foi restaurado por `cp` com caminho completo. A migração 0065 alterada foi aplicada só aos bancos temporários que cada teste cria e descarta. Os SHA-256 restaurados conferem com os de antes. Depois das provas, `cargo fmt` reformatou duas linhas de `implantation.rs` da aplicação e uma do domínio, sem mudança de conteúdo; os SHA-256 finais estão abaixo da tabela.

| Prova | O que foi desligado | Resultado |
|---|---|---|
| I1 unicidade de lote vivo | Na aplicação, o reaproveitamento por SHA-256 e a recusa de segundo lote vivo; no banco, a guarda de carga da 0065 | Falhou na asserção do reenvio simultâneo: `left == right`, dois lotes diferentes |
| I1 reabertura | Voltou o comportamento anterior: busca por SHA-256 em qualquer situação e unicidade no banco | Falhou na asserção `second.batch != first.batch`: o descarte devolvia o mesmo lote |
| I3 congelamento | Guarda da aplicação e gatilho da 0065 | Falhou na asserção da recusa própria: a mensagem foi a de outra regra ("Configure etapas apenas para uma empreitada por preço global") |
| M1 trava | Trava exclusiva do contrato no aceite e na reversão, na aplicação e no gatilho | Falhou na asserção da recusa: a reversão passou (`state: Reverted`) com título em curso |
| (a) banco isolado, domínio ligado | Conferência de linhas válidas no gatilho de aceite (redefinido na 0065) | O teste BR27 parcial passou: o domínio e a aplicação recusam sozinhos |
| (a) domínio desligado, banco ligado | `acceptance()` do domínio | O aceite continuou recusado com mensagem de linha recusada, agora pelo gatilho; o teste falhou adiante, no aviso de bloqueio da tela, que vem do domínio |

| Prova | Arquivo | Antes | Desligado | Restaurado |
|---|---|---|---|---|
| I1 unicidade | aplicação `implantation.rs` | `c7d1a5cc…9242b9` | `b104472f…31b2` | `c7d1a5cc…9242b9` |
| I1 unicidade | `0065_revisao_implantacao.sql` | `d0e6670b…1a1e1b` | `11af9170…1033e` | `d0e6670b…1a1e1b` |
| I1 reabertura | persistência `implantation.rs` | `af481882…206a1d17` | `b382f6bf…204b617b` | `af481882…206a1d17` |
| I1 reabertura | `0065_revisao_implantacao.sql` | `d0e6670b…1a1e1b` | `24650b15…72adbb` | `d0e6670b…1a1e1b` |
| I3 | aplicação `implantation.rs` | `c7d1a5cc…9242b9` | `bd879c62…f64446c` | `c7d1a5cc…9242b9` |
| I3 | `0065_revisao_implantacao.sql` | `d0e6670b…1a1e1b` | `0093100b…c7cfe91` | `d0e6670b…1a1e1b` |
| M1 | aplicação `implantation.rs` | `c7d1a5cc…9242b9` | `95e90979…8901fc6b` | `c7d1a5cc…9242b9` |
| M1 | `0065_revisao_implantacao.sql` | `d0e6670b…1a1e1b` | `6b0b2a6c…2b78d` | `d0e6670b…1a1e1b` |
| (a) banco | `0065_revisao_implantacao.sql` | `d0e6670b…1a1e1b` | `1162bd39…b35596f` | `d0e6670b…1a1e1b` |
| (a) domínio | domínio `implantation.rs` | `c65ed6a2…de6e3c17` | `4e34603a…caaf9525` | `c65ed6a2…de6e3c17` |

SHA-256 completos das versões de referência das provas: aplicação `c7d1a5cc3551e7a4023b76126e63eed6521fcec8878e577b1bae64039b9242b9`; 0065 `d0e6670b915c120559006e3f467185af6f1e40877791f1dbb30ccef2756a1e1b`; domínio `c65ed6a22a6761a14aad4b8d142a52319604eb17e092d8b344704745de6e3c17`; persistência `af481882f326938f51b344662d69649aa23e135d3725592f16a5b460206a1d17`. Depois do `cargo fmt`: aplicação `bb73a06d14d47299681ce2476e3626e2995ee264aeb164ddd66903439bc768a7`; domínio `62a4015eaa9b8ecfe472678cab0df367b84ea695234b28e3d3e01fcb37e84b72`.

## Verificação final

Executada em uma passagem, depois da última alteração de código das correções da revisão, sobre o commit base `64d4157` mais as alterações desta correção.

| Comando | Resultado |
|---|---|
| `cargo fmt --all -- --check` | ok |
| `cargo xtask check` | ok |
| `cargo clippy --locked --workspace --all-targets -- -D warnings` | ok |
| `cargo clippy` da interface em wasm32 com a feature `hydrate` | ok |
| `cargo test --locked --workspace` | 551 passaram, 0 falharam, 194 ignorados |
| Testes de persistência ignorados | 52 passaram, 0 falharam |
| Testes de aplicação ignorados, `--test-threads=1` | 110 passaram, 0 falharam |
| Migração do banco de desenvolvimento, com a 0065 | ok |
| `cargo test --locked -p canteiro-api -- --ignored --test-threads=1` | 11 passaram, 0 falharam |
| `cargo xtask build` e `cargo xtask budget` | WASM 579.707 de 1.048.576 B em Brotli, JS 9.086 de 81.920 B, CSS 12.740 de 61.440 B |
| Passo da integração contínua que compila o verificador independente em WASM | ok, antes dos testes de navegador |
| `cargo test --locked -p canteiro-e2e -- --ignored --nocapture`, sem filtro | 21 passaram, 0 falharam |

A verificação anterior, sobre o commit base `905f79e`, teve 549 testes no workspace, 106 de aplicação e os mesmos números nos demais grupos.

## Capturas

| Tela | 360 | 1.280 |
|---|---|---|
| Carga | [360](issue-060-069/implantacao-carga-360.png) | [1.280](issue-060-069/implantacao-carga-1280.png) |
| Formato recusado, com o texto preservado | [360](issue-060-069/implantacao-recusa-formato-360.png) | [1.280](issue-060-069/implantacao-recusa-formato-1280.png) |
| Lote parcial bloqueado | [360](issue-060-069/implantacao-lote-parcial-bloqueado-360.png) | [1.280](issue-060-069/implantacao-lote-parcial-bloqueado-1280.png) |
| Diferença aguardando aprovação | [360](issue-060-069/implantacao-diferenca-pendente-360.png) | [1.280](issue-060-069/implantacao-diferenca-pendente-1280.png) |
| Aceita | [360](issue-060-069/implantacao-aceita-360.png) | [1.280](issue-060-069/implantacao-aceita-1280.png) |
| Página de medições com o acumulado da implantação aceita | [360](issue-060-069/implantacao-medicoes-saldo-360.png) | [1.280](issue-060-069/implantacao-medicoes-saldo-1280.png) |

As capturas foram refeitas na verificação das correções. A tela de cálculo da medição e a situação da entrega ganharam textos novos para o saldo da implantação, mas não têm captura nesta etapa: a jornada no navegador não cria medição depois da implantação nem abre a entrega.

## Limites

- A autorização e o congelamento da decomposição são as opções mais restritivas e estão pendentes de confirmação do responsável pelo produto (decisão 0002).
- Serviços por incidência percentual não são importados. O lote é recusado com explicação.
- O saldo de implantação entra no cálculo, na gravação e na consolidação da medição, no resumo da página de medições, na memória de reprogramação do planejamento e no pré-aditivo, enquanto não há medição definitiva.
- A situação da entrega da obra ainda não usa o saldo de implantação. Ela mostra o aviso de que os valores do sistema anterior só aparecem ali depois da primeira medição.
- O formato de implantação não traz avanço físico em percentual. O avanço físico da obra continua vindo só do que é registrado no Canteiro 360.
- O tratamento do reajuste informado nos totais anteriores da primeira consolidação é uma decisão de produto registrada na decisão 0002.
- Documentos históricos são só referência por SHA-256. O arquivo não é importado pelo lote.
- Quando o envio é recusado, o navegador não preserva o arquivo escolhido. O texto colado, a justificativa e os campos são preservados.
- Em 360 pixels, as tabelas de serviços e de linhas rolam na horizontal.
- A lista de lotes mostra os 50 mais recentes, com aviso quando há mais. Um lote mais antigo continua acessível pelo endereço com o identificador do lote e pela exportação; esse acesso não tem teste automatizado com mais de 50 lotes.
- Os testes HTTP não percorrem carga, conferência e aceite com sucesso; esse caminho é coberto pela aplicação e pelo navegador.
- O congelamento da decomposição foi testado em contrato por preço unitário, pela guarda da aplicação, e por inserção direta no banco. Não houve teste de ponta a ponta com contrato por preço global e cronograma aprovado depois da implantação.
- Os testes usam dados fictícios. Não houve ensaio com dados reais de cliente.
- A aprovação comercial continua pendente. A revisão independente foi feita; as correções desta seção foram verificadas pelo mesmo agente que as implementou, e uma nova revisão independente das correções ainda não foi feita.
