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

## Correções pós-revisão

Objeto: correção dos achados da [revisão adversarial independente](issue-011/local/pos-revisao/mutacoes.log) da issue 11 (1 bloqueante, 4 importantes, 7 menores), sobre a base `abda7f0`. As seções anteriores continuam válidas para o commit original e não foram reescritas; esta seção descreve o objeto realmente testado depois da correção. Commit testado: ver "Commit testado" ao fim desta seção.

Método: para cada achado, um teste escrito antes da correção e executado contra o código sem alteração; a saída real está em [mutacoes.log](issue-011/local/pos-revisao/mutacoes.log). Depois da correção, as mesmas suítes completas foram executadas. Dados fictícios, PostgreSQL 16.15 local.

| Achado | Correção | Teste (falha antes, passa depois) |
|---|---|---|
| B1. Busca pelo início do documento revelava o CPF completo a quem só consulta | Sem Ver CPF completo, o documento só encontra CNPJ (`kind='company'` na consulta); CPF não é pesquisável, nem pelo início nem completo. Conferência de CPF (consulta prévia de pessoa e de profissional, inclusão de pessoa física, prévia e confirmação de importação com CPF) só para quem tem Cadastrar e alterar (`403 cpf_check_denied`), com cota de 30 por hora por pessoa na empresa (`429`) e evento `party_cpf_checked` com CPF mascarado | `cpf_is_not_searchable_without_full_cpf_and_checks_are_restricted_limited_and_audited` (antes: busca "012" devolvia a pessoa com `***.345.678-**`); HTTP `parties_http_search_stays_out_of_the_address_and_never_matches_cpf` |
| I1. Ato de cadastro ou bancário confirmava depois da retirada do vínculo | Todo ato de cadastro trava a empresa em modo compartilhado e relê vínculo e permissões depois da trava; as alterações de vínculo travam a mesma linha para alteração | `deactivation_or_revocation_committed_during_an_act_prevails` parte (a): antes, "Cadastro atualizado" depois da saída; agora o ato espera e é recusado (`organization_unavailable`), versão inalterada |
| I2. Permissões bancárias e de CPF voltavam sozinhas ao retomar o vínculo | Ao aceitar convite ou aprovar solicitação de quem já teve vínculo, Ver CPF completo e as permissões bancárias são retiradas na mesma transação, com motivo e evento `party_capability_revoked` | `sensitive_capabilities_do_not_return_when_membership_is_resumed` (antes: tesoureiro readmitido voltava a ver contas e CPF) |
| I3. Conta cifrada com a chave de autenticação, sem identificador, e falha de abertura derrubava a tela | Chave própria `CANTEIRO_PARTY_DATA_KEY` (`identificador:chave`), recusada se igual à de autenticação; envelope `[2][identificador][nonce][cifrado]` com o identificador no contexto autenticado; chaves anteriores em `CANTEIRO_PARTY_DATA_PREVIOUS_KEYS` só para abrir; revisão que não abre mostra a máscara com aviso na própria linha; sem chave, conta nova recusada com `bank_keys_unavailable`. Procedimento de troca em [segurança e acesso](../seguranca-acesso.md#8-configuração-por-ambiente) | `unreadable_bank_revision_becomes_a_local_notice` (antes: `unavailable` na tela inteira); unidade `current_key_seals_and_previous_keys_still_open`, `configuration_refuses_weak_or_ambiguous_keys` |
| I4. Testes faltantes | (a) revogação concorrente ao ato bancário; (b) motivo ausente, em branco, curto e com quebra de linha; (c) fórmulas `=`, `+`, `-`, `@` em nome, nome fantasia e município na exportação; (d) CPF por prefixo; (e) vínculo desativado durante o ato e reativação | (a) parte (b) do teste de corrida; (b) `bank_reason_required_...`; (c) `export_neutralizes_formulas_...`; (d) teste de B1; (e) testes de I1 e I2. Em (b) e (c) o comportamento já estava correto antes: faltava o teste |
| M1. Limite citava aceite inexistente na decisão 0006 | A decisão 0006 (D5) passa a registrar o que foi aceito depois da correção de B1; a frase antiga deixa de valer (ver limites abaixo) | Documental |
| M2. Código da prévia calculável pelo cliente | HMAC com a chave do servidor sobre empresa, pessoa e texto; comparação em tempo constante | `export_neutralizes_formulas_and_import_needs_the_server_preview` (antes: SHA-256 calculado no cliente era aceito); a prévia de uma pessoa não serve a outra |
| M3. Código do número calculado antes da normalização | Código sobre o número normalizado | Parte de `bank_reason_required_...` (antes: `12345-6` e `123456` com a mesma chave davam `operation_key_reused`) |
| M4. Banco não conferia autoria nas tabelas de cadastro | Migração `0011_parties_review.sql`: políticas restritivas para `created_by`, `updated_by`, `granted_by` e `revoked_by` iguais à pessoa da transação | `authors_must_be_the_transaction_actor_and_capability_history_is_kept` (antes: inserção com autor de outra pessoa aceita) |
| M5. Reconcessão apagava a retirada anterior | Tabela permanente `organization_capability_history`, preenchida por gatilho; comentário da tabela corrigido | Mesmo teste de persistência (três ocorrências preservadas; alteração recusada) |
| M6. CPF completo no endereço | Termo de busca no cabeçalho `X-Canteiro-Busca`; `busca` no endereço responde `400` | HTTP `parties_http_search_...` (antes: `200` para `?busca=01234567890`); unidade `search_comes_only_from_one_percent_encoded_header` |
| M7. Leitura de contas completas sem registro | Evento `bank_accounts_viewed` (pessoa, cadastro, revisões abertas, sem números) sempre que a resposta leva números completos | Parte de `bank_reason_required_...` |

Mudança rastreável em teste existente: `permissions_versions_inactivation_and_import_preview_are_enforced` contava todos os eventos de auditoria para afirmar que a prévia de importação não grava. A prévia continua sem gravar cadastros, contas ou designações; como o texto do teste tem CPF, ela agora registra a conferência (B1). O teste passou a conferir as três contagens de cadastro sem mudança e um evento de auditoria a mais.

### Resultados locais da correção

Commit testado: `6d1ae75` (código da correção). Nesse commit este arquivo de validação saiu corrompido por um erro de edição (texto repetido entre os caracteres); o commit seguinte, só de documentação, restaura o conteúdo e registra este hash, sem mudar código.

Ambiente: PostgreSQL 16.15 local, chave de dados de cadastro fictícia gerada fora do repositório. Registros completos em `docs/validacao/issue-011/local/pos-revisao/`.

| Verificação | Resultado |
| --- | --- |
| `cargo fmt --all -- --check` | Aprovado |
| `cargo xtask check` | Plano aprovado: 72 issues, 192 regras; política aprovada: 784 arquivos |
| Clippy SSR (`--workspace --all-targets`) e WASM (`hydrate`) | Sem avisos (`clippy.full.log`) |
| Testes nativos (`cargo test --locked --workspace`) | 221 aprovados, 0 falhas, 128 ignorados (dependem de banco) |
| Persistência com banco | 49 aprovados, 0 falhas |
| Aplicação com banco | 53 aprovados, 0 falhas (304,17 s) |
| HTTP com banco | 12 aprovados, 0 falhas (150,63 s) |
| `cargo xtask build` e orçamento | WASM 1.037.137 de 1.048.576 B (antes 1.037.363); JS 9.180 de 81.920 B (antes 9.179); CSS 12.781 de 61.440 B |
| E2E cadastros (inclui busca sem termo no endereço) | Aprovado (18,58 s) |
| E2E permissões (`access`) | Aprovado (46,89 s) |
| E2E organizações | Aprovado (38,15 s) |

Os testes de persistência, aplicação e HTTP rodaram antes do último ajuste do cliente WebAssembly (codificação percentual compartilhada com a tela de organizações), que não toca o servidor; build, orçamento, e2e, clippy e testes nativos rodaram depois dele, sobre a versão final. Capturas: `parties-list-1280.png` e `parties-bank-360.png`, conferidas visualmente (lista, consulta prévia, conta bancária em duas revisões, sem número completo exposto fora da área autorizada).

### Revisão adversarial da correção

- Ordem de travas (I1): o ato de cadastro trava a empresa em modo compartilhado antes de qualquer outra linha; as alterações de vínculo travam a empresa para alteração antes do vínculo. A ordem é a mesma nas duas transações, sem espera circular. Atos de cadastro simultâneos não esperam uns pelos outros (`concurrent_inclusions_of_the_same_document_record_only_one` e a inclusão simultânea do teste de aplicação continuam aprovadas). Concessão de permissões segue travando para alteração.
- Empresa errada e versão antiga: sem mudança de comportamento; testes anteriores aprovados.
- Repetição: o código do número agora é estável para grafias equivalentes; conteúdo diferente com a mesma chave continua `operation_key_reused`.
- Comunicação: `cpf_check_denied` e `bank_keys_unavailable` dizem a consequência, o motivo e como resolver; o aviso de revisão ilegível fica na linha da revisão, sem nomes internos.
- Orçamento do WASM: a tela mudou só no envio do termo de busca; a codificação percentual passou a usar um único código compartilhado com as telas de organizações e do protótipo.

### Limites que permanecem depois da correção

- Quem tem Cadastrar e alterar ainda confirma se um CPF que já conhece existe na empresa (consulta prévia, inclusão recusada por duplicidade ou prévia de importação). É o uso operacional aceito na decisão 0006 (D5), limitado pela cota e registrado na auditoria. A inclusão recusada por duplicidade consome a cota, mas não gera evento próprio, porque a transação recusada não grava.
- A cota usa o mesmo mecanismo de limites da autenticação, por pessoa e empresa; não há tela de acompanhamento dessas conferências além do histórico de auditoria.
- Revisões de conta são permanentes e não são recifradas: a chave anterior precisa continuar configurada enquanto houver revisão que dependa dela. Contas gravadas antes desta correção, em bases de desenvolvimento, usam o envelope anterior e aparecem como ilegíveis; não há dado real nesse formato.
- A versão da 0006 continua aguardando confirmação do responsável pelo produto.

## Correções pós-revisão, rodada 2

Objeto: achados de `reviews/011-fix.md` (1 bloqueante, 3 importantes, 5 menores) sobre os commits `6d1ae75` e `4870455`, corrigidos sobre a base `283f3e3`. As seções anteriores ficam preservadas como registro do que foi testado antes. Evidências em `docs/validacao/issue-011/local/pos-revisao-2/`; os testes novos que falham sem a correção estão em `mutacoes.log`, com a saída real de cada execução.

| Achado | Correção | Teste que exercita |
| --- | --- | --- |
| B1-R prévia de importação revelava CPF em lote gastando 1 da cota | Sem Ver CPF completo, a linha de pessoa física fica `pending` ("o CPF é conferido na confirmação") e nada é conferido, cobrado ou registrado na prévia. A confirmação cobra uma conferência por linha de pessoa física antes de consultar, recusa inteira a operação acima da cota (`429`, nada gravado), registra cada CPF mascarado com origem ("Importação, linha N") e resultado, e recusa só a linha cujo CPF já existe, com o número na mensagem. Com Ver CPF completo, a prévia mostra as linhas já cadastradas e também cobra e registra por linha | `import_preview_never_reveals_cpf_and_confirmation_charges_and_audits_each_cpf`: antes, a linha do CPF existente saía `existing` ("Já cadastrado nesta empresa"); depois, `pending`, lote de 31 CPFs sem revelação, confirmação do lote recusada sem cobrança, cota igual ao número de CPFs conferidos |
| I-a cópia da 0011 lia zero linhas sob RLS forçada | Migração `0013_capability_history_backfill.sql`: `NO FORCE` nas duas tabelas só durante a cópia, `ON CONFLICT DO NOTHING` (não duplica o que o gatilho já gravou), `FORCE` em seguida. Nenhuma migração existente foi editada | `capabilities_granted_before_the_history_are_copied_once`: base migrada até 0010 com concessão vigente e retirada, nova concessão entre 0011 e 0012, migração completa; o histórico tem as três linhas, uma por versão, e a RLS volta forçada. Sem a 0013 só a concessão posterior aparece |
| I-b cota conferida em segunda conexão com a empresa travada | A cota de CPF é gravada na transação do próprio ato (`AuthTransaction::attempt`, com peso), sem pedir outra conexão. Recusa por cota desfaz a transação inteira e nada foi consultado | `cpf_quota_uses_the_act_connection_and_refused_duplicates_are_audited`, com conjunto de 1 conexão: antes, `unavailable` depois da espera pela conexão; depois, inclusão e consulta concluem |
| I-c inclusão recusada por duplicidade sem registro; textos divergentes | Ponto de salvamento antes da reserva da chave: na recusa por CPF já cadastrado (pessoa física, profissional com CPF), o ato é desfeito, a conferência é cobrada e registrada ("Inclusão recusada", resultado) e só isso é confirmado. Decisão 0006 (D1, D4, D5, D6), `cadastros.md`, `persistencia.md` e `seguranca-acesso.md` alinhados ao comportamento | Mesmo teste: dois registros "Inclusão recusada" com CPF mascarado, cota 2, nenhum cadastro gravado. Antes, a auditoria e a cota ficavam em 0 |
| M-a Cadastrar e alterar voltava na retomada | Incluída na retirada automática, com motivo e auditoria | `sensitive_capabilities_do_not_return_when_membership_is_resumed` (falha com a lista antiga) |
| M-b retomada por pedido de acesso e por vínculo vencido sem teste | O mesmo teste percorre convite aceito, pedido de acesso aprovado e vínculo vencido pelo prazo, cada um com três retiradas registradas | Mutações que tiram a retirada de cada caminho fazem o teste falhar no caminho correspondente |
| M-c histórico aceitava inserção direta com outro autor | Gatilho do histórico `SECURITY DEFINER` (ainda sob RLS forçada); o papel de execução perde `INSERT` no histórico, conferido ao conectar | `authors_must_be_the_transaction_actor_and_capability_history_is_kept`: inserção direta da próxima versão, com outro autor ou com o próprio, recusada (`42501`); com o privilégio antigo era aceita |
| M-d espera do teste de corrida não provava a trava | Asserções de espera retiradas; a prova é a recusa depois da confirmação (`organization_unavailable`, `bank_denied`). A frase "o ato esperou a trava da empresa" do `mutacoes.log` anterior descreve o efeito da trava explícita do teste, não da correção | `deactivation_or_revocation_committed_during_an_act_prevails` |
| M-e sem como saber quantas revisões dependem de cada chave | `canteiro-db party-key-usage` conta revisões por envelope e identificador de chave, com a credencial de migração, numa transação sempre desfeita; não lê números. Decisão de não recifrar registrada na 0006 (D4) | Teste de persistência das contas: contagem `(1, sem chave, 1)` e `(2, chave 2, 1)`, RLS continua forçada. Na base de desenvolvimento: 4 revisões no envelope antigo e 4 na chave 1 |

Revisão própria desta rodada: a cobrança passou a ocorrer depois da detecção de repetição, então a repetição com a mesma chave devolve o resultado guardado sem nova conferência (coberto no teste de I-b, cota inalterada na repetição). Ordem de travas: sessão, empresa em modo compartilhado, linha da cota da pessoa, auditoria; nenhuma transação toma a cota depois da auditoria, e a cota é por pessoa e empresa, então só atos da mesma pessoa se ordenam por ela. Recusa por cota acontece antes de qualquer consulta de CPF, então desfazer a cobrança não esconde revelação. Manutenção direta em `organization_capabilities` fora da aplicação precisa definir `canteiro.tenant_id`, porque o gatilho grava o histórico sob a RLS do dono; o teste de corrida passou a fazer isso.

### Resultados locais da rodada 2

| Verificação | Resultado |
| --- | --- |
| `cargo fmt --all -- --check` | Aprovado |
| `cargo xtask check` | Plano aprovado: 72 issues, 192 regras; política aprovada: 811 arquivos |
| Clippy SSR e WASM | Sem avisos (`clippy.full.log`) |
| Testes nativos | 239 aprovados, 0 falhas, 132 ignorados |
| Persistência com banco | 50 aprovados, 0 falhas |
| Aplicação com banco | 56 aprovados, 0 falhas (335,83 s) |
| HTTP com banco | 12 aprovados, 0 falhas (171,54 s) |
| `cargo xtask build` e orçamento | WASM 1.039.428 de 1.048.576 B (inalterado); JS 9.177; CSS 12.781 |
| E2E cadastros | Aprovado; prévia com a linha de pessoa física "conferida na confirmação" (`parties-import-360.png`, conferida visualmente) |
| E2E permissões e acesso de conta | Aprovados |

O PostgreSQL local (16.15; CI usa 17.7) foi reiniciado durante a rodada; todas as suítes com banco foram executadas de novo depois do reinício e os números acima são dessa execução. A primeira execução HTTP depois do reinício falhou com `429 rate_limited` no acesso, porque a base de desenvolvimento acumulava tentativas de execuções seguidas; os limites dessa base descartável foram limpos (`http-preparo.log`) e a suíte passou inteira. O commit testado é registrado logo abaixo.

### Limites que permanecem depois da rodada 2

- Quem cadastra, sem Ver CPF completo, ainda descobre na confirmação se um CPF que testa já existe, ao custo de uma conferência da cota e de um registro por CPF, e o CPF novo vira cadastro. É o uso operacional aceito em D5, agora sem atalho em lote.
- Importar mais de 30 pessoas físicas por hora exige dividir o texto.
- Concessões anteriores à 0011 entram no histórico só com a situação em que estavam; versões intermediárias não foram registradas e não são inventadas.
- Revisões de conta continuam permanentes e não recifradas; a contagem por chave indica quando uma chave anterior pode sair da configuração.
- A decisão 0006 continua aguardando confirmação do responsável pelo produto.

Commit testado na rodada 2: `79d7f85` (código idêntico ao da árvore em que as suítes acima rodaram; o commit só acrescentou esta validação e as evidências). Na conferência final, `cargo xtask check` contou 821 arquivos na política, por causa das evidências novas.

## Correções pós-revisão, rodada 3

Objeto: achados de `reviews/011-fix2.md` (0 bloqueantes, 2 importantes, 6 menores) sobre `79d7f85` e `2b77c44`, corrigidos sobre a base `12ab2e1`. As seções anteriores ficam preservadas. Evidências em `docs/validacao/issue-011/local/pos-revisao-3/`; `mutacoes.log` traz a saída real dos testes novos executados contra `12ab2e1`, antes da correção.

| Achado | Correção | Teste que exercita |
| --- | --- | --- |
| I-1 alteração de profissional não via o CPF de outro profissional quando o registro era o do próprio alvo | CPF e registro conferidos em consultas separadas, sem `LIMIT 1` e sem contar o próprio alvo (`professional_identity_taken`). A violação de unicidade na gravação (inclusão concorrente) volta como duplicidade (`ProfessionalUpdate::Duplicate`), com a mesma recusa: cota cobrada, registro "Alteração recusada" e mensagem "CPF ou registro já cadastrado" | `updating_a_professional_to_another_professionals_cpf_is_a_charged_audited_duplicate`: antes, `unavailable` sem cota nem registro (`mutacoes.log`); depois, `professional_exists`, cota +1, registro mascarado. Persistência: `designation_needs_work_or_contract_and_never_creates_access` confere a consulta separada e o `23505` como `Duplicate` |
| I-2 quem tem Ver CPF completo pagava a prévia e a confirmação | Decisão: quem tem Ver CPF completo já vê e busca os CPFs, então não paga a cota por CPF; as conferências continuam registradas. A recusa distingue operação maior que 30 ("até 30 pessoas físicas") de cota insuficiente ("Restam N conferências"). Decisão 0006 (D5) e `cadastros.md` atualizados | `full_cpf_viewers_pay_no_cpf_quota_and_quota_messages_say_what_remains`: prévia e confirmação de 20 pessoas físicas e lote de 31, sem cobrança, 40 registros; sem a permissão, 31 recusado com o número e, com 25 usadas, 10 recusado com "Restam 5". Antes, a confirmação das 20 era recusada (`mutacoes.log`) |
| M-1 textos prometiam `party_cpf_checked` em toda conferência; origem errada na alteração | Texto corrigido: a conferência sem inclusão fica em `party_cpf_checked`; inclusão e alteração feitas ficam no próprio registro, com o CPF mascarado (a alteração de profissional passou a registrar o CPF mascarado e o anterior, quando muda). Origem "Alteração recusada" passada como parâmetro | Teste de I-1 (origem e CPF mascarado do registro de alteração) |
| M-2 histórico sem rótulo para conferência de CPF e consulta de contas | Rótulos "CPF conferido", "Números de conta consultados" e dos campos novos | Revisão do código; a tela do histórico usa a mesma função |
| M-3 prévia chamava de "novos" as linhas a conferir | `pending_count` próprio; resumo "N novos · N a conferir na confirmação · ...", sem separar o que já existe | Testes de prévia (contagens) e e2e de cadastros (`parties-import-360.png`, conferida visualmente) |
| M-4 `party-key-usage` não dizia quais contas registrar de novo | Conta à parte a revisão vigente e lista empresa, cadastro e conta (sem número) de cada revisão vigente por chave. A trava das tabelas durante a contagem continua e está documentada (`seguranca-acesso.md`, `persistencia.md`, saída da ferramenta) | Teste de persistência das contas: revisão antiga sem vigente, chave 2 com a conta listada, RLS forçada nas duas tabelas |
| M-5 limpeza de limites sem registro; suíte HTTP dependia de estado residual | Cada arranjo HTTP chega de um endereço de rede próprio e aleatório, então os limites por rede de execuções anteriores não recaem sobre a nova. Nesta rodada não houve limpeza: a base tinha 523 linhas de limites (maior contagem 76) e a suíte passou (`http-preparo.log`). Sobre a rodada 2: o `DELETE 1800` de `pos-revisao-2/http-preparo.log` foi feito com `canteiro_test_admin` em `canteiro_development`, base local descartável deste executor, com dados fictícios | Suíte HTTP completa |
| M-6 comentário do teste descrevia um lote que o teste não montava | Lote de 31 CPFs que variam só nas três primeiras posições, com o miolo do CPF existente, que está no lote; a linha dele também sai `pending` sem Ver CPF completo e `existing` com a permissão | `import_preview_never_reveals_cpf_and_confirmation_charges_and_audits_each_cpf` |

Revisão própria: a isenção vale só para quem tem Ver CPF completo vigente no momento do ato (mesma leitura de permissão do restante do ato) e também na recusa por duplicidade; quem não tem a permissão continua com a cobrança antes de qualquer consulta. A mensagem de cota insuficiente usa a contagem da própria transação, que é desfeita na recusa, então informar o restante não cobra nada. `AuthError` passou a aceitar mensagem montada (`Cow<'static, str>`), sem mudar as demais mensagens.

### Resultados locais da rodada 3

| Verificação | Resultado |
| --- | --- |
| `cargo fmt --all`, `cargo xtask check` | Aprovados |
| Clippy SSR e WASM | Sem avisos |
| Testes nativos | 252 aprovados, 0 falhas (`native.log`) |
| Persistência com banco | 51 aprovados, 0 falhas (`persistence.log`) |
| Aplicação com banco | 62 aprovados, 0 falhas (360,52 s) (`application.log`) |
| HTTP com banco | 12 aprovados, 0 falhas (165,24 s) (`http.log`); exige também `CANTEIRO_MIGRATION_DATABASE_URL` desde a rodada 4 da issue 10 |
| `cargo xtask build` e orçamento | WASM 1.038.881 de 1.048.576 B; JS 9.177; CSS 12.781 (`budget.json`) |
| E2E cadastros | Aprovado (`e2e-parties.log`) |

PostgreSQL local 16.15 (CI usa 17.7).

### Limites que permanecem depois da rodada 3

- Quem cadastra sem Ver CPF completo ainda descobre na confirmação se um CPF que testa já existe, ao custo de uma conferência e de um registro por CPF (uso aceito em D5).
- Sem Ver CPF completo, importar mais de 30 pessoas físicas por hora exige dividir o texto.
- `party-key-usage` trava as tabelas de contas enquanto conta; rodar fora do horário de uso.
- A decisão 0006 continua aguardando confirmação do responsável pelo produto, agora com a isenção da cota para quem tem Ver CPF completo.

## Rodada 4: revisão da terceira correção (`011-fix3`)

Objeto: base `4139c00` com as correções desta rodada (commit "fix: corrigir achados da revisão da terceira correção da issue 11 e do orçamento WASM"). Revisão com 0 bloqueantes, 1 importante e 4 menores; I-1, M-3 e M-4 tratam do orçamento WASM ([decisão 0008](../decisoes/0008-orcamento-wasm.md), evidências em [orcamento-wasm](orcamento-wasm/manifest.json)).

| Achado | Correção | Verificação |
| --- | --- | --- |
| I-1 `xtask build` não garantia as mesmas flags no servidor e no navegador | Flags impostas por `CARGO_ENCODED_RUSTFLAGS` (maior precedência do Cargo) nas duas compilações; `CARGO_TARGET_*_RUSTFLAGS` ou `CARGO_BUILD_RUSTFLAGS` no ambiente param a compilação com explicação; `build.json` registra `rustflags`, `rustflags_source` e `ignored_environment`. A forma anterior passava a flag duas vezes (conferido com `cargo build -v`) | Testes do `xtask` `target_rustflags_in_the_environment_stop_the_build` e `imposed_flags_match_the_repository_configuration`; `orcamento-wasm/impressao-artefatos.log` (recusa real e navegador sem recompilar depois do `xtask`) |
| M-1 sem teto de registros "CPF conferido" para quem tem Ver CPF completo | Prévia e confirmação de importação de quem é isento geram um único registro por operação, com quantidade, já cadastrados e números das linhas, sem CPF. Quem paga a cota mantém um registro por CPF | `full_cpf_viewers_pay_no_cpf_quota_and_quota_messages_say_what_remains` (prévia de 500 linhas gera 1 registro) e `import_preview_never_reveals_cpf_and_confirmation_charges_and_audits_each_cpf`; os dois falham no código anterior (`mutacoes.log`) |
| M-2 caminho do erro de unicidade e exclusão do próprio CPF sem teste | Teste da aplicação: B mantém o próprio CPF (aceito, sem registro de conferência); duas alterações simultâneas para o mesmo CPF, com a primeira segurada pela trava da cadeia de auditoria depois do `UPDATE`, a segunda recebe a violação de unicidade, recusa com `professional_exists`, cota +1 e "Alteração recusada". Persistência: próprio CPF com exclusão do alvo. Comentário do teste antigo corrigido | `own_cpf_is_kept_and_concurrent_updates_to_the_same_cpf_refuse_the_second` falha quando `professional_update` não traduz o 23505 (`mutacoes.log`) |
| M-3 afirmações sem evidência | Percentuais por crate e tamanho da seção de código retirados da 0008; registro de hidratação marcado como resumo | Leitura da 0008 e do registro |
| M-4 captura reaproveitada e WASM não recompilado | WASM recompilado do zero pelo `xtask` (`build-fix3.json`, 39,98 s), orçamento 607.884 B (`budget-fix3.json`), capturas de cadastros refeitas sobre esse artefato | `orcamento-wasm/e2e-parties-fix3.log` |

### Resultados locais da rodada 4

| Verificação | Resultado |
| --- | --- |
| `cargo fmt --all --check`, `cargo xtask check` | Aprovados |
| Clippy SSR e WASM | Sem avisos |
| Testes nativos | 266 aprovados, 0 falhas (`pos-revisao-4/native.log`) |
| Persistência com banco | 52 aprovados, 0 falhas |
| Aplicação com banco | 67 aprovados, 0 falhas (343,41 s) |
| HTTP com banco | 12 aprovados, 0 falhas (149,50 s) |
| `cargo xtask build` e orçamento | WASM 607.884 de 1.048.576 B; JS 9.190; CSS 12.781 |
| E2E cadastros | 1 aprovado |

PostgreSQL local 16.15 (CI usa 17.7).
