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
