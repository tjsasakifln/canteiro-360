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
| Fornecedor A não acessa valores ou documentos de B | Banco `quotations_keep_suppliers_apart_and_decisions_segregated_against_direct_sql`, com o papel de execução e a pessoa da transação de cada fornecedor: nada da proposta, linhas, convite, eventos da trilha e chaves de operação do concorrente; retirar a proposta do outro não alcança linha; preço de referência oculto. `proposal_documents_are_hidden_from_everyone_outside_the_quotation`: documento, versão, assinatura e envio da categoria proposta fora do alcance de quem não tem vínculo no orçamento. Aplicação: convite de outro, convite inexistente e identificador inválido recebem a mesma resposta (`quotation_not_found`); planilha de outra cotação recusada; documento de proposta registrado por quem conduz não aparece a nenhum dos dois fornecedores. HTTP: a mesma resposta 404 para tudo fora do acesso. Provas D04 a D08, D15, A02. **Documentos:** verificado só para documentos registrados por quem conduz; o fornecedor não envia documentos nesta etapa (lacuna I5, decisão 0020 C19). |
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

Sem rolagem horizontal da página (conferido pelo teste); em 360 px as tabelas rolam dentro do próprio quadro, como nas issues anteriores. Observado na entrega: a lista de cotações mostrava a situação da solicitação ("Em análise") mesmo com a escolha aprovada; corrigido na correção abaixo (M1).

## Não verificado

- Fornecedor externo sem conta na empresa e aviso ao fornecedor: fora desta etapa (decisão 0020).
- Documentos enviados pelo próprio fornecedor com a proposta: não implementados (lacuna I5, decisão 0020 C19).
- Navegador sem nova rodada, equalização manual, registro de proposta por quem conduz e cancelamento; cobertos na aplicação e no banco.
- Desempenho com muitos serviços e muitos convidados não foi medido.
- Leitor de tela real não foi usado.
- Aprovação comercial: nada aqui substitui o aceite do responsável pelo produto. As escolhas da decisão 0020 seguem pendentes de confirmação.

## Correção da revisão independente (29/12/2026)

Revisão independente da entrega (achados B1, I1 a I7, M1 a M6), guardada fora do repositório. Testado: ramo `claude/charming-curie-n1nhbt` a partir do commit `286f932` ([base-commit.txt](issue-022/local/correcao/gates/base-commit.txt)); o commit da correção é o que contém esta seção. Migração nova `0041_quotation_seal_review.sql`; nenhuma migração anterior foi editada. A mesma migração e o mesmo commit corrigem a revisão da correção da issue 21 ([ISSUE-021.md](ISSUE-021.md)), porque o histórico e a lista de autores são comuns às duas.

| Achado | O que recebeu |
|---|---|
| B1 lacre cai por Nova rodada ou Cancelar | **Corrigido.** O lacre passou a depender da data de encerramento gravada, não da situação: rodada substituída ou cancelada antes de encerrar fica lacrada para sempre para quem conduz e para quem aprova. Na aplicação, a leitura de quem conduz e de quem aprova, antes do encerramento, recebe só o recebimento (número, versão, situação, quem enviou). No banco, políticas restritivas em propostas, linhas, documentos ligados e documentos e envios da categoria proposta; as datas de abertura e encerramento só são gravadas nas transições próprias. Testes: aplicação `review_022_seal_withdrawals_segregation_and_supplier_conditions` (Nova rodada e Cancelar com a cotação aberta, depois leitura pelos dois); banco `seal_holds_until_closing_and_supplier_conditions_hold_on_every_read` (cancelada e substituída sem encerrar, encerramento forjado recusado) e o bloco de lacre de `quotations_keep_suppliers_apart...`; documento de proposta lacrado para quem aprova em `proposal_documents_are_hidden...`. Provas E01 a E03, A06. |
| I1 proposta de convite retirado ou declinado no quadro | **Corrigido.** A proposta vigente só conta com o convite ativo, no quadro, na equalização e na escolha (aplicação e banco). O encerramento antecipado conta convite retirado depois da abertura como sem resposta, conferido no banco sem abrir o lacre. Provas A07, E04. |
| I2 registro depois do prazo e sobre proposta do fornecedor | **Corrigido.** Toda proposta entra só antes do prazo (banco); quem conduz não registra sobre proposta vigente do fornecedor nem sobre a registrada por outra pessoa (aplicação e banco). Provas A08, A09. A linha do banco que recusa registro de quem conduz depois do prazo não tem teste de banco próprio (a aplicação recusa antes); limite registrado na decisão 0020. |
| I3 segregação parcial | **Corrigido.** Não decide quem criou a cotação, equalizou, confirmou a comparação ou propôs, nem quem está ligado a uma dessas pessoas por delegação; aplicação e banco usam a mesma função. Testes: aplicação (orçamentista com vínculo próprio de aprovador equaliza e tenta aprovar) e banco (quem criou e confirmou não aprova a escolha proposta por outra pessoa; outro aprovador aprova). Provas A10, E09. |
| I4 modelo de fornecedor como membro | **Mantido como provisório até a issue 58 e registrado na decisão 0020 (C4) como pendente de confirmação.** As condições são conferidas em cada leitura e ato do fornecedor, na aplicação e no banco. Enquanto responde numa cotação viva, o banco recusa promoção a administrador, gestão do orçamento e permissão de cadastros (23514); a aplicação recusa com motivo a mudança de papel e a permissão de cadastros. Provas E05 a E08, A12. A prova E08 falhou pela regra anterior que exige vínculo de edição do gestor, que quem responde não pode ter (prova D03); a regra nova é redundante com ela e fica como defesa em profundidade. |
| I5 fornecedor não envia documentos | **Não implementado; lacuna explícita** na decisão 0020 (C19) e abaixo. A entrega da issue 22 **não está completa** neste ponto. |
| I6 histórico | **Corrigido** junto com I-A da issue 21: todas as ações gravadas pelo código têm rótulo; as de cotação, autor pela função, motivos ocultos a quem não registrou, método e critérios traduzidos, fornecedor pelo nome, serviço pelo código e nenhum identificador interno. A gravação da trilha confere, nos testes, que a ação está classificada, e o teste `every_audited_action_in_the_code_is_classified` percorre o código-fonte e falha quando surge ação sem classificação (ressalva da revisão 022-fix, m2: o teste lê o literal logo depois de `AuditDraft::new(`, `audit(` ou `.action = `, e os literais do primeiro argumento de `audit(if ...)` e `audit(match ...)`; ação escolhida antes, em variável ou tupla, não é levantada por ele e fica coberta só pela conferência na gravação, nos caminhos que algum teste exercita). Provas H01, H02. |
| I7 escolha aprovada anulada sozinha | **Corrigido, regra pendente de confirmação** (decisão 0020, C14): com escolha aprovada e o escopo igual, a nova rodada é recusada na aplicação; o banco só anula escolha aprovada com o escopo revisto. Prova A11. A linha do banco não tem teste de banco próprio (limite registrado). |
| M1 lista com "Em análise" | **Corrigido:** a lista mostra a situação da escolha. Teste de aplicação; a captura `quotations-aprovada` mostra "Escolha aprovada, pronta para contrato" na lista (o ensaio de navegador não confere o texto). |
| M2 uma aprovação fixa | **Registrado** em [permissões](../permissoes-alcadas.md) e na decisão 0020 (C12): a regra de aprovação configurada não se aplica a este ato. |
| M3 validade acima de 2999 | **Corrigido** com mensagem própria; teste de aplicação. |
| M4 textos da decisão e do guia | **Corrigidos** na decisão 0020 e em [cotações](../cotacoes.md). |
| M5 evidência da recriação | A recriação antiga não pode ser refeita; a migração desta correção foi aplicada ao banco de desenvolvimento com o registro completo: comandos, `current_user` do migrador, `rolsuper` e `rolbypassrls` falsos, versão anterior e soma gravada igual à do arquivo ([dev-migrate.log](issue-022/local/correcao/gates/dev-migrate.log)). |
| M6 títulos de documentos de proposta no histórico | **Corrigido:** título e arquivo ocultos a quem não enviou, salvo administrador com verificação em duas etapas; teste `proposal_document_titles_are_masked`. |

### Regras desligadas da correção

Script e saídas em [correcao/regras-desligadas](issue-022/local/correcao/regras-desligadas/); cada regra desligada sozinha, testes rodados, arquivo restaurado por cópia com data nova. As 18 provas falharam; a E08 falhou pela regra anterior, como explicado acima. SHA-256 das versões finais dos testes ([resumo](issue-022/local/correcao/regras-desligadas/resumo.txt)):

- `crates/persistence/src/quotations_database_tests.rs`: `7fcd371cdf9595177df912fd1283cca1f3598a9ea86b56b07ca538e4c0a7b918`
- `crates/application/src/auth/organizations/quotations_tests.rs`: `eb1b3669078d5bb089de0104e1c30aee058ef021b7ae554323c04d2f2dbd0adb`
- `crates/application/src/auth/organizations/history.rs` (código e testes do histórico): `03ad7cb8eec7e3ca0cc05be358bc79abcc13a29f11af636b521c6ad5a4e22198`

| ID | Regra desligada |
|---|---|
| E01 | Lacre das propostas até o encerramento (banco) |
| E02 | Lacre dos documentos de proposta (banco) |
| E03 | Encerramento só na transição de aberta para em análise (banco) |
| E04 | Encerramento antecipado só com todos respondidos (banco) |
| E05 | Fornecedor apto em cada leitura do convite (banco) |
| E06 | Quem responde não vira administrador (banco) |
| E07 | Quem responde não recebe permissão de cadastros (banco) |
| E08 | Quem responde não vira gestor do orçamento (banco; redundante com D03) |
| E09 | Quem criou, equalizou ou confirmou não decide (banco) |
| A06 | Lacre na leitura de quem conduz e de quem aprova (aplicação) |
| A07 | Proposta de convite declinado ou retirado fora do quadro (aplicação) |
| A08 | Registro por quem conduz só antes do prazo (aplicação) |
| A09 | Quem conduz não substitui proposta do fornecedor (aplicação) |
| A10 | Quem criou, equalizou ou confirmou não decide (aplicação) |
| A11 | Nova rodada não anula escolha aprovada com o escopo igual (aplicação) |
| A12 | Permissão de cadastros recusada com motivo a quem responde (aplicação) |
| H01 | Toda ação de cotação classificada no histórico |
| H02 | Motivo de cotação oculto a quem não registrou |

Sem prova própria, por serem repetição de regra provada: a conferência de aptidão do fornecedor na aplicação (a do banco é E05) e a recusa de permissão de cadastros no catálogo (mesma linha de A12 em outro serviço, sem teste próprio).

### Gates da correção

Registros em [correcao/gates](issue-022/local/correcao/gates/) ([resumo](issue-022/local/correcao/gates/resumo.txt)), rodada completa no estado final do código, com o comando e as variáveis da integração contínua no navegador. Depois da rodada só mudaram documentos de validação; formatação e `cargo xtask check` foram repetidos sobre eles.

| Gate | Resultado |
|---|---|
| Migração do banco de desenvolvimento pelo papel de migração | rc=0; 0041 aplicada, migrador sem superusuário nem contorno de RLS, soma SHA-384 gravada igual à do arquivo ([dev-migrate.log](issue-022/local/correcao/gates/dev-migrate.log)) |
| `cargo fmt --check`, `cargo xtask check` | rc=0 |
| clippy SSR e WASM | rc=0 |
| Testes nativos (`cargo test --workspace`) | 424 passaram, 0 falharam, 283 ignorados |
| Persistência (`--ignored`) | 106 passaram (eram 105) |
| Aplicação (`--ignored --test-threads=1`) | 130 passaram (eram 128) |
| HTTP | 22 passaram |
| `cargo xtask build` e `cargo xtask budget`, depois da última mudança de interface | rc=0; WASM 963.038 de 1.048.576 B em Brotli, JS 9.290, CSS 16.608 (iguais à entrega: a mudança de interface é texto vindo do servidor) |
| Navegador, todos os arquivos de `tools/e2e/tests` | rc=0: access 1, auth 1, browser 2, budgets 3, calculations 2, catalogs 1, compositions 1, documents 1, forms 3, history 1, inbox 1, organizations 1, parties 1, portfolio 1, projects 1, prototype 1, quotations 1, technical 1 |
| `cargo deny --locked check` | rc=1 só pelos avisos conhecidos: serde_json (três), url (um), chrono e chrono-tz sem manutenção |

Limpeza do limite de tentativas antes do HTTP e do navegador: 54 e 320 linhas ([rate-limits.log](issue-022/local/correcao/gates/rate-limits.log)). Capturas da rodada em [correcao/capturas](issue-022/local/correcao/capturas/), abertas e conferidas (`quotations-aprovada` em 360 e 1280 px com o rótulo novo na lista; as demais sem mudança visível além de datas e endereços fictícios gerados no ensaio).

## Correção 2: revisão da correção (29/12/2026)

Segunda revisão independente, sobre a correção acima (achados I-1 a I-4 e m1 a m7), guardada fora do repositório. Testado: ramo `claude/charming-curie-n1nhbt` a partir do commit `b011b20` (issue 23 já integrada). As mudanças de banco estão nas migrações novas 0043 (junto com a correção da issue 23) e 0044; nenhuma migração anterior foi alterada. Por isso a correção das duas issues vai num só commit.

| Achado | O que recebeu |
|---|---|
| I-1 proposta registrada encerra antes do prazo | **Corrigido.** No banco (`quotation_unanswered`) só conta como resposta a proposta enviada pelo próprio convidado (`source = 'supplier'`) ou o declínio; proposta registrada por quem conduz e convite retirado depois da abertura deixam o encerramento antecipado recusado. A aplicação diz isso na recusa. Teste `buyer_records_a_received_proposal` (aplicação) e `quotation_review_fixes_close_promotion_registrar_and_scope` (banco). Prova Q01. |
| I-2 quem registrou a proposta aprova a escolha | **Corrigido.** `quotation_involved` inclui quem registrou proposta recebida (`submitted_by` das propostas `source = 'buyer'`); aplicação e banco usam a mesma função. Teste: a pessoa que registrou não decide. Prova Q02. Quem retirou convite do concorrente não foi incluído (a revisão deixou ao produto); fica registrado como limite. |
| I-3 restrição que não termina | **Corrigido.** `quotation_responder_live` vale só com o convite ativo (`invited`) e a cotação em preparação ou aberta; termina no encerramento do recebimento, no cancelamento, na retirada ou no declínio. As três mensagens (promoção, cadastros, catálogo) dizem o motivo e quando termina, sem oferecer saída que não existe. Teste: promoção recusada com a cotação aberta e aceita depois do encerramento. Prova Q03. As mensagens de cadastros e de catálogo mudaram de texto sem teste próprio (mesma função do banco). Decisão 0020, C20. |
| I-4 nova rodada sem mudança anula a escolha aprovada | **Corrigido.** A comparação por `scope_hash` não servia, porque ele inclui os identificadores dos serviços e muda numa revisão copiada sem alteração. A 0044 cria `quotation_scope_signature` (código, unidade, quantidade e descrição dos serviços da cotação) e o gatilho só anula escolha aprovada quando a assinatura da revisão da nova rodada difere da fotografia da cotação; a aplicação recusa antes, com a mesma conta. Teste: revisão duplicada sem mudança, nova rodada recusada (aplicação) e anulação direta recusada (banco); com a descrição de um serviço mudada, a nova rodada anula. Provas Q04 e Q05. |
| m1 datas livres | **Corrigido.** O gatilho grava `opened_at` e `closed_at` com o relógio do banco nas transições e recusa qualquer outra mudança. Teste por instrução direta; prova Q06. |
| m2 teste do código e afirmações | **Melhorado e ressalvado.** O teste agora também lê os literais do primeiro argumento de `audit(if ...)` e `audit(match ...)` (e confere que acha `contract_manager_designated`); ação escolhida antes, em variável ou tupla, continua fora dele. A ressalva entrou nesta validação, em [ISSUE-021](ISSUE-021.md) e na decisão 0019 (A13). |
| m3 nome do arquivo de proposta em outros eventos | **Corrigido para eventos novos.** A marca `documento_de_proposta` entra em todos os eventos de envio e de documento da categoria (seis pontos de gravação a mais). Eventos gravados antes desta correção continuam sem a marca; o administrador com verificação em duas etapas continua vendo os títulos (decisão 0020, C7). |
| m4 lacre com pessoa vazia | **Registrado como limite** na decisão 0020 (C7). |
| m5 prova E05 parcial | **Registrado** na decisão 0020 (C7): a prova cobre a política de convites. |
| m6 afirmações desatualizadas | **Corrigidas:** comentário de `budget_revision_editors`, [permissões](../permissoes-alcadas.md) (lacre e fim da restrição) e nota no resumo da prova E08. |
| m7 recusas sem trava própria | **Registrado como limite** (abaixo); pela aplicação as travas já se ordenam. |

Achado durante a correção: a nova rodada com um convidado que tinha virado administrador abortava a transação inteira (o banco recusava o convite copiado e a transação ficava inválida; a pessoa lia "indisponível"). A cópia de cada convite passou a usar ponto de salvamento: o convite recusado é pulado e a nova rodada segue. Teste no fim de `quotation_review_fixes_close_promotion_registrar_and_scope`; prova Q07.

### Regras desligadas da correção 2

Script e saídas em [correcao2/regras-desligadas](issue-022/local/correcao2/regras-desligadas/) ([resumo](issue-022/local/correcao2/regras-desligadas/resumo.txt), com o SHA-256 de cada arquivo desligado e dos arquivos finais de teste e de código). Cada regra desligada sozinha, testes rodados, arquivo restaurado por cópia.

As 7 provas falharam com a regra desligada, cada uma pela asserção da regra.

Arquivos finais de teste (SHA-256): `contracts_review_tests.rs` `9c13f616101a10fa87d7bc5e4ab9031d211f923be9b62047ace2916fe47ddada`, `contracts_tests.rs` `e7dbe861a21a1acc05fb0e32cd81aa8befb3e8ea89bee96074727029494aab7b`, `quotations_tests.rs` `fd0b09c5e44d84d991ddeefc306ae036dde1b7e3d649669b44eeb4510a9846e0`; os SHA-256 de cada arquivo desligado e dos arquivos de código finais estão no resumo.

| ID | Regra desligada |
|---|---|
| Q01 | proposta registrada não conta como resposta (banco, I-1) |
| Q02 | quem registrou proposta está envolvido (banco, I-2) |
| Q03 | restrição de promoção termina no encerramento (banco, I-3) |
| Q04 | nova rodada sem mudança de conteúdo não anula a escolha (aplicação, I-4) |
| Q05 | anulação no banco só com conteúdo diferente (banco, I-4) |
| Q06 | datas de abertura e encerramento só pelo banco (banco, m1) |
| Q07 | convite recusado na nova rodada não aborta a transação (persistência) |

### Gates da correção 2

Os gates são os mesmos da correção da issue 23, no mesmo commit; ver [ISSUE-023](ISSUE-023.md), "Gates da correção".

## Limites que ficam

Ver a decisão 0020, "Limites que ficam". Em especial: o fornecedor não anexa documentos à proposta (I5, C19), o modelo de fornecedor como membro é provisório até a issue 58 (C4), e uma aprovação basta para a escolha (C12).

Da correção 2: quem retirou convite do concorrente durante o prazo não fica impedido de aprovar (I-2, a decidir pelo produto); as recusas do banco para quem responde por fornecedor não travam a linha da pessoa, e duas transações diretas (promover e convidar) podem passar juntas, com efeito contido porque a aptidão é conferida em cada leitura (m7); a assinatura de escopo compara código, unidade, quantidade e descrição, e mudança só de preço de referência da revisão não conta como escopo revisto.
