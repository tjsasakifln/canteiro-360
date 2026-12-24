# Validação da issue #17

## Objeto

Composições, insumos, BDI e incidências: conjuntos de parâmetros versionados, composições com revisões, componentes de catálogo, equipe, transporte por fórmula, incidências e outras composições, custo informado, prévia e cálculo registrado por conjunto, comparação entre conjuntos, dependentes e usos de um código. Inclui:
- a migração `0028_compositions.sql` e os GRANTs em `migration.rs`;
- o domínio `canteiro_domain::composition` e o tipo `Coefficient` em `decimal.rs`;
- os contratos `canteiro_contracts::compositions`;
- a persistência `canteiro_persistence::compositions`;
- o serviço de aplicação `organizations/compositions.rs`;
- as rotas `/api/composicoes/contexto` e `/api/composicoes/comando`;
- a tela `/composicoes`, o link no menu e `style/compositions.css`.

Origem das regras: ORC14, ORC16, ORC17 e ORC18 (SIC-001), conforme a matriz; fórmulas, faixas, papéis e versões são decisões do produto em [0015](../decisoes/0015-composicoes-precos.md), pendentes de confirmação, com a política `C360-PRECO-1` em [calculos.md](../regras/calculos.md), §3.1. Guia em [composições e preços](../composicoes-precos.md).

Base: `7a2e5c7` (correção da revisão 015), em [base-commit.txt](issue-017/local/base-commit.txt). O objeto testado é a árvore de trabalho sobre essa base, integrada no commit seguinte do ramo `claude/charming-curie-n1nhbt`. Todos os números abaixo vêm da rodada final de gates sobre essa árvore, registrada em [resumo.txt](issue-017/local/resumo.txt), salvo onde indicado.

## Critérios de aceite

| Critério | Onde é verificado |
|---|---|
| Custo 100 com BDI 20% e desconto 10% resulta PU 108 | Domínio `p1_to_p4_price_follows_the_policy_and_identifies_free_items` (108, incorporado 90). Banco `published_revisions_and_calculations_never_change_and_price_follows_the_policy`: o cálculo só é aceito com PU 108,000000, também por SQL direto do papel de execução. Aplicação `composition_price_cycle_incidence_unit_and_ranges_follow_the_policy`: publicar grava `108.000000` e a mensagem mostra "PU R$ 108,000000". Navegador: 110 com BDI 20% e desconto 10% mostra R$ 118,800000 |
| A depende de B que depende de A é rejeitada com o caminho | Domínio `g1_to_g5_cycles_are_refused_with_the_path_and_diamonds_accepted`. Banco `cycles_are_refused_also_between_two_transactions_and_used_compositions_stay`: ciclo direto e por intermediária recusados; duas transações simultâneas D → E e E → D, só uma grava. Aplicação: "A → B → A" e "A → A"; dois rascunhos salvos ao mesmo tempo que formariam ciclo, um passa e o outro recebe `composition_cycle` ou `composition_refused`. Navegador: a mensagem mostra "A → B → A" e o componente digitado continua no campo |
| Incidência 10% sobre base 100 gera 10, sem incluir a própria incidência | Domínio `i1_to_i4_incidence_has_a_declared_base_without_itself`. Banco: base com a própria posição ou com a categoria Incidência recusada. Aplicação: base [1, 2] na linha 2 recusada; base [1] gera R$ 10,000000 e custo 110. Navegador: incidência montada pela tela mostra R$ 10,000000 |
| Unidade diferente exige conversão explícita e não altera preço histórico | Domínio `u1_u2_t1_t2_units_need_explicit_conversion_and_keep_the_physical_value`. Banco: unidade diferente só com conversão registrada para o código; revisão publicada, componentes, parâmetros e cálculo não mudam. Aplicação: 0,002 t de um item em kg com conversão registrada custa 1,000000 e a memória mostra o fator; m³ sem conversão é recusado; nova revisão de A publicada com preço 129,600000 mantém memória e hash do cálculo da revisão 1 iguais byte a byte (108,000000), e B continua fixada na revisão 1 de A |
| Desconto 150%, coeficiente negativo ou PU negativo recusados; desconto 100% identifica gratuito | Domínio `p5_p6_o1_out_of_range_negative_and_overflow_are_refused`. Banco: faixas e sinais recusados por SQL direto. Aplicação: desconto 150% recusado sem gravar conjunto; coeficiente "-1" e custo informado "-5" recusados; conjunto com desconto 100% registra PU 0,000000 com indicador de gratuito. HTTP: desconto 150% recebe 400 com "entre 0% e 100%" e nada é gravado |

Experiência exigida:
- **Memória legível por categoria:** a tela agrupa as linhas por categoria com subtotal, fórmula, conversão e valor; capturas `published` e `draft-preview`.
- **Custo informado com origem evidente:** faixa "Custo informado" com valor, base e origem; linhas de apoio marcadas "não somado". Aplicação (`informed_text`, nenhuma linha somada, PU 54) e navegador (captura `informed`).

Também verificado:
- **Segregação:** quem editou o rascunho não publica, também com as duas permissões (`composition_segregation`); o banco recusa publicador na lista de autores e a remoção de autores. Quem prepara sem revisão recebe `composition_review_denied`; quem só consulta recebe `composition_manage_denied`. Não há delegação de permissões de catálogo.
- **Dois conjuntos:** a mesma composição tem preços distintos com BDI 20%/desconto 10% e com desconto 100%; a tela compara os dois primeiros conjuntos publicados.
- **Comandos** (`composition_commands_check_company_identifier_version_key_race_and_lost_access`):
  - outra empresa, sem permissão, identificador inexistente ou malformado: `composition_unavailable`, a mesma resposta;
  - comando de outra empresa sobre a composição e criação com edição de outra empresa: recusados;
  - versão antiga: `version_conflict`; contexto antigo: `context_changed`;
  - mesma chave: repetição devolve o mesmo resultado sem nova auditoria; mesma chave com outro conteúdo: `operation_key_reused`; sem chave: `operation_key_required`;
  - duas revisoras publicando ao mesmo tempo: uma vence, a outra recebe `version_conflict`, uma só auditoria;
  - permissão retirada e vínculo encerrado: nada é publicado nem lido.
- **Dados pessoais:** quem só consulta não recebe e-mails de autores (aplicação e navegador); quem revisa recebe.
- **Arquivamento com uso:** recusado com a lista ("B: revisão 1 (publicada)").
- **HTTP** (`compositions_http_reads_need_a_session_and_commands_need_origin_csrf_and_key`): sem sessão 401; leitura com `no-store`; inexistente e malformado com a mesma resposta 404; parâmetro desconhecido 400; comando sem CSRF 403, sem chave 400, com campo desconhecido 400; repetição com a mesma chave devolve `replayed` e grava um conjunto; quem preparou recebe 403 ao publicar; comando de outra empresa recebe 404 `composition_unavailable`.
- **Navegador** (`compositions_work_in_the_browser`): cadastro pela tela, componentes incluídos e preenchidos por teclado, prévia do servidor, publicação por outra pessoa com cálculo registrado, comparação, nova revisão, ciclo recusado preservando o trabalho, custo informado para quem só consulta. Em cada captura (360 e 1280 px): sem rolagem horizontal, campos com rótulo e sem identificadores repetidos. As capturas guardadas em [capturas](issue-017/local/capturas/) foram abertas e conferidas na versão guardada.

## Provas de falha antes

As regras críticas foram desligadas temporariamente e os testes executados; os arquivos foram restaurados depois e conferidos com `diff`.

| Camada | Execução | Resultado |
|---|---|---|
| Domínio | módulo com ciclo, base da incidência, faixa do desconto e conversão desligados ([antes-domain.log](issue-017/local/antes-domain.log)) | 8 aprovados, 4 falharam (g1-g5, i1-i4, p5_p6_o1, u1_u2_t1_t2) |
| Banco | 0028 com ciclo, publicador fora dos autores, PU conferido, arquivamento com uso e conversão desligados, só na base de teste ([antes-db.log](issue-017/local/antes-db.log)) | 0 aprovados, 3 falharam |
| Aplicação | rodada 1: segregação, ciclo, e-mails só para quem vê pessoas, arquivamento com uso e permissão por comando desligados na aplicação, banco real ([antes-application.log](issue-017/local/antes-application.log)) | 2 falharam: `composition_refused` no lugar de `composition_manage_denied` e de `composition_segregation` (o banco recusou, mas a aplicação não explicou) |
| Aplicação | rodada 2: só o filtro de e-mails desligado | falhou na asserção de autores sem e-mail para quem consulta |
| Aplicação | rodada 3: só ciclo e arquivamento com uso desligados na aplicação | falhou: `composition_refused` no lugar de `composition_cycle` |

A migração 0028 com as regras desligadas foi aplicada só na base de teste, recriada a cada execução de teste; a base de desenvolvimento recebeu apenas a 0028 final, uma vez.

## Resultados da rodada final

| Gate | Resultado |
|---|---|
| `cargo fmt --check`, `cargo xtask check` | aprovados |
| clippy SSR e WASM com `-D warnings` | aprovados |
| testes nativos do workspace | 341 aprovados, 0 falhas, 228 ignorados (os que exigem banco ou navegador) |
| persistência com PostgreSQL real | 83 aprovados (3 da issue 17) |
| aplicação com PostgreSQL real | 105 aprovados (2 da issue 17) |
| migração da base de desenvolvimento e `cargo xtask build` | aprovados |
| HTTP | 19 aprovados (1 da issue 17) |
| navegador: composições, catálogos, pendências, histórico, obrigações técnicas, empresas | 6 aprovados |
| orçamento | WASM 849.557 de 1.048.576 B, JS 9.271 de 81.920 B, CSS 15.229 de 61.440 B |
| `cargo deny` | rc=1 só em advisories já conhecidos (chrono, chrono-tz, serde_json, url); bans, licenças e fontes aprovados |

Os testes de domínio da issue (12) rodam dentro dos testes nativos.

## O que não foi verificado

- Revisão adversarial independente: esta é a revisão própria do implementador; a revisão independente fica para depois.
- Desempenho com 500 composições na publicação de um conjunto e grafos perto de 32 níveis: limites aplicados, sem medição.
- Efeito em orçamento, contrato e medição: issues 18, 24, 32 e 70.
- Leitor de tela real: verificados rótulos, foco e navegação por teclado, sem leitor de tela.
- PostgreSQL 17 da integração contínua: a rodada local usou 16.15.

## Correção da revisão independente 017

A revisão independente do commit `e620704` apontou 7 achados importantes (I-1 a I-7) e 11 menores (M-1 a M-11). Base desta correção: `98e3ba5` (correção da revisão 016). Migração nova `0030_composition_review.sql`; decisão 0015 complementada com P18 a P27, pendentes de confirmação. Registros em [issue-017/local/pos-revisao](issue-017/local/pos-revisao/).

| Achado | Correção | Onde é verificado |
|---|---|---|
| I-1 publicação mudando o conteúdo | `freeze_parameter_values` e `check_composition_revision` passam a valer na transição de rascunho para publicada (P18) | Banco `composition_review_fixes_hold_in_the_database_against_direct_sql`: publicar mudando BDI e desconto do conjunto, o custo informado ou a produtividade recebe 23514 (a edição está no mesmo tuplo congelado, sem caso próprio no teste) |
| I-2 cálculo arbitrário por SQL | Cálculo só de quem publicou, na mesma transação (`xmin` igual a `pg_current_xact_id()`); memória com política, base, custo, PU, gratuito e linhas cuja soma arredondada é o custo direto; política restritiva com Revisar e disponibilizar; na aplicação, cálculo já existente vira `version_conflict` em vez de sucesso (P19) | Banco: quem só prepara e quem não publicou na transação recebem 42501; memória vazia, custo diferente na memória, PU diferente, gratuito diferente e soma das linhas diferente recebem 23514; o cálculo coerente de quem publicou é aceito. Os testes de banco existentes passaram a gravar memória coerente |
| I-3 preço de venda sem desconto | Desconto aplicado também ao preço de venda; 100% marca gratuito; domínio e banco iguais; §3.1 e P9 atualizados; **pendente de confirmação** (P20) | Domínio `p7_selling_price_receives_the_discount_but_no_bdi_and_cannot_compose_another` (120 com 10% dá 108; 100% gratuito); vetores PU-6 e PU-7; banco (na transação da publicação, preço de venda 200 sem desconto é recusado e 180 é aceito; com desconto 100%, gratuito); aplicação `review_017_recorded_prices_selling_discount_and_child_category` (PU 180 registrado e texto do desconto; 100% gratuito) |
| I-4 sem prévia de diferenças (ORC18) | O rascunho do conjunto mostra o efeito em cada composição publicada; a composição mostra a tabela de diferenças entre a revisão publicada do conjunto e o rascunho, marcada como prévia (P21) | Aplicação: BDI 30% para 40% leva A de R$ 234 para R$ 252 (diferença R$ 18) nos efeitos e na comparação, sem cálculo gravado para o rascunho. Navegador, passo 5: rascunho criado e alterado pela tela, efeitos (118,8 para 128,7) e comparação vistos por quem só consulta; capturas `set-draft-effects` e `draft-comparison` |
| I-5 cálculos anteriores escondidos | Cada revisão lista todos os cálculos registrados (conjunto, revisão do conjunto, data e PU); prévia só para conjunto publicado sem registro, identificando a revisão usada (P22) | Aplicação: a sequência do achado (A rev. 1 com S rev. 1 = 108; A rev. 2; S rev. 2 com BDI 30%) mostra 108 registrado com a revisão 1 e prévia 117 com a revisão 2; A rev. 2 mostra 216 e 234 registrados |
| I-6 integração sobre bloqueantes da 016 | A revisão 016 foi corrigida e retestada antes desta correção (commit `98e3ba5`). Reavaliação abaixo | Abaixo |
| I-7 validação além do executado | Vetores independentes criados; prova de falha refeita com uma regra desligada por vez e arquivo de teste guardado; aceites da matriz na tabela abaixo | Abaixo |
| M-1 arredondamento antes do preço | Conversão e transporte multiplicam os fatores exatos e arredondam uma vez a 10 casas; a memória diz que mostra 6 casas sobre valores de 10 (P23) | Domínio `review_017_m1_conversion_and_transport_are_rounded_once` (333333,3333333333 e 1111109,9998888890); vetores CD-11 e CD-12 |
| M-2 caminho de ciclo vazio | Busca completa entre as incidências que sobraram | Domínio `review_017_m2_incidence_cycle_path_is_never_empty` (caminho 3, 4, 3) |
| M-3 mensagens e referências | Erros próprios para juros de equipamento e horas por mês; referências a P7 e P12; e-mails buscados pelos identificadores de quem preparou ou publicou, sem limite de 500 membros | Domínio `review_017_m3_interest_and_hours_have_their_own_messages`. A busca de e-mails por identificador não tem teste próprio com mais de 500 membros; os testes de aplicação existentes conferem os e-mails de autores para quem revisa |
| M-4 histórico sem rótulos | Rótulos de atos, objetos e campos; modo e política traduzidos; edição gravada pelo rótulo; registro antigo com identificador mostra texto genérico | Unitário `composition_events_have_readable_labels_and_values` |
| M-5 inclusão por quem só revisa | Gatilhos de inclusão de composição e conjunto: Preparar, em nome próprio, ativa, versão 1, sem revisão vigente nem arquivamento (P26) | Banco: quem só revisa recebe 42501; composição arquivada na inclusão em nome de outra pessoa, composição na versão 7 e conjunto na versão 3 recebem 23514 (revisão vigente preenchida na inclusão está na mesma regra, sem caso próprio) |
| M-6 descrição alterável | Descrição congelada no gatilho e retirada do `UPDATE` do papel de execução (P26) | Banco: alterar a descrição recebe 42501 (privilégio) |
| M-7 trava em REPEATABLE READ | Escrita no grafo fora de leitura confirmada é recusada (0A000) antes da trava (P26) | Banco: inclusão de filha numa transação REPEATABLE READ recebe 0A000 |
| M-8 categoria da filha | Filha na categoria do seu tipo, na aplicação e no banco (P24) | Banco: filha como mão de obra recebe 23514. Aplicação: filha enviada como mão de obra é gravada e mostrada como Serviço |
| M-9 hash não reproduzível | JSON canônico com prefixo `canteiro-composition-v2` (P25) | Sem teste próprio de reprodução por verificador externo; algoritmo documentado em P25 |
| M-10 profundidade só na aplicação | Listada entre as regras só da aplicação, com o limite de 200 componentes | Documento (decisão 0015) |
| M-11 arquivamento por texto | Campo `direct` em `UseView`; o arquivamento filtra por ele | Teste de aplicação existente de arquivamento com uso ("B: revisão 1 (publicada)") |

### Reavaliação dos efeitos da 016 na 17 (I-6)

- **I3 da 016 (fator mal formado):** a correção da 016 recusa na entrada fator fora da regra de milhar; o fator gravado é decimal canônico. Composições leem o fator gravado; um fator ilegível vira conversão ausente, que recusa a linha (unidade sem conversão), nunca preço errado. Na base de desenvolvimento não há conversão registrada (0 linhas), portanto nenhum fator gravado antes da correção.
- **B1 da 016 (quem enviou disponibilizava):** a correção exige que a pessoa que disponibiliza não tenha enviado nenhum dos arquivos da edição. Edições disponibilizadas antes da correção na base de desenvolvimento são fictícias; composições continuam presas à edição escolhida e a correção não reabre edições já disponibilizadas.
- **I-3 nesta correção:** a base de desenvolvimento tem 34 cálculos registrados e nenhum com preço de venda sob conjunto com desconto maior que zero, portanto nenhum cálculo gravado diverge da política corrigida. Cálculos registrados não são reescritos.

### Aceites da matriz

| Regra | Aceite | Onde é verificado ou o que falta |
|---|---|---|
| ORC14 | Custo informado não executa a fórmula; ciclo recusado com o caminho; incidência 10% sobre 100 gera 10 e base com a própria incidência é recusada | Domínio `k6_informed_cost_does_not_run_the_formula`, `g1_to_g5...`, `i1_to_i4...`; banco e aplicação nos critérios acima; vetores CD-16 (custo informado) e CD-1 a CD-3 (incidência) |
| ORC16 | Alterar a distância recalcula só as dependentes; quilômetros em campo de metros exigem conversão e conservam o valor físico | Conversão: domínio `u1_u2_t1_t2...` e vetores CD-8 a CD-13. Dependentes: a tela lista as composições que usam a alterada (ORC16 no detalhe); cada composição fica presa à revisão publicada da filha (P5) e só muda com nova revisão; não há recálculo automático de dependentes, só a lista do que recalcular |
| ORC17 | Excluir material usado em composição aprovada é recusado e mostra os usos; alterar preço em nova revisão não muda o histórico | Itens de edição disponibilizada nunca são excluídos (issue 16) e preço novo vem em nova edição, sem mudar cálculos registrados (banco `published_revisions...`). A consulta "Onde um item é usado" mostra os usos. **Falta:** retirar uma edição de novas escolhas não lista as composições que a usam (P27, pendente) |
| ORC18 | Dois conjuntos com encargos e BDI distintos; alterar um parâmetro produz prévia de diferenças e memória, sem atingir o outro | Dois conjuntos: aplicação e vetores PU-1 a PU-5. Prévia: I-4 acima. Sem atingir o outro: o rascunho de S não grava cálculo (aplicação: nenhum cálculo com S rev. 3); que o outro conjunto fica igual decorre de cada cálculo ser gravado por par conjunto e revisão, sem asserção própria |

### Vetores independentes (I-7 a)

[vetores-preco.json](issue-017/vetores-preco.json): 27 vetores calculados à mão, cada um com a derivação, para PU, gratuito, preço de venda, faixas, incidência, encargos, equipe, transporte, conversão, filha, custo informado e arredondamento. `tools/calculation-verification/tests/pricing.rs` tem um teste por regra e confere que todo vetor pertence a uma regra testada. O transporte para o domínio fica em `tools/calculation-verification/src/lib.rs` (`service_price` e `composition_cost`) e não reimplementa a regra.

### Provas de falha antes

Com os testes novos e o código anterior à correção:

| Camada | Registro | Resultado |
|---|---|---|
| Domínio e vetores | [antes-dominio-vetores.log](issue-017/local/pos-revisao/antes-dominio-vetores.log) | domínio: 11 aprovados, 4 falharam (p7 com 120 no lugar de 108; M-1 com 333333,3333000000; M-2 com caminho vazio; M-3 com a mensagem de encargos); vetores: 11 aprovados, 2 falharam (PU-6 com 200 no lugar de 180; CD-11 com 333333,3333) |
| Banco | [antes-banco.log](issue-017/local/pos-revisao/antes-banco.log) | o teste novo falhou na primeira asserção (composição arquivada na inclusão aceita) |
| Aplicação | [antes-aplicacao.log](issue-017/local/pos-revisao/antes-aplicacao.log), [antes-aplicacao-i5.log](issue-017/local/pos-revisao/antes-aplicacao-i5.log), [antes-aplicacao-m8.log](issue-017/local/pos-revisao/antes-aplicacao-m8.log) | I-3: PU 200 no lugar de 180; I-5 (variante sem a parte de I-3, [arquivo usado](issue-017/local/pos-revisao/antes-aplicacao-i5-teste.rs.txt)): cálculo da revisão 1 do conjunto não aparece; M-8 (variante só com M-8, [arquivo usado](issue-017/local/pos-revisao/antes-aplicacao-m8-teste.rs.txt)): grupo "Mão de obra" no lugar de "Serviço" |
| Histórico | [antes-historico.log](issue-017/local/pos-revisao/antes-historico.log) | o teste novo, aplicado ao `history.rs` anterior, falhou: "Registro da empresa" para `composition_created` |

As asserções de I-4 (efeitos e comparações com rascunho) foram escritas depois da mudança dos contratos: antes da correção os campos não existiam e o teste não compilaria. Não há execução registrada de falha para I-4, M-9 e M-11.

**Uma regra do banco desligada por vez (I-7 b).** O [roteiro](issue-017/local/pos-revisao/regra-desligada/roteiro.sh) troca, numa cópia temporária da 0030, um único `RAISE` por `NULL` (ou retira a política), roda os 4 testes de banco de composições e restaura o arquivo, conferindo o hash (`eab932ce…9bb08` antes e depois, [restauracao.txt](issue-017/local/pos-revisao/regra-desligada/restauracao.txt)). As variantes rodaram só em bases de teste recriadas a cada execução, antes de a 0030 ser aplicada na base de desenvolvimento. O arquivo de teste usado está guardado ([compositions_database_tests.rs.txt](issue-017/local/pos-revisao/regra-desligada/compositions_database_tests.rs.txt), com o hash em `arquivo-de-teste.sha256`); cada variante tem o `diff` e o resultado.

| Nº | Regra desligada | Resultado |
|---|---|---|
| 01 | parâmetros congelados na publicação | 1 teste falhou |
| 02 | revisão de composição congelada na publicação | 1 teste falhou |
| 03 | nível de isolamento no grafo | 1 teste falhou |
| 04 | unidade diferente sem conversão | 1 teste falhou |
| 05 | categoria da filha | 1 teste falhou |
| 06 | ciclo | 1 teste falhou |
| 07 | inclusão de composição só por quem prepara | 1 teste falhou |
| 08 | composição nasce ativa, versão 1 | 1 teste falhou |
| 09 | arquivamento com uso | 1 teste falhou |
| 10 | inclusão de conjunto só por quem prepara | 1 teste falhou |
| 11 | cálculo só de quem publicou, na mesma transação | 1 teste falhou |
| 12 | PU conferido pela política | 2 testes falharam |
| 13 | memória coerente com as colunas | 1 teste falhou |
| 14 | soma das linhas igual ao custo direto | 1 teste falhou |
| 15 | política restritiva `pricing_calculation_reviewer` | **nenhum teste falhou**: a política é redundante com a regra 11 (só publica quem tem a permissão de revisão), mantida como defesa em profundidade e declarada assim em `persistencia.md` |

### Migração e base de desenvolvimento

A 0030 foi escrita antes dos testes de banco, alterada só em cópias temporárias para a prova acima e restaurada com o mesmo hash; foi aplicada uma vez na base de desenvolvimento, pelo `dev-migrate` desta rodada, e não mudou depois.

### Resultados da rodada pós-revisão

Roteiro em [resumo.txt](issue-017/local/pos-revisao/resumo.txt), uma só execução sobre a árvore que vira o commit "fix: corrigir achados da revisão da issue 17":

| Gate | Resultado |
|---|---|
| fmt, `cargo xtask check`, clippy SSR e WASM com `-D warnings` | aprovados |
| testes nativos do workspace | 362 aprovados, 0 falhas, 232 ignorados (inclui 15 de domínio de composições e 13 de vetores) |
| persistência com PostgreSQL real | 85 aprovados, migrações 1 a 30 |
| aplicação com PostgreSQL real | 107 aprovados |
| migração da base de desenvolvimento (0030 aplicada) e `cargo xtask build` | aprovados |
| HTTP | 19 aprovados |
| navegador: composições, catálogos, histórico, pendências, obrigações técnicas, empresas | 6 aprovados |
| orçamento | WASM 850.480 de 1.048.576 B, JS 9.260, CSS 15.364 |
| `cargo deny` | rc=1 só nos avisos já conhecidos (chrono, chrono-tz, serde_json, url); bans, licenças e fontes aprovados |

Capturas novas abertas e conferidas: [efeitos do rascunho 360](issue-017/local/pos-revisao/capturas/compositions-set-draft-effects-360.png) e [1280](issue-017/local/pos-revisao/capturas/compositions-set-draft-effects-1280.png); [comparação com rascunho 360](issue-017/local/pos-revisao/capturas/compositions-draft-comparison-360.png) e [1280](issue-017/local/pos-revisao/capturas/compositions-draft-comparison-1280.png) (cálculos registrados com data, prévia identificada, nota das 6 casas). A 360 px a tabela de efeitos rola na horizontal dentro da própria área (com foco por teclado), sem estourar a página; as colunas PU com o rascunho e Diferença ficam fora da vista até rolar. As demais capturas da suíte foram regeneradas.

### O que continua sem verificação

- Revisão independente desta correção.
- Reprodução do hash por verificador externo (M-9) e busca de e-mails com mais de 500 membros (M-3).
- Retirada de edição listando composições que a usam (P27, pendente).
- PostgreSQL 17 da integração contínua: a rodada local usou 16.15.
