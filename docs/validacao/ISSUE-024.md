# Validação da issue #24

## Objeto

Serviços contratados e orçamento de referência: fotografia econômica dos itens da base de cada obra (revisão aprovada do orçamento ou escolha de fornecedor aprovada), separada do catálogo e do orçamento editável, com rastreio até a revisão ou a proposta, data do preço e origem justificada; valor calculado do contrato pela soma exata dos itens; incidência percentual com título e item, taxa, lista versionada de títulos elegíveis, exclusões e inclusões sem ciclo; rateio entre obras somando 100%; participação das obras; dimensões por unidade; marca da revisão base como vinculada a contrato na formalização. Escolhas do produto na decisão [0022](../decisoes/0022-servicos-contratados.md), pendentes de confirmação, com a opção mais restritiva; cálculos na política `C360-CONTRATO-SERVICOS-1` ([cálculos 3.4](../regras/calculos.md)).

Testado: ramo `claude/charming-curie-n1nhbt` a partir do commit base `6646c12` ([gates/base-commit.txt](issue-024/local/gates/base-commit.txt)), com as alterações desta issue ainda não integradas; o commit da entrega é o que contém este arquivo. PostgreSQL local 16.15 (a integração contínua usa 17.7). Bancos de teste descartáveis por teste e o banco de desenvolvimento local. Dados fictícios em todos os testes.

Entregas:

- Migração `0045_contract_services.sql` (quatro tabelas, fotografia e retirada por gatilho, guardas, políticas de leitura, `contract_ready` com os serviços, `contract_service_checks`, marca `contract_linked` na formalização e guarda da revisão com essa única mudança nova) e permissões do papel de execução em `crates/persistence/src/migration.rs`.
- Domínio `crates/domain/src/contract_services.rs` (incidência, ordem topológica, taxa, rateio, participação, dimensões, pendências do item).
- Persistência `crates/persistence/src/contract_services.rs`; serviço `crates/application/src/auth/organizations/contract_services.rs` (submódulo de `contracts.rs`, que passa a calcular o valor pelos serviços e listar o que falta neles); comandos e visões em `crates/contracts/src/contracts.rs`; mesma rota de comandos do contrato; quatro ações novas classificadas no histórico.
- Tela: seção "Serviços contratados" na ficha de `/contratos` (`crates/web/src/contracts/services.rs`), reaproveitando os componentes da ficha.
- Documentação: [contratos](../contratos.md), decisão 0022, cálculos 3.4, modelo de dados e persistência.

## Critérios de aceite

| Critério | Verificação |
|---|---|
| Alterar tabela ou orçamento posterior não modifica item contratado | Aplicação `contract_services_snapshot_incidences_and_formalization_follow_the_rules`: depois de incluir a obra, os preços dos itens da própria revisão base são trocados no banco (2 linhas a R$ 999); no banco os itens contratados seguem com 125,50 e 10,00 e a ficha mostra exatamente os mesmos itens. Banco: o gestor não muda preço, quantidade, unidade nem total, nem insere item com preço por instrução direta (`contract_services_database_refuses_direct_changes_and_strangers`). Prova S1. |
| Rateios por obra totalizam 100% e valores conciliam contrato | Domínio: 60.000/40.000 dão 60%/40%; três obras iguais somam 100 exatos; 60 + 30 recusado; R$ 100,00 em terços dá 33,34/33,33/33,33. Aplicação: rateio de 90% recusado com a soma na mensagem; rateio de 100% reparte o valor (R$ 53,20); participação da obra 100,00%; itens da obra conciliam com a base (R$ 532,00) e o calculado soma itens e incidência (R$ 582,20 = informado). Navegador: rateio digitado e valor da incidência mostrado. Provas C4. |
| Incidência percentual sobre título não inclui a si mesma nem duplica total | Domínio: exemplo de 5.1 (10.000,00 × 20% = 2.000,00), truncagem, autoinclusão e autoexclusão recusadas, inclusão só quando escolhida, ciclo recusado, títulos e exclusões conferidos. Aplicação: autoinclusão e ciclo recusados; incidência que inclui outra soma a base certa (585,20 × 5% = 29,26) e é recalculada quando a outra muda (582,20 → 29,11); retirada da incidência incluída recusada. Banco: autoinclusão e ciclo por instrução direta recusados. Provas C1, C2, C3, S3. |
| Item sem unidade, preço ou origem justificada impede formalização | Aplicação: preço digitado sem justificativa impede o envio (`contract_not_ready`) e a justificativa libera. Em contrato enviado, sem unidade, sem preço ou sem justificativa (cada um sozinho, por mudança direta no banco de teste): a aplicação recusa formalizar citando o motivo e o banco recusa a formalização direta pela pessoa com Formalizar contrato; restaurado, formaliza. Provas C6, S2. |

## Testes negativos exigidos

| Cenário | Onde |
|---|---|
| Empresa errada e pessoa sem vínculo | Banco, pelo papel de execução: pessoa de outra empresa, pessoa da empresa sem vínculo no contrato e quem só consulta a obra não leem itens, dimensões nem a conferência; quem consulta o contrato lê os itens. Aplicação: pessoa sem vínculo recebe `contract_unavailable`. HTTP: os quatro comandos novos recebem a mesma resposta 404 de contrato inexistente. Provas S4, S5. |
| Sem permissão | Aplicação: quem só consulta não justifica nem grava incidência (`contract_manage_denied`). |
| Versão antiga | Aplicação: justificativa com versão anterior, `version_conflict`. |
| Mesma chave | Aplicação: repetida com o mesmo conteúdo devolve o resultado (`replayed`); com outro conteúdo, `operation_key_reused`. HTTP: sem CSRF, 403; campo desconhecido (`line_total`), 400. |
| Concorrência | Aplicação: duas incidências gravadas ao mesmo tempo na mesma versão, uma grava e a outra recebe `version_conflict`. |
| Duplicidade | Itens repetidos na justificativa e na lista da incidência contam uma vez; item inexistente na justificativa, `contract_service_missing`. |
| Registro definitivo | Aplicação: depois do envio e da formalização, incidência e dimensão recebem `contract_locked`. Banco: no formalizado, justificativa, taxa, retirada de incidência e de dimensão recusadas. Prova S7. |
| Revisão vinculada | Aplicação: depois da formalização, `budget_revisions.contract_linked` verdadeiro na revisão base; a desaprovação é recusada com a mensagem de revisão vinculada a contrato (teste da issue 23 ajustado para esse código, a recusa do banco continua testada). Prova S6. |
| Dados pessoais | A justificativa de origem entra na lista de textos livres do histórico: só quem gere ou formaliza o contrato, o administrador com verificação em duas etapas e quem registrou a leem; o teste confere que o gestor a lê. Itens e dimensões só com Consultar no contrato. |
| Contratos privados | Nenhuma obrigação de contratação pública. |

## Regras desligadas

Cada regra foi desligada sozinha, na migração (aplicada ao banco de teste descartável), no domínio ou no serviço; o teste rodou e o arquivo foi restaurado por cópia (data nova). As 13 provas falharam como deveriam. Script e saídas em [regras-desligadas](issue-024/local/regras-desligadas/) ([registro](issue-024/local/regras-desligadas/registro.txt), com o SHA-256 de cada arquivo desligado e restaurado). SHA-256 das versões finais ([resumo](issue-024/local/regras-desligadas/resumo.txt)):

- `crates/application/src/auth/organizations/contract_services_tests.rs`: `81a9eda992811ddd7f777da4a3552dc1fe050dfa2839ce7323de6c13c37d1ffc`
- `crates/domain/src/contract_services.rs`: `9ded4b8c137940e65978ab1f1acd6c36739cfa7b2ad685fc4a85e6fdeb09f297`
- `crates/persistence/migrations/0045_contract_services.sql`: `0db4152c0215a6ce2ab69aa324fe748daf72b6cbfdfb88c6154fa4a6674e87da`
- `crates/application/src/auth/organizations/contracts.rs`: `1a9c1324835494b045c7e9ed9ec1af6b9010544a84777e02c5c4e32dc168a58c`

| ID | Regra desligada |
|---|---|
| C1 | Incidência truncada em duas casas |
| C2 | A própria incidência não entra na base |
| C3 | Inclusões sem ciclo |
| C4 | Rateio soma exatamente 100% |
| C5 | Dimensões somam só na mesma unidade |
| C6 | Preço digitado exige justificativa (servidor) |
| S1 | Banco: item com preço só pela fotografia |
| S2 | Banco: sem unidade, preço ou origem não formaliza |
| S3 | Banco: ciclo de incidências recusado |
| S4 | Banco: leitura só com Consultar no contrato |
| S5 | Banco: conferência só a quem tem vínculo |
| S6 | Banco: revisão marcada como vinculada na formalização |
| S7 | Servidor: serviços só mudam no rascunho |

## Gates

Registros em [gates](issue-024/local/gates/), todos depois da última mudança de código, numa só execução do roteiro (comandos no início de cada registro, chaves lidas de arquivo fora do repositório):

| Gate | Resultado |
|---|---|
| `cargo fmt --all --check` | rc=0 |
| `cargo xtask check` | rc=0 |
| Clippy SSR (`--workspace --all-targets -D warnings`) | rc=0 |
| Clippy WASM (`hydrate`, `wasm32-unknown-unknown`) | rc=0 |
| Testes nativos `cargo test --locked --workspace` | 442 passaram, 0 falharam, 294 ignorados (dependem de banco ou navegador) |
| Persistência com PostgreSQL (`--ignored`) | 106 passaram, 0 falharam |
| Aplicação com PostgreSQL (`--ignored --test-threads=1`) | 138 passaram, 0 falharam |
| HTTP (`canteiro-api --test auth`, banco de desenvolvimento) | 23 passaram, 0 falharam |
| `cargo xtask build` e `cargo xtask budget` | rc=0; WASM 1.001.102 de 1.048.576 B (Brotli), JS 9.266 B, CSS 16.678 B. O limite não foi alterado |
| Verificador de cálculo regenerado em `target/site` depois do orçamento | rc=0 |
| Navegador, comando e variáveis da CI, todos os 18 arquivos, sem filtro (`--no-fail-fast -- --ignored --nocapture`) | 26 passaram, 0 falharam |
| Banco de desenvolvimento | Migrado pelo papel de migração até a 0045 ([dev-migrate.log](issue-024/local/dev-migrate.log)) |

Capturas a 360 e 1280 px, abertas e conferidas: [ficha do gestor](issue-024/local/capturas/contracts-servicos-1280.png) ([360](issue-024/local/capturas/contracts-servicos-360.png)) e [consulta sem formulários](issue-024/local/capturas/contracts-servicos-consulta-1280.png) ([360](issue-024/local/capturas/contracts-servicos-consulta-360.png)). A 360 px as tabelas de itens e incidências rolam dentro da própria área; a página não rola na horizontal. Justificativa e incidência foram feitas só pelo teclado no ensaio.

## Revisão adversarial

Achados durante a implementação, corrigidos antes do commit:

- O primeiro teste de fotografia usava o identificador de uma pessoa no lugar da revisão: a troca de preços não alterava nada e o teste passava sem provar. Corrigido, e o teste passou a conferir que a troca alterou 2 linhas do orçamento.
- A origem do item repetia "Orçamento" antes do nome do orçamento; corrigido depois de abrir a captura.
- Formulário de dimensão repetia identificadores com mais de uma obra; virou um só formulário com a escolha da obra.
- A tabela de itens ficava espremida a 360 px; passou a rolar dentro da própria área, alcançável pelo teclado.
- Itens repetidos na justificativa geravam conflito de versão confuso, e repetidos na lista da incidência, recusa genérica; passaram a contar uma vez, com limites de tamanho.
- A justificativa de origem é texto livre: entrou na lista de textos mascarados do histórico.

## Limites que ficam

- Rateio e participação foram testados pela aplicação com uma obra (100%); com várias obras, só pelo domínio (60/40, terços). Contrato com duas obras de orçamentos diferentes não tem teste de aplicação nem de navegador.
- Linha omitida e proposta equalizada na escolha de fornecedor: a regra (sem preço, ou soma diferente da decisão, impede formalizar) está no banco e no serviço, mas o teste a exercita trocando o item no banco de teste, não por uma cotação com linha omitida.
- Origem raiz pelo catálogo (data do preço igual à competência da edição) está na fotografia, mas os testes usam itens de preço digitado.
- Saldo ainda sem execução = total contratado; execução, medição, aditivos e correção depois da formalização ficam para as etapas próprias. Rateio municipal (CT-08) e ata de manutenção sem quantidade (CT-09, issue 51) ficam fora.
- O navegador cobre a ficha do gestor (itens, justificativa pelo teclado, recusa de taxa com os campos mantidos, incidência com rateio, dimensão) e a consulta; envio e formalização com serviços estão cobertos pela aplicação e pelo banco.
- PostgreSQL local 16.15; a integração contínua usa 17.7 e não foi executada nesta máquina.
- Nada disso afirma aprovação comercial; a aceitação é do responsável pelo produto.

## Correção das revisões 023-fix e 024 (29/12/2026)

Revisões independentes da correção da issue 23 (achados I-A, I-B e m1 a m12) e da entrega da issue 24 (B1, I1 a I3 e m1 a m6), guardadas fora do repositório. Testado: ramo `claude/charming-curie-n1nhbt` a partir do commit `d9e4e44` ([base-commit.txt](issue-024/local/correcao/gates/base-commit.txt)). Migração nova `0046_contract_services_review.sql`; nenhuma migração anterior foi alterada. Decisões novas, todas **pendentes de confirmação do responsável pelo produto** onde indicado: 0020 C21, 0021 K21 e K22, 0022 S14 a S18.

### Revisão 024

| Achado | O que recebeu |
|---|---|
| B1 preço de catálogo alterado entra como catálogo | **Corrigido** (S14, opção mais restritiva). A fotografia segue a cadeia de cópias e só marca catálogo quando o preço da origem raiz é o de referência da edição e nenhum elo mudou o preço; senão, "preço digitado ou alterado no orçamento", data da aprovação e justificativa exigida. Encontrado junto: a fotografia perdia a competência da edição quando o gestor não consultava catálogos (a política de leitura de `catalog_editions` não aceitava a marca do dono); corrigido na 0046. Teste `contract_services_catalog_price_changed_counts_as_typed_and_note_is_hidden` (SRV-1 do catálogo com a data 01/03/2025; SRV-2 do catálogo por 8,00 alterado para 10,00 vira digitado, com pendência de justificativa). Provas K01 e K02. |
| I1 justificativa visível a quem só consulta | **Corrigido** (S15): a ficha mostra o texto só a quem gere ou formaliza, ao administrador com verificação em duas etapas e a quem registrou; os demais leem que há texto registrado. O histórico já mascarava. Mesmo teste; prova K03. Leitura direta pelo papel de execução com Consultar segue como limite (igual aos motivos da capa). |
| I2 base desaprovada e aprovada de novo | **Corrigido** (S16, opção mais restritiva): a obra guarda o ato de aprovação usado na fotografia (`contract_work_base_acts`, com retropreenchimento); outra aprovação depois da inclusão, mesmo com o mesmo valor, deixa a base sem valer até retirar e incluir a obra. Teste `contract_services_base_approved_again_stops_counting` (desaprovada, descrição mudada, aprovada de novo: aviso, obra sem valer, conferência do banco falsa, envio recusado; retirada e incluída, volta a valer com a descrição nova). Prova K04. |
| I3 escolha equalizada nunca vira contrato e a saída é impossível | **Corrigido** (S17, opção mais restritiva): escolha com item sem preço cotado não é aceita como base, na aplicação (`contract_choice_incomplete`, com a saída "use a revisão aprovada do orçamento") e no banco (gatilho na inclusão da obra). Teste `contract_services_choice_with_unquoted_item_is_not_a_base`: a cotação real é aprovada e a linha é trocada para omitida direto no banco de teste (a equalização pelo fluxo não foi exercitada); com a linha cotada de novo, a mesma escolha vira base. Provas K05 e K06. |
| m1 limites e ciclo só na aplicação | **Corrigido**: 20 incidências por contrato e limites da lista por versão no banco, com o contrato travado; ciclo por nó visitado, sem profundidade. Teste no `contract_services_database_refuses_direct_changes_and_strangers` (20 incidências gravadas direto no teste; a 21ª recusada pelo papel de execução). Prova K10. Os limites da lista (200 títulos, 2.000 exclusões) não têm teste próprio. |
| m2 prova mais fraca que o texto | **Corrigido**: autoinclusão com recusa própria no banco, conferida pela mensagem (prova K11); tentativa de mudar a unidade acrescentada. C6 da prova anterior continua só no domínio (limite): o teste de aplicação confere a pendência e a mensagem da justificativa, mas não há prova com a regra do servidor desligada. |
| m3 caminho `revision_in_contract` sem teste e sem marca nos formalizados antigos | **Corrigido**: a aplicação confere a trava de base antes da regra da situação e responde `revision_in_contract` com a saída por aditivo (o teste da issue 23 voltou a exigir esse código); a 0046 marca como vinculadas as revisões base de contratos já formalizados; mensagem da revisão travada reescrita com a saída. Prova K12. |
| m4 textos da ficha | **Corrigido**: a versão interna das regras saiu da tela; o texto do valor calculado diz que é a soma dos serviços contratados (itens das bases e incidências). |
| m5 parcela do residual não mostrada | **Corrigido**: a participação da obra e a parcela da incidência que receberam o resíduo do arredondamento são marcadas na tela (cálculos 10). Sem teste de navegador que exija a marca (com uma obra o resíduo não aparece). |
| m6 identidade da 0045 | **Corrigido**: SHA-384 de `_sqlx_migrations` das versões 45 e 46 igual ao dos arquivos ([dev-migrate.log](issue-024/local/correcao/gates/dev-migrate.log)). |

### Revisão 023-fix

| Achado | O que recebeu |
|---|---|
| I-A escolha de contrato formalizado vira obsoleta | **Corrigido** (K21, opção mais restritiva): formalizada, a escolha vale enquanto aprovada com o mesmo valor; revisão nova ou cotação obsoleta não a desfazem. A revisão de origem da cotação da escolha ligada também não é desaprovada (banco e aplicação), e a formalização a trava em modo compartilhado. Teste no `contract_supplier_choice_base_segregation_and_concurrency`: a revisão de origem é devolvida (cotação obsoleta) e a ficha não avisa; aprovada de novo, a desaprovação é recusada na aplicação e direto no banco. Provas K07 e K08. |
| I-B fornecedor promovido lê preços internos | **Corrigido** (C21, opção mais restritiva): promoção recusada enquanto o convite não foi retirado e a cotação está em preparação, aberta ou encerrada; termina no cancelamento ou na substituição. O gatilho passou a rodar com os direitos do dono. Teste no `quotation_review_fixes_close_promotion_registrar_and_scope`: depois do encerramento, recusa na aplicação e no banco; convidado na rodada nova em preparação, recusa; cancelada a rodada, a promoção segue. Prova K09. A restrição não tem prazo se a cotação ficar encerrada sem escolha, cancelamento ou nova rodada (registrado em C21). |
| m1 marca ligada pela sessão | **Corrigido no texto e no teste**: K15, `persistencia.md` corrigidos (a marca pode ser ligada pela sessão; só vale dentro de função do dono); o teste chama cada função exposta com a marca ligada antes, como pessoa de outra empresa, e recebe vazio. O papel próprio sugerido pela revisão não foi criado. |
| m2 escopo com código repetido | **Corrigido**: a nova rodada copia os serviços que sucedem os cotados pela cadeia das revisões (`quotation_successors`), com a chave do item anterior; o resumo de escopo ignora maiúsculas e espaços. Teste: descrição só com maiúsculas e espaços mantém a escolha (prova K13). **Sem teste** de orçamento com código repetido. |
| m3 "I-1 no banco" não exercita a regra | **Corrigido**: o `UPDATE` direto envia `closed_at`. |
| m4 trava de `budget_managers` | **Corrigido no banco** (gatilho de trava na inclusão como gestor); sem teste de duas transações. |
| m5 título de proposta em dois eventos | **Corrigido**: marca de proposta nos dois eventos e a chave `documento` mascarada. Teste de unidade; prova K15. |
| m6 convites pulados em silêncio | **Corrigido**: a resposta diz quais fornecedores não foram copiados e por quê; o histórico grava a quantidade (`convites_nao_copiados`). Prova K14. |
| m7 mensagens "aberta para propostas" | **Corrigido** nas três mensagens ("em preparação ou aberta"; saída: retirar o convite ou cancelar a cotação). |
| m8 impedimentos por funções que conferem quem chama | **Não corrigido**, registrado como limite: hoje inalcançável (a revisão confirma); a troca pelas versões internas exige reescrever a guarda da formalização, fora do risco desta correção. |
| m9 prova de banco da trava sem papel de execução | **Corrigido**: a desaprovação direta usa o papel de execução; teste novo de anulação direta da escolha que sustenta contrato formalizado. Sem teste de corrida. |
| m10 outra empresa com UUID aleatório | **Corrigido**: orçamento e revisão aprovada reais de outra empresa, em três combinações, recebem a mesma resposta e nada entra. |
| m11 gates sem horário e hash | **Corrigido**: cada registro de gate começa com horário e o resumo SHA-256 dos arquivos de código tocados ([arquivos-sha256.txt](issue-024/local/correcao/gates/arquivos-sha256.txt)). |
| m12 nova rodada encurta prazo | **Registrado** em C8 (decisão 0020): nova rodada não é prorrogação; começa com prazo próprio. |

### Regras desligadas da correção

Script, registro e resumo em [correcao/regras-desligadas](issue-024/local/correcao/regras-desligadas/) (SHA-256 de cada arquivo desligado e dos arquivos finais no [resumo](issue-024/local/correcao/regras-desligadas/resumo.txt)). Cada regra desligada sozinha, teste rodado, arquivo restaurado por cópia e conferido. As 15 provas falharam, cada uma na asserção da regra:

| ID | Regra desligada |
|---|---|
| K01 | catálogo só com o preço de referência em toda a cadeia (banco, B1) |
| K02 | competência da edição lida pela fotografia (banco, B1) |
| K03 | justificativa escondida de quem só consulta (servidor, I1) |
| K04 | base vale com o mesmo ato de aprovação (banco, I2) |
| K05 | escolha com item não cotado não vira base (banco, I3) |
| K06 | escolha com item não cotado não vira base (servidor, I3) |
| K07 | escolha de contrato formalizado não fica obsoleta (banco, I-A) |
| K08 | revisão de origem da escolha ligada não é desaprovada (banco e servidor, I-A) |
| K09 | promoção recusada com a cotação encerrada (banco e servidor, I-B) |
| K10 | limite de 20 incidências (banco, m1) |
| K11 | autoinclusão com recusa própria (banco, m2) |
| K12 | trava de base antes da regra da situação (servidor, m3) |
| K13 | maiúsculas e espaços não mudam o escopo (banco, m2 da 023-fix) |
| K14 | convites não copiados na resposta (servidor, m6 da 023-fix) |
| K15 | título de proposta escondido nos dois eventos (servidor, m5 da 023-fix) |

### Gates da correção

Registros em [correcao/gates](issue-024/local/correcao/gates/), numa só execução do roteiro depois da última mudança de código (12:36Z a 13:29Z); os 14 registros trazem o mesmo resumo SHA-256 dos arquivos de código tocados. Chaves lidas de arquivos fora do repositório.

| Gate | Resultado |
|---|---|
| Banco de desenvolvimento migrado pelo papel de migração (sem superusuário nem contorno de RLS) | rc=0; SHA-384 das versões 45 e 46 em `_sqlx_migrations` igual ao dos arquivos ([dev-migrate.log](issue-024/local/correcao/gates/dev-migrate.log)) |
| `cargo fmt --all --check`, `cargo xtask check` | rc=0 |
| Clippy SSR e WASM (`-D warnings`) | rc=0 |
| Testes nativos (`cargo test --locked --workspace`) | 443 passaram, 0 falharam, 297 ignorados |
| Persistência (`--ignored`) | 106 passaram, 0 falharam |
| Aplicação (`--ignored --test-threads=1`) | 141 passaram, 0 falharam (3 novos em `contract_services_review_tests`) |
| HTTP | 23 passaram, 0 falharam |
| `cargo xtask build` e `cargo xtask budget` | rc=0; WASM 1.001.568 de 1.048.576 B (Brotli), JS 9.266 B, CSS 16.678 B. O limite não foi alterado |
| Verificador de cálculo regenerado em `target/site` depois do orçamento | rc=0 |
| Navegador, comando e variáveis da CI, os 18 arquivos de `tools/e2e/tests` numa rodada, sem filtro | rc=0; 26 passaram, 0 falharam |

Limpeza do limite de tentativas antes do HTTP e do navegador: 831 e 330 linhas (corrigido depois da revisão 024-fix, m3: o texto dizia 0, e `gates/rate-limits-e2e.log` registra `DELETE 330`; o registro da migração de desenvolvimento começa às 12:35:51Z, antes do início declarado dos gates, sem efeito no resultado). Capturas da rodada em [correcao/capturas](issue-024/local/correcao/capturas/), abertas e conferidas: a ficha não mostra mais a versão interna das regras e diz que o valor calculado é a soma dos serviços contratados; a consulta não mostra formulários. Os conectores de rede do navegador tentaram serviços externos do próprio Chrome, recusados pelo ambiente, sem efeito nos testes.

### Limites da correção

- Decisões C21, K21, S14, S16 e S17 tomadas pela opção mais restritiva, pendentes de confirmação do responsável pelo produto. A restrição de promoção de C21 não tem prazo se a cotação ficar encerrada sem escolha, sem cancelamento e sem nova rodada.
- I3 testado trocando a linha da proposta no banco de teste; a equalização pelo fluxo da cotação não foi exercitada.
- Sem teste de orçamento com código repetido na nova rodada (m2 da 023-fix), sem teste de duas transações em `budget_managers` (m4), sem teste dos limites de títulos e exclusões da lista (m1 da 024) e sem marca de resíduo exigida no navegador (m5 da 024).
- m8 da 023-fix (guarda da formalização usa funções que conferem quem chama) fica como limite: hoje inalcançável.
- A justificativa de origem e os motivos da capa continuam legíveis por leitura direta pelo papel de execução a quem tem Consultar no contrato.
- Sem testes de corrida entre formalização e desaprovação da revisão de origem; a ordem vem das travas. Correção depois da revisão 024-fix (m2): a afirmação de que a ordem das travas não tem ciclo não valia para a formalização, que travava a revisão base em modo compartilhado e depois a marcava como vinculada (subida de trava). O impasse entre duas formalizações com a mesma revisão base não ocorre no fluxo, porque o orçamento pertence a um só contrato, mas a migração 0048 passou a travar de uma vez, para atualização sem chave e em ordem de identificador, as revisões de base e de origem; ver `ISSUE-025.md`, seção da correção.
- PostgreSQL local 16.15; a integração contínua usa 17.7.
- Nada disso afirma aprovação comercial.
