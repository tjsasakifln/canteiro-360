# Validação da issue #22

## Objeto

Cotações privadas e seleção de fornecedores: solicitação a partir de revisão finalizada ou aprovada do orçamento, convites, propostas com versões, quadro comparativo com alertas e equalização, confirmação da comparação, proposta de escolha com motivos, aprovação segregada com alçada, nova rodada quando o escopo muda, planilha para proposta (ORC23). Escolhas do produto na decisão [0020](../decisoes/0020-cotacoes-privadas.md), pendentes de confirmação; os novos atos de acesso e o acesso aos documentos de proposta seguem a opção mais restritiva.

Testado: ramo `claude/charming-curie-n1nhbt` a partir do commit base `05bcc2a` (registrado em [gates/base-commit.txt](issue-022/local/gates/base-commit.txt)), com as alterações desta issue ainda não integradas; o commit da entrega é o que contém este arquivo. PostgreSQL local 16.15 (a integração contínua usa 17.7). Bancos de teste descartáveis por teste e o banco de desenvolvimento local. Dados fictícios em todos os testes.

Entregas:

- Migração `0040_quotations.sql` (nove tabelas, políticas de leitura, gatilhos, atos novos de acesso, categoria de documento `proposta`) e permissões do papel de execução em `crates/persistence/src/migration.rs`.
- Domínio `crates/domain/src/quotation.rs` (linhas, comparação, classificação, equalização, validação da escolha); atos `ManageQuotation` e `ApproveSupplierSelection` em `access.rs`; categoria `Proposta` em `documents.rs`.
- Persistência `crates/persistence/src/quotations.rs`; serviço `crates/application/src/auth/organizations/quotations.rs`; contrato `crates/contracts/src/quotations.rs`; rotas em `crates/api/src/quotations.rs`; envio de documento de proposta exige Conduzir cotação (`documents.rs`); caixa de pendências para a escolha aguardando aprovação (`inbox.rs`).
- Telas `/cotacoes` e `/fornecedor/cotacoes` (`crates/web/src/quotations`), estilo `style/quotations.css`; Permissões só oferece os atos novos numa referência de orçamento.
- Documentação: [cotações](../cotacoes.md), decisão 0020, permissões, modelo de dados, persistência e notificações.

## Critérios de aceite

| Critério | Verificação |
|---|---|
| Proposta que omite item não aparece como menor equivalente sem alerta | Domínio `omitted_item_never_ranks_as_lowest_without_explicit_equalization`. Aplicação `quotation_compares_with_alerts_keeps_suppliers_apart_and_segregates_the_choice`: B cota 360,00 omitindo SRV-2 e A cota 427,00 completa; B fica fora da classificação com o alerta de item não cotado e A é o menor comparável; equalizado pelo maior preço cotado, B passa a 387,00 e entra na classificação. Navegador: o quadro mostra "Fora da classificação", "Não classificada" e o alerta "Item não cotado" para o fornecedor com menor total cotado (captura `quotations-quadro`). Prova A01. |
| Fornecedor A não acessa valores ou documentos de B | Banco `quotations_keep_suppliers_apart_and_decisions_segregated_against_direct_sql`, com o papel de execução e a pessoa da transação de cada fornecedor: nada da proposta, linhas, convite, eventos da trilha e chaves de operação do concorrente; retirar a proposta do outro não alcança linha; preço de referência oculto. `proposal_documents_are_hidden_from_everyone_outside_the_quotation`: documento, versão, assinatura e envio da categoria proposta fora do alcance de quem não tem vínculo no orçamento. Aplicação: convite de outro, convite inexistente e identificador inválido recebem a mesma resposta (`quotation_not_found`); planilha de outra cotação recusada; documento de proposta registrado por quem conduz não aparece a nenhum dos dois fornecedores. HTTP: a mesma resposta 404 para tudo fora do acesso. Provas D04 a D08, D15, A02. |
| Nova revisão de escopo invalida a comparação antiga até reconfirmação | Aplicação: revisão devolvida e alterada depois da escolha aprovada; confirmar e propor recebem `scope_revised`, a escolha deixa de estar pronta, e a nova rodada copia convites e guarda a anterior como substituída. Banco: aprovar com o escopo revisto recusado (42501). Prova D14. |
| Escolha aprovada registra motivos e não formaliza contrato sem ato próprio | Aplicação: critérios e motivos guardados, motivo próprio para quem não é o menor e para proposta única, "pronta para formalizar o contrato" sem contrato criado. Navegador: a escolha aprovada mostra critérios, motivos e "O contrato exige ato próprio e não foi criado" (captura `quotations-aprovada`). |
| ORC23: planilha para proposta deriva dos serviços da revisão | Aplicação: a planilha XLSX tem os serviços da fotografia da revisão; com o preço de referência oculto, nenhuma parte do arquivo (células, metadados) contém o preço; visível, contém. As duas propostas usam os mesmos identificadores de item. |

## Testes negativos exigidos

| Cenário | Onde |
|---|---|
| Empresa errada e acesso direto por ID | Aplicação: sem o ato, administrador, orçamentista comum e outra empresa recebem a mesma resposta (`quotation_unavailable`); fornecedor não alcança a tela de quem conduz. HTTP: 404 igual dentro e fora do acesso. |
| Versão antiga | Aplicação: ato com versão anterior e versão de proposta antiga recusados (`version_conflict`); rodada substituída não aceita ato. |
| Mesma chave com outro conteúdo | Aplicação: `operation_key_reused`; repetida com o mesmo conteúdo, devolve o resultado sem gravar de novo. HTTP: sem chave, 400. |
| Concorrência | Aplicação: dois envios do fornecedor com a mesma versão esperada, um grava. Banco `two_decisions_racing_for_the_same_quotation_keep_one`: duas conexões propondo escolha, uma grava (índice da escolha viva). Prova D13. |
| Duplicidade | Banco: segunda escolha viva (23505). Aplicação: documento repetido no registro recusado. |
| Segregação e alçada | Aplicação: quem conduz não decide; alçada de R$ 10,00 não cobre; sem verificação em duas etapas, `mfa_required`. Banco: quem propôs, inclusive com vínculo próprio de Aprovar escolha e alçada, não aprova nem recusa; alçada menor recusada. Provas D09, D10, A04. |
| Prazo e registro definitivo | Banco: proposta depois do prazo, com a cotação ainda aberta, recusada; proposta enviada não muda, não é apagada e não é retirada em nome de outra pessoa. Aplicação: envio depois do encerramento recusado. Provas D11, D12. |
| Atos de acesso | Banco: atos novos fora de orçamento, Conduzir cotação para quem não é orçamentista e vínculo no orçamento para quem responde por fornecedor recusados. Aplicação: vínculo no orçamento para quem responde por fornecedor recusado. Provas D01 a D03. |
| Documento de proposta | Aplicação: quem pode anexar mas não conduz a cotação recebe `document_attach_denied`; registro sem documento, com memorial, com documento inexistente ou repetido recebe `invalid_input`; quem só aprova, `quotation_manage_denied`. Provas A03, A05. |
| CSRF | HTTP `quotations_http_requires_csrf_and_key_and_answers_the_same_outside_access`: comando sem CSRF, 403; sem chave, 400. |
| Contratos privados | Escolha com uma só proposta comparável aceita com motivo próprio; nenhum mínimo de propostas nem publicação (decisão 0020). |

## Regras desligadas

Cada regra foi desligada sozinha, na migração (copiada para o banco de teste descartável) ou no código, os testes rodaram e o arquivo foi restaurado por cópia com data nova (`os.utime`). As 20 provas falharam como deveriam. Script e saídas em [regras-desligadas](issue-022/local/regras-desligadas/); o [resumo](issue-022/local/regras-desligadas/resumo.txt) guarda o SHA-256 das versões finais dos testes:

- `crates/persistence/src/quotations_database_tests.rs`: `1d9d001a2ef9ce936082d22108c8ac99f365fc1403d0c821483288fda6459121`
- `crates/application/src/auth/organizations/quotations_tests.rs`: `eddcab837b6cca9298647f4666747d6ada11ef6f9a8e87de2580d3abcdb82e5b`

| ID | Regra desligada |
|---|---|
| D01 | Atos de cotação só em referência de orçamento |
| D02 | Conduzir cotação só para orçamentista |
| D03 | Sem vínculo no orçamento para quem responde por fornecedor |
| D04 | Fornecedor lê só a própria proposta |
| D05 | Preço de referência oculto ao fornecedor |
| D06 | Documento de proposta só para quem tem vínculo |
| D07 | Trilha de cotação fora do alcance de outro fornecedor |
| D08 | Chaves de operação de fornecedor fora do alcance de outro |
| D09 | Quem propôs não decide |
| D10 | Alçada da escolha |
| D11 | Proposta só antes do prazo |
| D12 | Proposta enviada imutável |
| D13 | Uma escolha viva por cotação |
| D14 | Aprovar só com o escopo atual |
| D15 | Fornecedor lê só o próprio convite |
| A01 | Omissão sem equalização fora da classificação (domínio) |
| A02 | Lacre até o encerramento |
| A03 | Envio de documento de proposta exige Conduzir cotação |
| A04 | Verificação em duas etapas para decidir |
| A05 | Registro só com documento da categoria proposta |

Na primeira rodada, D09, D11, D12 e o filtro de convites da tela do fornecedor passaram com a regra desligada. D09, D11 e D12 não tinham teste que chegasse à linha (a permissão de coluna recusava antes, ou faltava o caso); os testes foram acrescentados e as provas refeitas do zero. O filtro de convites da aplicação é redundante com a política do banco (D15), que o teste exerce; ficou como defesa em profundidade, sem prova própria. O registro de proposta por quem conduz não tinha teste nenhum; ganhou o teste `buyer_records_a_received_proposal_only_with_a_proposal_document`, e a revisão mostrou que qualquer pessoa com Anexar documentos podia enviar documento da categoria proposta, o que passou a exigir Conduzir cotação (A03).

## Revisão adversarial

- **Sigilo:** a leitura é cortada no banco por políticas restritivas, com a pessoa da transação; a aplicação devolve uma só resposta para tudo fora do convite próprio, sem contagem, ordem ou mensagem que distinga existência. A caixa de pendências não recebe nada do fornecedor. Os títulos de documentos citados na trilha seguem legíveis por SQL direto a quem tem credencial do papel de execução (limite).
- **Concorrência:** solicitação travada por versão; proposta com número esperado; escolha viva por índice único; decisão com versão.
- **Empresa errada e versão antiga:** toda leitura e todo ato localizam o orçamento pela empresa da sessão e conferem a versão.
- **Duplicidade:** chave de operação por ato, com conteúdo; documento repetido recusado.
- **Saldo e decimal:** totais, preços, equalizações e alçada em decimal exato, serializados como texto; total da linha truncado em duas casas e conferido no banco.
- **Comunicação de erro:** cada recusa diz o motivo, que nada foi gravado e o que fazer. Na revisão das capturas, o preço unitário aparecia com seis casas e os cabeçalhos quebravam letra a letra em 360 px; corrigidos.
- **Migração:** a primeira versão da 0040 recusava cancelar cotação em preparação (a situação Cancelada exigia prazo). Corrigida depois de aplicada ao banco de desenvolvimento local; como só havia dados fictícios e nada publicado, o banco local foi apagado, recriado pelo administrador de teste e migrado de novo pelo papel de migração ([registro](issue-022/local/dev-migrate-recriacao.log)). A soma SHA-384 gravada pelo banco é igual à do arquivo final ([migracoes-sha256.txt](issue-022/local/gates/migracoes-sha256.txt)).

## Gates

Registros em [gates](issue-022/local/gates/) ([resumo](issue-022/local/gates/resumo.txt)), rodada completa no estado final do código, com o mesmo comando e as mesmas variáveis da integração contínua no navegador (só a conexão de execução).

| Gate | Resultado |
|---|---|
| Migração do banco de desenvolvimento pelo papel de migração | rc=0; 0040 aplicada, soma registrada igual à do arquivo |
| `cargo fmt --check`, `cargo xtask check` | rc=0 |
| clippy SSR (`--workspace --all-targets -D warnings`) e WASM (`hydrate`, `wasm32`) | rc=0 |
| Testes nativos (`cargo test --workspace`) | 420 passaram, 0 falharam, 280 ignorados (os de banco e navegador rodam abaixo) |
| Persistência (`--ignored`) | 105 passaram |
| Aplicação (`--ignored --test-threads=1`) | 128 passaram |
| HTTP (`canteiro-api --test auth --ignored`) | 22 passaram |
| `cargo xtask build` e `cargo xtask budget` | rc=0; WASM 963.038 de 1.048.576 B em Brotli (era 923.543 na issue 21), JS 9.290, CSS 16.608. O build foi feito antes da rodada, sobre o mesmo código da interface ([build.log](issue-022/local/gates/build.log)); depois dele só mudaram testes e documentos |
| Navegador, todos os arquivos de `tools/e2e/tests` | rc=0: access 1, auth 1, browser 2, budgets 3, calculations 2, catalogs 1, compositions 1, documents 1, forms 3, history 1, inbox 1, organizations 1, parties 1, portfolio 1, projects 1, prototype 1, quotations 1, technical 1 |
| `cargo deny --locked check` | rc=1 só pelos avisos conhecidos: serde_json (três), url (um), chrono e chrono-tz sem manutenção |

Limpeza do limite de tentativas no banco de desenvolvimento antes do HTTP e do navegador (`DELETE FROM canteiro_auth.rate_limits`): 54 e 320 linhas ([rate-limits.log](issue-022/local/gates/rate-limits.log)); antes do ensaio isolado de cotações, 126 linhas.

A [rodada 1](issue-022/local/gates-rodada1/) foi interrompida: os testes nativos do domínio falharam porque o montador de vínculos de `crates/domain/tests/access.rs` concedia os atos novos fora de orçamento, o que a regra nova recusa. O montador passou a excluí-los, como já fazia com Editar cadastro da obra e Gerir projeto, e ganhou o teste da regra nova; a rodada foi refeita do início.

## Capturas

Em [capturas](issue-022/local/capturas/), geradas por `quotations_work_in_the_browser` e abertas e conferidas em 360 e 1280 px:

- `quotations-preparacao`: cotação em preparação com serviços, preço de referência e convites.
- `quotations-fornecedor`: tela de quem responde por fornecedor, só com o próprio convite e o formulário de proposta.
- `quotations-quadro`: quadro comparativo com a proposta que omite item fora da classificação, o alerta, as sugestões e a equalização.
- `quotations-aprovada`: escolha aprovada com critérios, motivos e o aviso de que o contrato exige ato próprio.

Sem rolagem horizontal da página (conferido pelo teste); em 360 px as tabelas rolam dentro do próprio quadro, como nas issues anteriores. Observado: a lista de cotações mostra a situação da solicitação ("Em análise") mesmo com a escolha aprovada; o detalhe mostra a escolha.

## Não verificado

- Fornecedor externo sem conta na empresa e aviso ao fornecedor: fora desta etapa (decisão 0020).
- Navegador sem nova rodada, equalização manual, registro de proposta por quem conduz e cancelamento; cobertos na aplicação e no banco.
- Desempenho com muitos serviços e muitos convidados não foi medido.
- Leitor de tela real não foi usado.
- Aprovação comercial: nada aqui substitui o aceite do responsável pelo produto. As escolhas da decisão 0020 seguem pendentes de confirmação.

## Limites que ficam

Ver a decisão 0020, "Limites que ficam".
