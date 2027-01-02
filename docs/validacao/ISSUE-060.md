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

## Segunda revisão independente e correções

A segunda revisão independente, feita sobre as correções da primeira, apontou nove achados (N1 a N9). Todos foram conferidos no código antes da correção e todos se confirmaram. As mudanças de banco estão na migração nova `0067_segunda_revisao_implantacao.sql`; as migrações 0064, 0065 e 0066, já enviadas, não foram alteradas.

| Achado | Correção | Teste |
|---|---|---|
| N1. O teste de M1 não exercitava o gatilho do título: gravava com gatilhos desligados e tomava a trava à mão | Teste novo: título, alocação e vencimento reais gravados com todos os gatilhos ligados, inclusive a conciliação diferida, numa transação que fica aberta. O teste confere em `pg_locks` que essa sessão segura a trava compartilhada do contrato, que a reversão em outra transação fica esperando a trava exclusiva e que, confirmado o título, a reversão é recusada com "título financeiro". A seção antiga, com gatilhos desligados, saiu do teste de I7. | `m1_real_title_insert_takes_the_contract_lock_and_revert_waits_then_refuses` |
| N2. Ordem de travas invertida entre pedido ou versão de medição (contrato, depois obra) e aceite ou reversão (obra, depois contrato), com risco de deadlock | Gatilho `chain_lock_first`, o primeiro em ordem alfabética em pedidos autorizados e versões de medição, toma a fila das medições da obra antes de qualquer trava do contrato. Pedidos de pagamento não têm obra e não entram. A ordem é a mesma nos caminhos conferidos; o teste prova só as duas tabelas do gatilho (ajuste da terceira revisão, T4). | `n2_measurement_acts_take_the_work_queue_before_the_contract_lock`: com a fila da obra presa, um pedido de aprovação de medição válido e uma versão de medição esperam a fila sem segurar a trava do contrato, e quem tem a fila consegue a trava exclusiva do contrato em menos de 3 segundos |
| N3. A mensagem do congelamento oferecia "descarte ou reverta" mesmo quando só uma saída existia, ou nenhuma | Mensagem conforme o estado, igual na aplicação e no banco: lote em conferência, "descarte o lote em conferência"; lote aceito não usado, "reverta a implantação aceita"; lote aceito já usado, explica que não pode mais ser revertida e indica suplemento formal. Função `implantation_revertible` no banco. O congelamento continua depois da primeira medição (opção restritiva, pendente, decisão 0002). | `med04_live_batch_freezes_global_plan_in_application_and_database`, nos três estados, pela aplicação e por inserção direta |
| N4. O ramo "aprovar cronograma com outra decomposição" não tinha teste | Teste novo em contrato por preço global, com cronograma proposto usando a decomposição 2 e lote carregado com a 1. | `med04_global_schedule_approval_frozen_and_future_plan_change_blocks_load`: aprovação pela aplicação e inserção direta no banco recusadas com a saída "descarte o lote em conferência" |
| N5. Cronograma aprovado com vigência futura e outra decomposição deixava carregar; na data, pré-aditivo e reprogramação recusariam o saldo | A carga e o aceite são recusados, na aplicação e no gatilho, quando há cronograma aprovado com vigência futura que troca a decomposição. A mensagem dá a data e o caminho. | mesmo teste: carga pela aplicação e carga gravada direto no banco recusadas com "troca a decomposição em DD/MM/AAAA" (a afirmação de que planejamento e pré-aditivo abrem saiu na terceira revisão, T2: a asserção era vazia) |
| N6. Sem teste de pré-aditivo e reprogramação com saldo implantado, nem da recusa da própria aplicação para aditivo e pré-aditivo com lote aberto | Teste novo | `n6_open_batch_blocks_amendments_in_application_and_consumers_use_the_balance`: com lote carregado, aditivo e pré-aditivo recusados pela aplicação com mensagem própria; aceito, o pré-aditivo recusa reduzir abaixo da quantidade implantada e a reprogramação mostra R$ 10,00 executado; revertido, o saldo sai dos dois |
| N7. A decisão dizia que o arquivo de origem era guardado, mas o lote guardava o texto já normalizado | O arquivo enviado é guardado byte a byte; a leitura e o SHA-256 usam o texto com LF. O texto colado no campo da página continua guardado com LF, porque o navegador troca as quebras do campo por CRLF. Decisão 0002 ajustada. | `br27_same_file_reloads_after_discard_or_revert_and_resend_keeps_one_live_batch`: conteúdo CRLF guardado igual ao original, SHA-256 igual ao do texto com LF, e o mesmo texto com LF devolve o mesmo lote |
| N8. Linha recusada por estouro em um total deixava somas parciais nos outros | As três somas são feitas numa cópia e só entram nos totais se todas couberem. | `overflow_in_one_total_keeps_the_refused_line_out_of_every_total` (domínio) |
| N9. Carga registrada por outra pessoa caía na mensagem de "lote vivo" | Mensagem própria: "A carga do lote precisa ser registrada por quem enviou o arquivo." | `med04_global_schedule_approval_frozen_and_future_plan_change_blocks_load`, por inserção direta |

O teste de persistência confere que `chain_lock_first` é o primeiro gatilho nas duas tabelas e que só o papel de execução tem acesso a `implantation_revertible`.

### Provas com a regra desativada

Script e cópias de segurança no diretório temporário da sessão. Cada arquivo foi copiado antes, a regra foi desligada, o teste rodou e o arquivo foi restaurado por `cp` com caminho completo. A migração 0067 alterada só foi aplicada aos bancos temporários que cada teste cria e descarta. Cada teste falhou na asserção da própria regra.

| Prova | O que foi desligado | Resultado |
|---|---|---|
| N1 | Corpo do gatilho `implantation_title_lock` esvaziado por redefinição no fim da 0067 | Falhou na asserção da recusa: a reversão passou (`state: Reverted`) com o título em curso |
| N2 | Corpo de `chain_lock_first` sem a tomada da fila da obra | Falhou na asserção "a gravação segurava a trava do contrato enquanto esperava a fila da obra" |
| N3 | Na aplicação e no banco, a mensagem volta a oferecer sempre "descarte ou reverta", sem o estado usado | Falhou na asserção do lote em conferência: a mensagem oferecia reverter |
| N4 | Guarda da aplicação para cronograma proposto e ramo de aprovação do gatilho | Falhou na asserção da recusa: a aprovação passou (`PlanningReply { version: 1 }`) |
| N5 | Guarda da aplicação para cronograma futuro e ramo do gatilho de carga e aceite | Falhou na asserção da recusa: a carga passou (`state: Loaded`) |
| N6 | Saldo implantado como execução reconhecida no pré-aditivo (aplicação) | Falhou na asserção da recusa: o pré-aditivo abaixo da quantidade implantada foi aberto (`state: Review`) |
| N7 | Aplicação volta a guardar o texto normalizado | Falhou na comparação byte a byte: sem os bytes 13 |
| N8 | Domínio na versão anterior | Falhou: `left: Money(13.34) right: Money(10)` |
| N9 | Mensagem do autor volta a ser a de lote vivo | Falhou: a mensagem foi "Esta obra já tem um lote de implantação em conferência ou aceito" |

| Prova | Arquivo | Antes | Desligado | Restaurado |
|---|---|---|---|---|
| N1 | `0067_segunda_revisao_implantacao.sql` | `2016a229…0efe82f3` | `ef5387b6…1002de` | `2016a229…0efe82f3` |
| N2 | 0067 | `2016a229…0efe82f3` | `38a79ca8…b3be88` | `2016a229…0efe82f3` |
| N3 | aplicação `implantation.rs` | `c7b9ed6b…d4b4701` | `4589201e…32b9efae` | `c7b9ed6b…d4b4701` |
| N3 | 0067 | `2016a229…0efe82f3` | `adbc3f6c…fe440a704` | `2016a229…0efe82f3` |
| N4 | aplicação | `c7b9ed6b…d4b4701` | `d2c4ffa7…ee755ec43` | `c7b9ed6b…d4b4701` |
| N4 | 0067 | `2016a229…0efe82f3` | `6f52d496…1596cf24` | `2016a229…0efe82f3` |
| N5 | aplicação | `c7b9ed6b…d4b4701` | `d1c142c0…126d2c25` | `c7b9ed6b…d4b4701` |
| N5 | 0067 | `2016a229…0efe82f3` | `5c3940e8…3de65` | `2016a229…0efe82f3` |
| N6 | aplicação | `c7b9ed6b…d4b4701` | `1a515052…82ab2b` | `c7b9ed6b…d4b4701` |
| N7 | aplicação | `c7b9ed6b…d4b4701` | `174b4ebf…e1ed` | `c7b9ed6b…d4b4701` |
| N8 | domínio `implantation.rs` | `0918190c…ab11ed` | `62a4015e…4b72` (versão anterior) | `0918190c…ab11ed` |
| N9 | 0067 | `2016a229…0efe82f3` | `1870dce8…302ed47` | `2016a229…0efe82f3` |

SHA-256 completos das versões de referência: aplicação `c7b9ed6b065c8bf27e4f1671da27c69315201de4535716306acbc0d5fd4b4701`; 0067 `2016a2298b4ff580ef00aed6463fd372af0f6a876c38f2aaf3b1328d0efe82f3`; domínio `0918190c1934e1d86c93667e85978f00f7612de822aef1e966839c147fab11ed`. SHA-256 completos dos desligados de N1 e N2: `ef5387b673c1f482dabf3fd583b5da5e9e1c7a5d946589e6e2c1934b6f1002de` e `38a79ca8a2785e8a8a98a4db9ccb76288e80a03cabdaa56fe821329028b3be88`. Nenhum desses arquivos mudou depois das provas.

## Verificação das correções da segunda revisão

Executada em uma passagem, depois da última alteração de código das correções da segunda revisão, sobre o commit base `43ea06c` (#61) mais as alterações desta correção.

| Comando | Resultado |
|---|---|
| `cargo fmt --all -- --check` | ok |
| `cargo xtask check` | ok |
| `cargo clippy --locked --workspace --all-targets -- -D warnings` | ok |
| `cargo clippy` da interface em wasm32 com a feature `hydrate` | ok |
| `cargo test --locked --workspace` | 558 passaram, 0 falharam, 205 ignorados |
| Testes de persistência ignorados | 53 passaram, 0 falharam |
| Testes de aplicação ignorados, `--test-threads=1` | 118 passaram, 0 falharam |
| Migração do banco de desenvolvimento, com a 0067 | ok |
| `cargo test --locked -p canteiro-api --test auth -- --ignored --test-threads=1` | 12 passaram, 0 falharam |
| `cargo xtask build` e `cargo xtask budget` | WASM 579.453 de 1.048.576 B em Brotli, JS 9.086 de 81.920 B, CSS 12.740 de 61.440 B |
| Passo da integração contínua que compila o verificador independente em WASM e roda `wasm-bindgen` | ok, antes dos testes de navegador |
| `cargo test --locked -p canteiro-e2e -- --ignored --nocapture`, sem filtro | 22 passaram, 0 falharam |

As verificações anteriores, sobre os commits base `64d4157` e `905f79e`, estão no histórico deste arquivo. As conexões de integração criadas pela jornada no banco de desenvolvimento local ficaram todas revogadas.

## Terceira revisão e correções

A terceira revisão independente, feita só pela leitura do commit `7a153ab` (correções N1 a N9), não encontrou achado bloqueante. Apontou 1 importante (T1) e 5 menores (T2 a T6). Cada achado foi conferido no código antes da correção; todos se confirmaram. As mudanças de banco estão na migração nova `0069_terceira_revisao_implantacao.sql`; as migrações 0064 a 0068 não foram editadas. As linhas N2 e N5 da tabela da segunda revisão foram ajustadas para não afirmar mais do que foi provado (T2 e T4).

| Achado | Correção | Teste |
|---|---|---|
| T1. A recusa por cronograma futuro que troca a decomposição não dizia a consequência de medir antes da data | Conferido no código: até a data não há como carregar, porque nenhum cronograma novo pode vigorar antes do aprovado e a aprovação exige a decomposição mais recente; a partir da data, a base do contrato usa a decomposição nova e a recusa deixa de valer. A mensagem, igual na aplicação e no banco, diz a data, por que a carga espera, o que fazer a partir dela e que qualquer medição registrada na obra até lá, mesmo um rascunho depois descartado, torna a implantação impossível. No aceite, orienta descartar o lote e carregar de novo a partir da data. A regra continua a mais restritiva; a questão de permitir a implantação quando a obra precisa medir antes da data ficou registrada na decisão 0002 como pendente de confirmação, com as alternativas. | `med04_global_schedule_approval_frozen_and_future_plan_change_blocks_load`: texto exato da carga recusada pela aplicação e pelo banco; texto exato do aceite recusado pela aplicação e por inserção direta no banco, na corrida em que a aprovação do cronograma é confirmada com o lote já carregado (aprovação gravada sem gatilhos só para montar esse estado e apagada em seguida) |
| T2. A asserção "planejamento e pré-aditivo abrem" era vazia: não havia lote aceito naquele ponto | Não há forma honesta de tornar a asserção real sem controlar o relógio: a recusa das telas só aconteceria na data de vigência, e o relógio vem do banco. A asserção saiu do teste e a afirmação saiu da linha N5. | não se aplica |
| T3. `chain_lock_first` serializava a linha inteira em JSONB | A função foi redefinida com as colunas da própria linha (`NEW.tenant_id`, `NEW.contract_id`, `NEW.work_id`, `NEW.action`), que existem nas duas tabelas do gatilho. | `implantation_tables_force_rls_refuse_rewrite_and_guard_new_acts` confere que a função lê as colunas e não usa `to_jsonb`; `n2_measurement_acts_take_the_work_queue_before_the_contract_lock` continua provando a ordem das travas |
| T4. A documentação dizia "em todos os caminhos" e o teste só prova duas tabelas | Texto alinhado na decisão 0002 e na linha N2: a ordem é a mesma nos caminhos conferidos; o teste prova pedidos de medição e versões de medição, e os demais caminhos foram conferidos por leitura do código, sem teste próprio. | não se aplica |
| T5. A função `implantation_plan_versions` ficou sem uso e ainda era exigida e concedida | Função removida do banco na 0069, junto com a consulta sem chamador na persistência, a concessão ao papel de execução no migrador e a exigência na conferência do papel de execução. | o teste de persistência confere que a função não existe mais; a migração do banco de desenvolvimento e a conferência do papel de execução passaram |
| T6. Asserções frouxas no teste N6 | O aditivo, o pré-aditivo com lote em conferência e o pré-aditivo abaixo da execução reconhecida conferem a mensagem exata. Depois da reversão, a mesma redução precisa ser aceita e ir para análise. | `n6_open_batch_blocks_amendments_in_application_and_consumers_use_the_balance` |

### Provas com a regra desativada

Cópias de segurança no diretório temporário da sessão. Cada arquivo foi copiado antes, a regra foi desligada em todas as camadas ao mesmo tempo, o teste rodou e o arquivo foi restaurado por `cp` com caminho completo. A migração 0069 alterada só foi aplicada aos bancos temporários que cada teste cria e descarta.

| Prova | O que foi desligado | Resultado |
|---|---|---|
| T1, aplicação e banco | Mensagem da aplicação e do gatilho de carga e aceite de volta ao texto anterior, sem a consequência nem a saída no aceite | Falhou na asserção do texto exato do aceite recusado pela aplicação |
| T1, só banco | Aplicação restaurada, gatilho com o texto anterior | Falhou na asserção do texto exato do aceite inserido direto no banco |
| T3 | Corpo de `chain_lock_first` da 0069 sem a tomada da fila da obra | Falhou na asserção "a gravação segurava a trava do contrato enquanto esperava a fila da obra" |

T2, T4 e T5 não criam regra protegida. T6 só aperta asserções de regras já provadas.

| Prova | Arquivo | Antes | Desligado | Restaurado |
|---|---|---|---|---|
| T1 | aplicação `implantation.rs` | `8df13964…cfd6114f` | `551892a7…411f08ef` | `8df13964…cfd6114f` |
| T1 | 0069 | `67237a20…67134be3` | `95bb63bf…71516160` | `67237a20…67134be3` |
| T3 | 0069 | `67237a20…67134be3` | `ff0eefbb…27d6d5e6` | `67237a20…67134be3` |

SHA-256 completos: aplicação `8df13964da050a894f429559b767e0220f850a81e746e7242d0c8c96cfd6114f`; 0069 `67237a2074ac8f397af4047c7814c9f25fc0f937661b3945116b37ac67134be3`; desligados `551892a7777c627f911df6c0005a674cbcf1ee5ba58fe0a00781fb9c411f08ef` (aplicação, T1), `95bb63bf105626e201c28e974bc2157730911808a87e9b3218edda9471516160` (0069, T1) e `ff0eefbb54b05a961e8adfc952f8742566ded44acefb99e0539f064227d6d5e6` (0069, T3). Nenhum desses arquivos mudou depois das provas.

### Verificação

Executada em uma passagem, depois da última alteração de código destas correções, sobre o commit base `9d29990` (#61) mais as alterações desta correção.

| Comando | Resultado |
|---|---|
| `cargo fmt --all -- --check` | ok |
| `cargo xtask check` | ok |
| `cargo clippy --locked --workspace --all-targets -- -D warnings` | ok |
| `cargo clippy` da interface em wasm32 com a feature `hydrate` | ok |
| `cargo test --locked --workspace` | 568 passaram, 0 falharam, 209 ignorados |
| Testes de persistência ignorados | 54 passaram, 0 falharam |
| Testes de aplicação ignorados, `--test-threads=1` | 121 passaram, 0 falharam |
| Migração do banco de desenvolvimento, com a 0069 | ok |
| `cargo test --locked -p canteiro-api --test auth -- --ignored --test-threads=1` | 12 passaram, 0 falharam |
| `cargo xtask build` e `cargo xtask budget` | WASM 579.453 de 1.048.576 B em Brotli, JS 9.086 de 81.920 B, CSS 12.740 de 61.440 B |
| Passo da integração contínua que compila o verificador independente em WASM e roda `wasm-bindgen` | ok, antes dos testes de navegador |
| `cargo test --locked -p canteiro-e2e -- --ignored --nocapture`, sem filtro | 22 passaram, 0 falharam |

Nenhuma tela mudou de estrutura: só o texto da recusa por cronograma futuro, que aparece como mensagem de erro da carga e do aceite. Por isso as capturas não foram refeitas. Esse texto não tem teste no navegador nem por HTTP.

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
- O congelamento da decomposição e a recusa por cronograma futuro foram testados em contrato por preço global na aplicação e por inserção direta no banco. Não há teste no navegador nem por HTTP desses dois caminhos.
- A recusa por cronograma futuro com outra decomposição e a continuação do congelamento depois da primeira medição são opções restritivas pendentes de confirmação (decisão 0002).
- O SHA-256 do lote é o do texto com LF: para um arquivo com CRLF, ele não coincide com o `sha256sum` do arquivo guardado.
- Os testes usam dados fictícios. Não houve ensaio com dados reais de cliente.
- A recusa por cronograma futuro deixa sem implantação a obra que precisa medir antes da data de vigência. Essa é a opção mais restritiva, pendente de confirmação, com alternativas registradas na decisão 0002.
- A ordem das travas é provada por teste só em pedidos de medição e versões de medição; os demais caminhos foram conferidos por leitura.
- A aprovação comercial continua pendente. Três revisões independentes foram feitas; as correções da terceira foram verificadas pelo mesmo agente que as implementou, e uma revisão independente dessas correções ainda não foi feita.
