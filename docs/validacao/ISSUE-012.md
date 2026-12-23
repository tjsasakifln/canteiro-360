# Validação da issue #12

## Objeto

Carteira de empreendimentos, obras, ativos e centros de custo, com endereço, município, UF, coordenadas, trechos, rateio por município, vínculos de várias obras e contratos, identificações externas, mapa privado e painel de situação. Inclui a migração `0016_portfolio.sql`, o domínio `canteiro_domain::portfolio`, o novo ato `edit_work` em `canteiro_domain::access`, o serviço de aplicação, as rotas `/api/carteira/*`, a tela `/carteira`, o comando `canteiro-db load-municipalities` e a auditoria na cadeia da issue 9.

Base: `2b1cde4` (correção da revisão da issue 11). O commit desta etapa é o primeiro posterior a essa base no ramo `claude/charming-curie-n1nhbt`. Guia em [carteira](../carteira.md); decisões pendentes de confirmação do responsável pelo produto em [0009](../decisoes/0009-carteira.md).

## Critérios observáveis

| Critério | Verificação implementada |
|---|---|
| Uma obra admite vários vínculos sem se duplicar na carteira | Aplicação: `work_with_many_links_appears_once_and_duplicates_are_refused` (obra com dois ativos, contrato de outra obra e identificações aparece uma vez na lista, nos totais e no mapa; vínculo repetido, contrato da própria obra, código e identificação externa repetidos recusados com `portfolio_duplicate`; vínculo encerrado não pode ser encerrado de novo). Banco: `portfolio_rows_are_isolated_valid_and_permanent` (índice único do vínculo vigente, identificação externa única por empresa, vínculo encerrado imutável) |
| Rateio municipal fecha 100% e a dimensão total; inconsistência mostra a parcela faltante | Domínio: casos R do plano em `portfolio::tests` (soma exata em decimal, "faltam 12,5% e 125 m", excesso, município repetido, sugestão proporcional com resto na maior parcela). Aplicação: `allocation_closes_exactly_and_invalid_coordinates_are_refused_without_writes` e o teste unitário `allocation_follows_the_current_dimension` (rateio desatualizado depois de mudar a dimensão fica pendente). Banco: gatilho diferido recusa ao fim da transação rateio que não fecha, mesmo em inserção direta. HTTP: rateio aberto recebe `400 allocation_open` com a parcela; fechado é gravado. Navegador: soma ao vivo "faltam 10% e 0,5 m", gravação bloqueada, cálculo pelas dimensões e gravação |
| Latitude e longitude inválidas são rejeitadas; coordenada ausente não é inventada | Domínio: casos G (par incompleto, formato, mais de 7 casas, fora de faixa, invertidas, 0,0, sem origem, fora do Brasil sem confirmação). Banco: `CHECK` recusa ponto fora de faixa, origem ausente e escala acima de 7, sem arredondar. HTTP: coordenada como número JSON, campo desconhecido e coordenadas invertidas recusados com `400`; a coordenada gravada volta como texto exato. Navegador: obra com latitude e longitude trocadas recusada com os campos mantidos, depois gravada; obra sem coordenada listada em "Sem localização no mapa" e ausente do mapa |
| Permissões valem no mapa, na busca, nos totais e no acesso direto | Aplicação: `portfolio_visibility_is_the_same_in_list_map_totals_and_direct_access` (pessoa com consulta em uma obra vê a mesma obra na lista, na busca, no mapa, nos totais (obras, sem localização, incompletas, dimensão por unidade) e no detalhe; a outra obra não aparece em nenhum deles, e o acesso direto pelo identificador recebe `work_unavailable`, igual ao de identificador inexistente; empresa errada idem). `edit_work_needs_the_exact_grant_and_old_versions_replays_and_races_are_safe` (consulta sem `edit_work` não altera; o ato só vale na obra concedida; versão antiga `version_conflict`; repetição com a mesma chave devolve o resultado guardado; conteúdo diferente com a mesma chave recusado; duas alterações simultâneas da mesma versão gravam uma). HTTP: obra de outra empresa `404`, sem CSRF `403`, sem chave de operação `400`. Domínio: `edit_work` só para o gestor e só em obra |

Também verificado: municípios fictícios só em desenvolvimento e teste, tabela de municípios sem escrita pelo papel de execução, carga do operador linha a linha (`municipality_file_is_checked_line_by_line`) e com inclusão, atualização e contagem de linhas sem alteração (`operator_load_inserts_updates_and_keeps_unchanged_rows`), totais por unidade sem misturar unidades (`totals_never_mix_units_and_count_each_work_once`), texto das escolhas igual em JSON, base e tela (`choices_travel_with_the_stored_text`).

Experiência: localização por listas de UF e município e por campos de texto, sem depender do mapa; pontos do mapa focáveis com nome e coordenada e tabela equivalente; mensagens com consequência e correção; campos mantidos após recusa; linhas de trechos e rateio mantidas quando outra resposta chega; operação pelo teclado no percurso de navegador.

## Método

Execução local com dados fictícios, PostgreSQL 16.15 local (a CI usa 17.7; a migração não usa recurso exclusivo da 17), Chrome for Testing 156.0.8078.80 completo e ChromeDriver da mesma versão. As capturas foram abertas e conferidas: painel vazio a 360 px, recusa de coordenada com campos mantidos a 360 px, rateio fechado a 360 e 1280 px, painel com o ponto no mapa a 360 e 1280 px.

## Resultados locais comprovados

| Verificação | Resultado observado |
|---|---|
| `cargo fmt --all -- --check`, `cargo xtask check` | Aprovados (72 issues, 192 regras; política sobre 965 arquivos depois da documentação) |
| Clippy SSR com todos os alvos e WASM hidratado | Aprovados com `-D warnings` |
| Conjunto nativo | 276 aprovados, zero falhas, 153 ignorados (exigem PostgreSQL ou navegador) |
| Persistência com PostgreSQL | 54 aprovados (2 novos), migrações 1 a 16 |
| Aplicação com PostgreSQL | 71 aprovados em 403,72 s, execução serial (4 novos) |
| Migração do banco de desenvolvimento | Aprovada, usuário de execução conferido |
| API HTTP | 13 aprovados em 188,79 s (1 novo) |
| Compilação otimizada e limites | WASM 668.074 de 1.048.576 bytes (antes 607.884); JS 9.177 de 81.920; CSS 13.324 de 61.440 |
| Navegador | Carteira 16,91 s (novo); permissões 48,84 s; cadastros 19,32 s; organizações 39,32 s; documentos 15,90 s; histórico 41,28 s; acesso 15,76 s; formulários 59,63 s (3); protótipo 20,59 s; páginas 200,08 s (2); todos aprovados |

Registros: [gates](issue-012/local/gates.txt), [nativo](issue-012/local/native.full.log), [persistência](issue-012/local/persistence.full.log), [aplicação](issue-012/local/application.full.log), [HTTP](issue-012/local/http.full.log), [navegador](issue-012/local/e2e-portfolio.log), [relatório da tela](issue-012/local/portfolio-interface.json), [compilação](issue-012/local/build.json).

Capturas: [painel vazio 360 px](issue-012/local/portfolio-panel-empty-360.png), [coordenada recusada 360 px](issue-012/local/portfolio-refused-360.png), [rateio 360 px](issue-012/local/portfolio-allocation-360.png), [rateio 1280 px](issue-012/local/portfolio-allocation-1280.png), [painel 360 px](issue-012/local/portfolio-panel-360.png), [painel 1280 px](issue-012/local/portfolio-panel-1280.png).

## Revisão adversarial própria

| Achado | Correção | Reteste |
|---|---|---|
| Colunas `NUMERIC(9,7)` arredondavam em silêncio coordenada com 8 casas, e dimensão e percentual aceitavam qualquer escala | Colunas sem precisão fixa com `CHECK` de escala e magnitude (`canteiro.exact_quantity`); o valor é recusado, nunca arredondado | Persistência |
| `CHECK` do ponto aceitava origem nula, porque condição nula passa | Expressão envolvida em `coalesce(..., false)` | Persistência |
| Trava `FOR SHARE` na referência de obra exigia privilégio de alteração que o papel de execução não tem; todo comando sobre obra falhava | Trava da linha da obra na carteira (`FOR UPDATE`) depois de conferir a referência | Aplicação |
| A unidade da dimensão ia em JSON como `metre`, diferente do texto gravado (`m`) usado pela tela; toda obra com dimensão enviada pela tela era recusada | As escolhas usam em JSON o mesmo texto da base | HTTP (falhava antes) e `choices_travel_with_the_stored_text` |
| A tela tinha dois formulários de obra (criação e alteração) com os mesmos identificadores, e botões repetidos em listas com o mesmo identificador | Um só formulário de cadastro da obra na página; botões repetidos identificados por classe | Navegador confere ausência de identificadores duplicados em cada captura |
| Qualquer resposta do servidor (por exemplo, acrescentar identificação) substituía as linhas de rateio e trechos em edição | As linhas só são substituídas quando a obra aberta ou a revisão gravada muda | Revisão do código; percurso de navegador |
| Pontos do mapa criados no cliente ficavam fora do espaço de nomes do SVG e não apareciam nem recebiam foco | Ponto dentro de grupo SVG | Navegador: ponto focado pelo teclado abre a obra |

Também revisado: empresa errada (RLS e aplicação), versão antiga, duplicidade e repetição com a mesma chave e conteúdo diferente, concorrência de duas alterações da mesma versão, acesso direto por identificador, pessoa sem o ato de edição e preservação dos campos após erro. Não há cálculo monetário nesta etapa; o rateio usa decimal exato.

## Limites que permanecem

- **Tabela oficial de municípios**: o servidor do IBGE estava bloqueado no ambiente de implementação. Só os sete municípios fictícios de desenvolvimento e teste foram usados; a carga do arquivo oficial pelo operador e a conferência do resultado ficam pendentes (decisão 0009, D6).
- O termo de busca da carteira vai no endereço da chamada (`busca`). Não contém CPF ou dado bancário, mas nomes de obra e identificações externas podem ficar em registros de acesso do servidor. Revisável se a empresa considerar isso sensível.
- Sem arquivamento de obra, empreendimento ou ativo; sem paginação dos municípios além da UF escolhida.
- O orçamento do WASM inicial subiu cerca de 60 KB; restam cerca de 380 KB.
- O percurso de navegador cobre o administrador; a visão de quem só consulta está coberta em aplicação e HTTP.
- O e2e de cálculos, que exige o verificador WASM separado, não foi executado nesta etapa (a tela de cálculos não mudou).
- Cenários integrados (rateio usado por medição e financeiro, contrato de várias obras, painel com prazos e saldos) pertencem à issue 70. Execução em CI (PostgreSQL 17.7) não foi feita. Esta etapa não declara prontidão comercial (issue 72).
