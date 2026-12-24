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
