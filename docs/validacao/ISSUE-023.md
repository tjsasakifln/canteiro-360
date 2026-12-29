# Validação da issue #23

## Objeto

Contratos, partes, regime e vigência: ficha contratual na referência de contrato, outra parte do cadastro, perspectiva, tipo, regime, datas independentes com execução contida na vigência, prazo em dias ou meses, valor informado e calculado sem tolerância, políticas exigidas antes de formalizar, estado do instrumento separado da situação da execução, formalização segregada com alçada, sempre um gestor, eventos de situação com pendência administrativa repetível e correção que preserva o original. Escolhas do produto na decisão [0021](../decisoes/0021-contratos.md), pendentes de confirmação, com a opção mais restritiva.

Testado: ramo `claude/charming-curie-n1nhbt` a partir do commit base `9617915` ([gates/base-commit.txt](issue-023/local/gates/base-commit.txt)), com as alterações desta issue ainda não integradas; o commit da entrega é o que contém este arquivo. PostgreSQL local 16.15 (a integração contínua usa 17.7). Bancos de teste descartáveis por teste e o banco de desenvolvimento local. Dados fictícios em todos os testes.

Entregas:

- Migração `0042_contracts.sql` (seis tabelas, políticas de leitura, gatilhos, atos novos de acesso, origens da caixa de pendências) e permissões do papel de execução em `crates/persistence/src/migration.rs`.
- Domínio `crates/domain/src/contract.rs` (estados, prazo, datas, valores, prontidão); atos `ManageContract` e `FormalizeContract` em `access.rs`.
- Persistência `crates/persistence/src/contracts.rs`; serviço `crates/application/src/auth/organizations/contracts.rs` (com `formalize_authority` em `access.rs`); contrato `crates/contracts/src/contracts.rs`; rotas `crates/api/src/contracts.rs`; caixa de pendências (`inbox.rs`) e histórico (`history.rs`).
- Tela `/contratos` (`crates/web/src/contracts`); Permissões só oferece os atos novos numa referência de contrato. As funções de rede e foco das cotações passaram a `pub(crate)` para reuso, sem mudar a lógica das cotações.
- Documentação: [contratos](../contratos.md), decisão 0021, permissões, modelo de dados, persistência e notificações.

## Critérios de aceite

| Critério | Verificação |
|---|---|
| Identificador igual em empresas distintas não colide nem revela informações | Aplicação `contract_draft_values_formalization_segregation_and_status_follow_the_rules`: outra empresa abre o seu contrato e recebe o mesmo código `CT-00001/AAAA`; cada empresa lista só o seu, e o contrato da outra recebe `contract_unavailable`. |
| Datas independentes; execução contida na vigência; prazo em meses preserva o termo final | Domínio (`execution_term`, `check_dates`, 11 testes do módulo). Aplicação: execução antes da vigência e fim depois da vigência recusados com motivo; fim calculado igual ao mesmo dia doze meses depois. Navegador: recusa explicada com os campos mantidos, e "365 dias corridos" na ficha. |
| Contrato rascunho não autoriza executar ou faturar | Aplicação: `contract_operable` falso no rascunho e verdadeiro só depois da formalização; evento de situação no rascunho recusado pelo banco. A mensagem de abertura e a ficha dizem que o rascunho não autoriza execução, medição nem faturamento. |
| Valor informado diferente do calculado fica explícito e impede consolidação sem tolerância | Aplicação: com valor informado R$ 500,00 e base diferente, a ficha mostra a diferença, "não há tolerância" no que falta e o envio é recusado (`contract_not_ready`); com valor igual, envia. Navegador: valor informado, calculado e diferença na ficha. |
| Duas pendências justificadas mantêm histórico e não liberam medição nem quitam título | Aplicação: duas pendências administrativas registradas, situação "Pendência administrativa" com retorno a "A iniciar", encerramento volta à anterior, três eventos guardados; correção cria o quarto evento e preserva o original. Não há medição nem título nesta etapa; a pendência não muda nada fora do contrato. |

## Testes negativos exigidos

| Cenário | Onde |
|---|---|
| Empresa errada e acesso direto por ID | Aplicação: administrador sem vínculo, orçamentista do orçamento e outra empresa recebem `contract_unavailable`. Banco, com o papel de execução: administrador e orçamentista não leem a linha; quem consulta lê. HTTP `contracts_http_requires_csrf_and_key_and_answers_the_same_outside_access`: a mesma resposta 404 no comando e na consulta. Prova D10. |
| Versão antiga | Aplicação: inclusão de obra com versão anterior, `version_conflict`. |
| Mesma chave com outro conteúdo | Aplicação: `operation_key_reused`; repetida com o mesmo conteúdo, devolve o resultado (`replayed`). HTTP: sem chave, 400. |
| Concorrência | Aplicação: duas aberturas simultâneas recebem códigos distintos; duas formalizações simultâneas, uma grava; duas inativações simultâneas de gestores diferentes, uma grava e o contrato fica com um gestor ativo. |
| Duplicidade | Aplicação: segundo contrato na mesma referência, `contract_exists`; gestor já ativo, `contract_manager_exists`. |
| Segregação, alçada e segundo fator | Aplicação: gestor sem o ato, `contract_formalize_denied`; sem verificação em duas etapas, `mfa_required`; alçada de R$ 10,00, `contract_limit`; gestor que recebe Formalizar contrato e quem aprovou a escolha ligada, `contract_conflict`; a pendência vai só a quem pode formalizar. Banco: o gestor não formaliza nem com o vínculo de outra pessoa. Provas D03, A01. |
| Registro definitivo | Banco: capa depois do envio e contrato formalizado (objeto, valor, estado) recusados; situação sem evento recusada; obras do formalizado não são apagadas; contrato não é apagado; eventos não mudam nem são apagados (sem privilégio); lista de quem alterou só pelo banco. Aplicação: `contract_locked` depois do envio e da formalização. Provas D04, D05, D08. |
| Gestão | Banco: gestor não se inativa sendo o último; gestor indicado sem Gerir contrato recusado; quem não tem Gerir contrato não abre rascunho; quem não é gestor não altera o rascunho. Aplicação: `contract_last_manager`, substituição na mesma operação. Provas D01, D02, D06, D07. |
| Dados pessoais | Aplicação: quem só consulta vê o nome da outra parte, sem documento nem e-mail, e gestores pela função; a pendência não traz nome, documento nem e-mail; a trilha não guarda documento nem e-mail; gestor sem consulta aos cadastros não escolhe a outra parte (`contract_registry_denied`). Navegador: quem consulta não vê documento, e-mail nem formulário. Provas A02 a A04, H01. |
| Ligação com a cotação | Aplicação: a escolha aprovada não cria contrato; a base de escolha exige contrato de despesa com o fornecedor escolhido e, ligada, a outra parte não muda (`contract_choice_bound`). |
| CSRF e corpo | HTTP: sem CSRF, 403; campo desconhecido, 400; corpo acima de 64 KiB, 413; consulta inválida, 400 sem detalhes internos. |
| Contratos privados | Nenhuma obrigação de contratação pública; formalização interna declarada como não equivalente a assinatura qualificada (BR14). |

## Regras desligadas

Cada regra foi desligada sozinha, na migração (copiada para o banco de teste descartável) ou no código; os testes rodaram e o arquivo foi restaurado por cópia com data nova (`os.utime`). As 14 provas falharam como deveriam. Script e saídas em [regras-desligadas](issue-023/local/regras-desligadas/); o [resumo](issue-023/local/regras-desligadas/resumo.txt) guarda o SHA-256 das versões finais:

- `crates/application/src/auth/organizations/contracts_tests.rs`: `25e99fdc1cfee2c9eb9ab5c2efb13928c8f58891a3e8f873c69aa4d619f04d47`
- `crates/application/src/auth/organizations/history.rs`: `515ef3990bfc7a115d581f4eb1ac903c8ea73cd15f66d90762e4c25ce829065b`

| ID | Regra desligada |
|---|---|
| D01 | Criar contrato exige Gerir contrato na referência |
| D02 | Só gestor ativo altera o rascunho |
| D03 | Formalizar exige o ato, alçada e segregação |
| D04 | Contrato formalizado não é editado |
| D05 | Situação muda só por evento do gestor |
| D06 | Gestor indicado precisa ter Gerir contrato |
| D07 | Contrato não fica sem gestor |
| D08 | Obras e bases só mudam no rascunho |
| D10 | Leitura do contrato só com Consultar na referência |
| A01 | Formalizar exige segundo fator |
| A02 | E-mail da outra parte só para quem consulta os cadastros |
| A03 | E-mail de gestores só para gestores, administrador com 2FA ou a própria pessoa |
| A04 | Outra parte só escolhida por quem consulta os cadastros |
| H01 | Toda ação de contrato classificada no histórico |

A guarda de imutabilidade dos eventos (gatilho) não tem prova própria: o papel de execução não tem `UPDATE` nem `DELETE` nessa tabela, e a recusa vem do privilégio, que o teste confere.

## Gates

Registros em [gates](issue-023/local/gates/), todos depois da última mudança de código:

| Gate | Resultado |
|---|---|
| `cargo fmt --all --check` | rc=0 |
| `cargo xtask check` | rc=0 |
| Clippy SSR (`--workspace --all-targets -D warnings`) | rc=0 |
| Clippy WASM (`hydrate`, `wasm32-unknown-unknown`) | rc=0 |
| Testes nativos `cargo test --locked --workspace` | 435 passaram, 0 falharam, 287 ignorados (dependem de banco ou navegador) |
| Persistência com PostgreSQL (`--ignored`) | 106 passaram, 0 falharam |
| Aplicação com PostgreSQL (`--ignored --test-threads=1`) | 132 passaram, 0 falharam |
| HTTP (`canteiro-api --test auth`, banco de desenvolvimento) | 23 passaram, 0 falharam |
| `cargo xtask build` e `cargo xtask budget` | rc=0; WASM 988.946 de 1.048.576 B (Brotli), JS 9.297 B, CSS 16.608 B |
| Navegador, comando e variáveis da CI, todos os 18 arquivos (`--no-fail-fast`) | 24 passaram, 1 falhou: `calculations::independent_vectors_match_native_and_real_browser_wasm`, porque o verificador separado de cálculo tinha sido retirado de `target/site` antes do orçamento, como pede o procedimento. Gerado o verificador ([verifier.log](issue-023/local/gates/verifier.log)), `tests/calculations.rs` passou (2 de 2, [e2e-calculations.log](issue-023/local/gates/e2e-calculations.log)) |
| Banco de desenvolvimento | Recriado e migrado pelo papel de migração (não superusuário, sem contornar RLS); soma SHA-384 gravada da 0042 igual à do arquivo ([dev-migrate.log](issue-023/local/gates/dev-migrate.log), [recriação](issue-023/local/dev-migrate-recriacao.log)) |

Capturas a 360 e 1280 px, abertas e conferidas: [rascunho do gestor](issue-023/local/capturas/contracts-rascunho-1280.png) ([360](issue-023/local/capturas/contracts-rascunho-360.png)) e [consulta sem dados pessoais](issue-023/local/capturas/contracts-consulta-1280.png) ([360](issue-023/local/capturas/contracts-consulta-360.png)). O teste confere ausência de rolagem horizontal da página, rótulo em todos os campos visíveis e identificadores únicos.

## Revisão adversarial

Achados durante a implementação, corrigidos antes do commit:

- O banco conferia as bases com os direitos de quem formaliza, que não lê o orçamento; a formalização com base em escolha de fornecedor falhava. Correção: `owner_context()` nas políticas `budget_reader` de `budgets` e `budget_revisions` (decisão 0021 K15); nenhuma função anterior com direitos do dono lia essas tabelas.
- As primeiras instruções diretas do teste eram recusadas pela regra de autoria (sem `updated_by`), e não pela regra que deviam provar; quatro provas passavam com a regra desligada. Os testes passaram a agir em nome da própria pessoa e a conferir a mensagem da regra.
- A tela mostrava "R$ R$" (o servidor já formata) e datas no formato do banco; o valor e a retenção passaram a ser digitados e exibidos no formato brasileiro e enviados como texto canônico.
- Quem só consulta via a lista do que falta para enviar, dirigida a quem edita; passou a vê-la só quem pode editar.

## Limites que ficam

- O navegador cobre abertura do rascunho, recusa de datas, gravação da capa, o que falta e a consulta sem dados pessoais; envio, formalização, gestores e eventos de situação estão cobertos pela aplicação e pelo banco, não pelo navegador.
- A situação da execução só tem pendência administrativa e seu encerramento; início, paralisação, conclusão e encerramento ficam para as etapas próprias. Aditivos (CT-06) ficam para etapa posterior.
- `budget_revisions.contract_linked` não é marcado; a desaprovação de revisão usada como base ainda não é impedida pelo contrato (issue 24). A base que deixa de valer impede a formalização.
- Valor calculado pela soma das bases de cada obra; a consolidação com serviços reais é da issue 24.
- Rascunho descartado não é recriado na mesma referência; o código não traz tipo nem complemento (pendentes de confirmação, decisão 0021).
- PostgreSQL local 16.15; a integração contínua usa 17.7 e não foi executada nesta máquina.
- Nada disso afirma aprovação comercial; a aceitação é do responsável pelo produto.
