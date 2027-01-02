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
| Truncagem diferente conserva o valor e a diferença fica explícita | `med04_truncated_history_keeps_informed_value_and_first_measurement_charges_only_increment` (aplicação, PostgreSQL real) e testes `med04` do domínio | Informado R$ 10,01 contra cálculo R$ 10,00. Diferença de R$ 0,01. O aceite é recusado sem aprovação. Quem carregou não aprova. Depois da aprovação, o valor guardado e exibido continua R$ 10,01. |
| Lote parcial inválido não libera a obra | `br27_invalid_partial_batch_blocks_whole_acceptance_and_repetition_does_not_duplicate` | Linhas recusadas com linha e coluna: linha 5 `referencia`, linha 6 `valor`. O aceite é recusado e a obra continua em implantação, sem data de corte. Enquanto há lote aberto, nenhuma medição é aceita. O descarte preserva as linhas. |
| O aceite não envia, não cobra e não transfere | mesmo teste MED04 | As contagens de saída de mensagens, avisos, títulos e movimentos financeiros ficam iguais antes e depois do aceite. |
| A primeira medição nova parte do acumulado legado | mesmo teste MED04, pelo cálculo e pela gravação reais da medição | O anterior é R$ 10,01 informado. O atual é R$ 30,00 e o período é R$ 19,99. A consolidação concilia. Uma medição dentro da data de corte é recusada. |
| Reenviar a mesma carga não duplica | teste BR27 parcial | O mesmo SHA-256 devolve o mesmo lote. |
| A exportação reconstrói as relações | testes BR27 e jornada no navegador | O CSV traz os identificadores de lote, contrato, obra, linha e serviço, os valores, as recusas e as aprovações. |
| Reverter não destrói fato aprovado | `br27_concurrent_acceptance_other_company_id_swap_role_and_revert` e MED04 | A reversão grava um evento e mantém lote, linhas e histórico. É recusada depois do uso ("já foram usados"). |
| Concorrência, versão antiga, outra empresa, troca de identificador, papel | teste BR27 concorrente e teste BR27 parcial | Em dois aceites simultâneos, um passa e o outro recebe conflito. Repetir a operação devolve `repeated`. Versão antiga gera conflito. Outra empresa e troca de identificador são negadas. Papel sem gestão é negado. O administrador do banco não apaga nem altera o histórico. |
| Defesas do banco | `implantation_tables_force_rls_refuse_rewrite_and_guard_new_acts` (persistência) | As tabelas têm RLS forçada. O papel de execução não tem UPDATE nem DELETE. As funções não são executáveis por PUBLIC. A guarda de atos existe em medições, pedidos, aditivos e pré-aditivos. |
| HTTP | `implantation_routes_enforce_origin_csrf_and_server_authorization` | Página e CSV com cabeçalhos privados. Escopo inventado recebe 403. Origem e CSRF são exigidos nos formulários e no envio de arquivo. Campo extra no envio recebe 400. |
| Navegador | `opening_journey::implantation_blocks_partial_batch_and_keeps_truncated_history_by_keyboard` | Percorrida por teclado em 360 e 1.280 pixels. |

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

## Verificação final

Executada em uma passagem, depois da última alteração, sobre o commit base `905f79e` mais as alterações desta etapa.

| Comando | Resultado |
|---|---|
| `cargo fmt --all -- --check` | ok |
| `cargo xtask check` | ok |
| `cargo clippy --locked --workspace --all-targets -- -D warnings` | ok |
| `cargo clippy` da interface em wasm32 com a feature `hydrate` | ok |
| `cargo test --locked --workspace` | 549 passaram, 0 falharam, 190 ignorados |
| Testes de persistência ignorados | 52 passaram, 0 falharam |
| Testes de aplicação ignorados | 106 passaram, 0 falharam |
| Migração do banco de desenvolvimento | ok |
| `cargo test --locked -p canteiro-api -- --ignored --test-threads=1` | 11 passaram, 0 falharam |
| `cargo xtask build` e `cargo xtask budget` | WASM 579.707 de 1.048.576 B em Brotli, JS 9.086 de 81.920 B, CSS 12.740 de 61.440 B |
| `cargo test --locked -p canteiro-e2e -- --ignored --nocapture`, sem filtro | 21 passaram, 0 falharam |

O verificador independente em WASM é compilado pela integração contínua em um passo separado do `xtask build`. Neste ambiente ele foi compilado localmente com o mesmo comando antes dos testes de navegador. Sem isso, o teste `independent_vectors_match_native_and_real_browser_wasm` não encontra o módulo.

## Capturas

| Tela | 360 | 1.280 |
|---|---|---|
| Carga | [360](issue-060-069/implantacao-carga-360.png) | [1.280](issue-060-069/implantacao-carga-1280.png) |
| Formato recusado, com o texto preservado | [360](issue-060-069/implantacao-recusa-formato-360.png) | [1.280](issue-060-069/implantacao-recusa-formato-1280.png) |
| Lote parcial bloqueado | [360](issue-060-069/implantacao-lote-parcial-bloqueado-360.png) | [1.280](issue-060-069/implantacao-lote-parcial-bloqueado-1280.png) |
| Diferença aguardando aprovação | [360](issue-060-069/implantacao-diferenca-pendente-360.png) | [1.280](issue-060-069/implantacao-diferenca-pendente-1280.png) |
| Aceita | [360](issue-060-069/implantacao-aceita-360.png) | [1.280](issue-060-069/implantacao-aceita-1280.png) |

## Limites

- A autorização é a mais restritiva e está pendente de confirmação do responsável pelo produto.
- Serviços por incidência percentual não são importados. O lote é recusado com explicação.
- O saldo de implantação entra nestes pontos:
  - no cálculo da medição;
  - na gravação;
  - na consolidação.

  Ainda não é considerado nestes pontos:
  - na memória de reprogramação do planejamento;
  - no último retrato de pré-aditivo;
  - na última medição usada na entrega;
  - no resumo da página de medições.

  Esses pontos mostram o que foi medido no próprio sistema.
- A guarda de atos na aplicação cobre medições. Pedidos, aditivos e pré-aditivos são bloqueados pelo gatilho do banco, com mensagem genérica de recusa.
- O tratamento do reajuste informado nos totais anteriores da primeira consolidação é uma decisão de produto registrada na decisão 0002.
- Documentos históricos são só referência por SHA-256. O arquivo não é importado pelo lote.
- Quando o envio é recusado, o navegador não preserva o arquivo escolhido. O texto colado, a justificativa e os campos são preservados.
- Em 360 pixels, as tabelas de serviços e de linhas rolam na horizontal.
- Os testes usam dados fictícios. Não houve ensaio com dados reais de cliente.
- A revisão adversarial independente e a aprovação comercial continuam pendentes. Esta verificação foi feita pelo próprio agente que implementou a etapa.
