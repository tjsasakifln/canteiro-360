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

## Correção da revisão 012 (achados I-1, I-2, M-1 a M-9, N-1 e N-2)

Objeto: commit base `474168b` mais as correções deste bloco (commit "fix: corrigir achados da revisão da issue 12"), PostgreSQL 16.15 local. A seção anterior fica como registro do que foi verificado antes; os resultados abaixo são do código corrigido.

| Achado | Correção | Teste que falhava antes | Depois |
|---|---|---|---|
| I-1 linha de rateio ou trecho incluído depois em revisão já gravada não era conferido | Migração `0018_portfolio_review.sql`: a obra guarda a transação que abriu cada revisão (`segments_xact`, `allocation_xact`, preenchidas só pelo banco); cabeçalho, linha de rateio e trecho fora dessa transação são recusados no fim da transação; a soma do rateio é conferida também quando só linhas entram; revisão só avança de uma em uma | `confirmed_revisions_do_not_accept_new_lines_and_grants_follow_the_rules` com o papel de execução inserindo direto: [antes](issue-012/local/pos-revisao/antes-i1-banco.log) aceitou a linha de 125% | aprovado |
| I-2 histórico mostrava o nome de contrato fora do acesso | O vínculo grava só a referência do contrato; o nome é resolvido na leitura conforme o acesso de quem lê; registros antigos com o nome aparecem como "Contrato fora do seu acesso" para quem não tem acesso total | `review_history_counts_duplicates_and_large_allocations` ([antes](issue-012/local/pos-revisao/antes-aplicacao.log): "I-2 nome do contrato no histórico do membro") | aprovado |
| M-1 recusa de código duplicado dizia que havia outra obra | Para quem não vê a obra que usa o valor, a mensagem diz só que o valor não pode ser usado; quem vê a obra recebe o nome dela | mesmo teste (antes: 3 mensagens com "Já existe" ou "obra desta empresa") | aprovado; risco residual registrado na decisão 0009, D11 |
| M-2 contagem de contratos repetia contrato e contava contrato invisível | Contagem por contrato distinto e só dos que a pessoa consulta; identificador do contrato invisível não vai à tela | mesmo teste (antes: 4 falhas M-2) | aprovado |
| M-3 vincular, desvincular e identificação externa sem versão esperada | Campo `expected_version` nos quatro comandos, conferido no servidor; a tela envia a versão vista | `review_versions_are_checked_and_races_keep_one_write` (o contrato antigo não tinha o campo, então não há execução anterior) | aprovado |
| M-4 histórico com valores internos e ponto decimal | Rótulos em português para natureza, tipo, posse e origem; nomes para empreendimento, centro de custo, cliente e titular; município como "Nome/UF"; coordenadas com vírgula | mesmo teste de histórico (antes: 9 falhas M-4) | aprovado |
| M-5 descrição longa de trecho com mensagem de extensão | Mensagem própria: "A descrição do trecho tem até 300 caracteres, sem quebras de linha." | teste de domínio (301 caracteres e quebra de linha recusados; 300 aceito) | aprovado |
| M-6 rateio de 200 municípios estourava o limite do registro de auditoria | Acima de 20 municípios o histórico guarda revisão, quantidade e resumo verificável (SHA-256 truncado das linhas canônicas); até 20, também por extenso | mesmo teste (antes: rateio válido recusado com "unavailable") | aprovado; registro abaixo de 1.000 bytes |
| M-7 texto dizia que revisões anteriores ficavam "no histórico" | Tela e guia dizem que as anteriores ficam guardadas sem alteração e que a tela mostra só a vigente | revisão do texto | corrigido |
| M-8 testes que faltavam | Totais e busca do membro, filtro por empreendimento com obra invisível, acesso direto HTTP por identificador da mesma empresa sem acesso (`portfolio_http_same_company_work_without_access_is_not_found`), corrida de dois rateios e de duas criações com o mesmo código | novos testes | aprovados |
| M-9 regras só na aplicação | Banco: trecho só em obra linear, subtrecho de trecho da mesma revisão e no máximo dois níveis, contrato principal não repetido como vínculo, Editar cadastro da obra só para gestor em obra | teste de banco (antes: aceitou) | aprovado |
| N-1 registro com `status=0` que não era do xtask | Linha original mantida e anotada; repetido com `PIPESTATUS`: status real 1 ([registro](orcamento-wasm/impressao-artefatos.log), [recusa](issue-012/local/pos-revisao/n1-xtask-recusa.log)) | | corrigido |
| N-2 registro agregado de CPF conferido sem ligação com a prévia | O registro leva `resumo_da_previa`, o mesmo da confirmação; decisão 0006 explica o que não é guardado | `full_cpf_viewers_pay_no_cpf_quota...` ([antes](issue-012/local/pos-revisao/antes-n2.log): `[None, None]`) | aprovado |

Resultados locais depois das correções:

| Verificação | Resultado |
|---|---|
| Formatação, `cargo xtask check` | aprovados |
| Clippy servidor e WASM | sem avisos |
| Testes nativos | 285 aprovados, 0 falhas ([registro](issue-012/local/pos-revisao/native.full.log)) |
| Persistência com PostgreSQL | 57 aprovados ([registro](issue-012/local/pos-revisao/persistence.full.log)) |
| Aplicação com PostgreSQL | 77 aprovados, 0 falhas, 507,59 s ([registro](issue-012/local/pos-revisao/application.full.log)) |
| HTTP | 14 aprovados, inclusive o novo de acesso direto ([registro](issue-012/local/pos-revisao/http.full.log)) |
| Compilação de produção e orçamento | aprovados; WASM 668.808 de 1.048.576 B, JS 9.177 de 81.920 B, CSS 13.324 de 61.440 B ([registro](issue-012/local/pos-revisao/build.log), [build.json](issue-012/local/pos-revisao/build.json)) |
| Navegador: carteira, histórico, permissões | 3 aprovados (25,16 s, 78,23 s, 69,28 s) ([registro](issue-012/local/pos-revisao/e2e.log)); capturas da carteira em 360 e 1280 px conferidas visualmente, sem rolagem horizontal ([alocação 360](issue-012/local/pos-revisao/portfolio-allocation-360.png), [painel 1280](issue-012/local/pos-revisao/portfolio-panel-1280.png)) |

Limites desta correção: eventos de histórico gravados antes dela mantêm o código do município e o valor interno onde não havia rótulo conhecido; a recusa por unicidade ainda permite concluir que um código existe em alguma obra da empresa (D11, pendente de confirmação do responsável pelo produto); a corrida de rateio cobre duas gravações simultâneas na mesma obra, não carga alta. Antes dos testes de navegador a tabela de limite de tentativas do banco de desenvolvimento foi esvaziada (1.988 registros de execuções anteriores), sem efeito sobre dados de negócio.
