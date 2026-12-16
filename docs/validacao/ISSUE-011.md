# Validação da issue #11

## Objeto

Clientes, fornecedores, contatos, contas bancárias restritas e profissionais separados de usuários, com CPF e CNPJ textuais (inclusive CNPJ alfanumérico), consulta do documento antes de cadastrar, deduplicação dentro da empresa, histórico das alterações sensíveis, busca, importação simples com prévia, exportação e inativação sem exclusão. Inclui a migração `0010_parties_professionals.sql`, o domínio `canteiro_domain::parties`, o serviço de aplicação, as rotas `/api/cadastros/*`, a tela `/cadastros` e a auditoria na cadeia da issue 9.

Base: `426a3b1` (correção dos achados menores da revisão da issue 9). O commit desta etapa é o primeiro posterior a essa base no ramo `claude/charming-curie-n1nhbt`; o [manifesto local](issue-011/local/manifest.json) registra a base e os hashes das evidências. Guia em [cadastros](../cadastros.md) e decisões, pendentes de confirmação do responsável pelo produto, em [0006](../decisoes/0006-cadastros.md).

## Critérios observáveis

| Critério | Verificação implementada |
|---|---|
| Casos oficiais de CNPJ numérico e alfanumérico validam também na API e na exportação | Domínio: `official_alphanumeric_cnpj_and_numeric_cnpjs_are_valid` (exemplo oficial `12ABC34501DE35`, minúsculas e pontuação, zeros à esquerda), `invalid_cnpjs_are_refused_with_reason_and_without_echo`, `single_substitutions_are_detected_except_differences_multiple_of_eleven`. Banco: `CHECK` recusa minúsculas, 13 posições e letra nas posições de dígito, mesmo em inserção direta. Aplicação e HTTP: CNPJ inválido recebe `400 cnpj_invalid` sem repetir o valor; número JSON no lugar de texto recebe 400; a exportação contém `12ABC34501DE35` e `01234567000195` literais. Navegador: digitado em minúsculas com pontuação aparece como `12.ABC.345/01DE-35` |
| Identidade existente na mesma organização é reutilizável; cadastro de outra empresa não é revelado | Aplicação: `parties_lookup_reuses_identity_in_company_and_never_reveals_another` (consulta do documento de outra empresa igual à de um documento livre; inclusão duplicada `party_exists`; duas inclusões simultâneas gravam uma; identificador de outra empresa recebe a mesma recusa de um inexistente). Banco: `same_document_coexists_across_companies_but_never_twice_in_one`, `concurrent_inclusions_of_the_same_document_record_only_one`. HTTP: mesma resposta para documento de outra empresa e documento livre; `404` igual para identificador de outra empresa e inexistente. Navegador: "Já cadastrado nesta empresa" com "Abrir cadastro" |
| Alterar conta de fornecedor exige permissão e registra antes e depois; não muda comprovantes antigos | Aplicação: `bank_account_change_needs_permission_keeps_old_revision_and_masks_history` (administrador sem a permissão própria recusado; permissão sem verificação em duas etapas recusada; revisão antiga recusada; revisão 1 intacta depois da 2; antes e depois completos só com a permissão; auditoria geral e resultado guardado sem o número; aviso a dois destinatários por alteração; quem só consulta cadastros não recebe a seção bancária; repetição depois da revogação recusada). Banco: `bank_rows_need_the_capability_and_revisions_are_permanent` (sem a capacidade o banco recusa gravar e devolve nada na leitura; titular diferente e revisão fora de sequência recusados; alterar, apagar e truncar revisões recusados). Navegador: conceder a permissão a si mesmo, registrar conta, alterar e ver as duas revisões |
| Profissional sem login pode ser designado como responsável, mas não ganha acesso automático | Aplicação: `professional_without_login_is_designated_without_gaining_access` (profissional com o mesmo e-mail de um membro sem acesso; designação como responsável técnico não cria concessão e o membro continua sem consultar a obra; responsável técnico sem registro, orçamento e obra de outra empresa recusados; quem cadastra mas não consulta a obra não designa; encerramento e versão antiga). Banco: `designation_needs_work_or_contract_and_never_creates_access`. Navegador: designação com o aviso de que não dá acesso |

Também se verificam: permissões por pessoa (`permissions_versions_inactivation_and_import_preview_are_enforced`: membro sem permissão não lista nem cadastra; administrador sem verificação consulta mas não altera; só administrador com verificação concede; alvo fora da empresa recusado), versão antiga sem sobrescrita, inativação com motivo e filtro, contato recusado em cadastro inativo, importação com prévia sem efeito, texto alterado recusado, repetição sem duplicar e linha que passou a existir não sobrescrita, busca sem acento e por início do documento, chave de operação obrigatória, CSRF e origem, limite de 256 KiB (`413`).

Experiência: formulário em duas etapas (consultar, depois cadastrar), nome fantasia só para empresa, contato e endereço opcionais com CEP em branco aceito, mensagens com consequência e correção, campos mantidos após recusa (CNPJ inválido permanece digitado), operação pelo teclado no percurso de navegador.

## Método

Execução local com dados fictícios, PostgreSQL 16.15 local (a CI usa 17.7; a migração não usa recurso exclusivo da 17), Chrome for Testing 156.0.8078.80 completo e ChromeDriver da mesma versão. As capturas foram abertas e conferidas: conta bancária com duas revisões a 360 e 1280 px, consulta com cadastro existente, profissionais e designação, prévia de importação, lista com CPF mascarado.

## Resultados locais comprovados

| Verificação | Resultado observado |
|---|---|
| `cargo fmt`, `cargo xtask check` | Aprovados (72 issues, 192 regras; política sobre 727 arquivos) |
| Clippy SSR com todos os alvos e WASM hidratado | Aprovados com `-D warnings` |
| Conjunto nativo | 211 aprovados, zero falhas, 120 ignorados (exigem PostgreSQL ou navegador) |
| Persistência com PostgreSQL | 48 aprovados (4 novos), migrações 1 a 10 |
| Aplicação com PostgreSQL | 47 aprovados em 309,74 s, execução serial (4 novos) |
| Migração do banco de desenvolvimento | Aprovada, usuário de execução conferido |
| API HTTP | 11 aprovados em 157,22 s (1 novo) |
| Compilação otimizada e limites | WASM 1.036.512 de 1.048.576 bytes; JS 9.179 de 81.920; CSS 12.781 de 61.440 |
| Navegador | Cadastros 18,37 s; documentos 16,45 s; histórico 63,79 s; organizações 40,36 s; permissões 49,95 s; todos aprovados |

Registros: [gates](issue-011/local/gates.txt), [nativo](issue-011/local/native.log), [persistência](issue-011/local/persistence.log), [aplicação](issue-011/local/application.log), [HTTP](issue-011/local/http.log), [navegador](issue-011/local/e2e-parties.log), [relatório da tela](issue-011/local/parties-interface.json), [compilação](issue-011/local/build.json).

Capturas: [vazia 360 px](issue-011/local/parties-empty-360.png), [cadastro existente 1280 px](issue-011/local/parties-existing-1280.png), [conta 360 px](issue-011/local/parties-bank-360.png), [conta 1280 px](issue-011/local/parties-bank-1280.png), [profissionais 360 px](issue-011/local/parties-professionals-360.png), [profissionais 1280 px](issue-011/local/parties-professionals-1280.png), [importação 360 px](issue-011/local/parties-import-360.png), [lista 1280 px](issue-011/local/parties-list-1280.png).

## Revisão adversarial própria

| Achado | Correção | Reteste |
|---|---|---|
| A primeira versão da tela estourava o orçamento do WASM inicial (1.078.187 de 1.048.576 bytes). Medições por parte mostraram que o custo vinha da quantidade de elementos dinâmicos, não de fechamentos | Formulários descritos por listas de campos e desenhados por um único código; blocos condicionais como elementos ocultos; envio sem tipos genéricos | Compilação: 1.036.512 bytes; percursos de navegador de todas as telas aprovados |
| Revogação de permissão simultânea a um ato de cadastro podia confirmar depois de o ato ter lido a permissão | Leitura das permissões trava as concessões em modo compartilhado: a revogação espera o ato, e o ato seguinte não as encontra | Suítes de persistência e aplicação |
| O hash guardado da operação de conta bancária era calculado sobre o número da conta, de baixa entropia | O hash usa um código protegido (HMAC com a chave da aplicação) do número; o resultado guardado nunca tem o número | Teste confere `operation_keys` sem o número |
| Administrador poderia ver contas por ser administrador | Permissões bancárias e CPF completo nunca implícitos, conferidos também por política do banco | Teste de aplicação e de banco |
| Recusas expostas ao usuário | Todas as mensagens em português com consequência e correção; documento não é repetido na mensagem; outra empresa e inexistente com a mesma resposta | Testes de aplicação e HTTP comparam código e texto |

Também revisado: empresa errada (isolamento no banco e na aplicação), versão antiga (conflito em parte, contato, conta, profissional e designação), duplicidade e repetição com a mesma chave e conteúdo diferente (`operation_key_reused`), usuário revogado na repetição, acesso direto por identificador e preservação dos campos após erro. Não há cálculo monetário nesta etapa.

## Limites que permanecem

- **Orçamento do WASM inicial**: restam cerca de 12 KiB. As próximas telas precisarão de divisão do pacote por rota ou de redução de código; sem isso, a issue seguinte com interface estoura o limite. Registrado como risco para o responsável pelo produto.
- A lista mostra os 50 primeiros cadastros da busca; a API aceita deslocamento (`inicio`), mas a tela ainda não tem paginação. Com mais cadastros, a pessoa refina a busca.
- Busca por um CPF completo encontra o cadastro (exibido mascarado) para quem só consulta cadastros: quem conhece o CPF descobre se a pessoa é cliente ou fornecedor da empresa. Aceito pela decisão 0006 por uso operacional; revisável.
- Alteração simultânea de dois profissionais para o mesmo CPF ou registro pode terminar em "não foi possível concluir agora" em vez da mensagem de duplicidade (a conferência prévia não trava o índice); nada é gravado.
- Chave PIX, conta de terceiro, estrangeiro sem documento brasileiro e paginação de profissionais ficam fora desta etapa.
- O campo de data do navegador segue o idioma do sistema (o executor de testes estava em inglês).
- O percurso de navegador cobre o administrador; a ausência da seção bancária para quem só consulta cadastros está coberta em aplicação e HTTP, não no navegador.
- Cenários integrados (comprovante preso à revisão da conta, parte inativa fora de novos contratos, CNPJ alfanumérico em contrato, fatura e pagamento, profissional em ART e comissão) pertencem à issue 70. Execução em CI (PostgreSQL 17.7) não foi feita nesta etapa. Esta etapa não declara prontidão comercial (issue 72).
