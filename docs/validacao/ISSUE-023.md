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
- `budget_revisions.contract_linked` não é marcado (issue 24). Na entrega, a desaprovação de revisão usada como base não era impedida pelo contrato; desde a correção abaixo (I3), a base de contrato formalizado não é desaprovada nem anulada. A base que deixa de valer impede a formalização.
- Valor calculado pela soma das bases de cada obra; a consolidação com serviços reais é da issue 24.
- Rascunho descartado não é recriado na mesma referência; o código não traz tipo nem complemento (pendentes de confirmação, decisão 0021).
- PostgreSQL local 16.15; a integração contínua usa 17.7 e não foi executada nesta máquina.
- Nada disso afirma aprovação comercial; a aceitação é do responsável pelo produto.

## Correção da revisão independente (29/12/2026)

Revisão independente da entrega (achados I1 a I7 e M1 a M11), guardada fora do repositório. Testado: ramo `claude/charming-curie-n1nhbt` a partir do commit `b011b20` ([base-commit.txt](issue-023/local/correcao/gates/base-commit.txt)). Banco na migração nova 0043 (com a correção 2 da issue 22) e 0044; nenhuma migração anterior foi alterada, por isso as duas correções vão num só commit.

| Achado | O que recebeu |
|---|---|
| I1 funções do dono entregam totais e pessoas | **Corrigido.** A marca `canteiro.owner_reads_budget` (só vale dentro de função do dono) substitui a aceitação de qualquer função do dono nas políticas de orçamento; ligam a marca só a conferência de valor das bases, as guardas do contrato e a conferência de fornecedor. Cada função exposta ao papel de execução confere quem chama: opções de base só para o gestor do contrato; conferência, operável e documento assinado só para quem tem vínculo no contrato; pessoas da escolha e quem registrou a assinatura só para quem gere ou formaliza. As funções internas perderam a execução pelo papel de execução. K15 reescrita (decisão 0021). Teste `contract_database_functions_answer_only_to_who_has_a_link`: pessoa sem vínculo, quem só consulta a obra e quem só consulta o contrato chamam cada função pelo papel de execução e recebem vazio, falso ou recusa; ligar a marca na sessão não abre orçamento; o aprovador do orçamento continua lendo. Provas R01 a R05. |
| I2 segregação no banco sem teste | **Corrigido.** A guarda da formalização separa as recusas (alçada; quem editou, gere, enviou, propôs ou aprovou a escolha, registrou a assinatura; ligação por delegação) e cada uma tem teste próprio por instrução direta, inclusive delegado de quem gere e pessoa que delegou Formalizar a quem gere, e teste de aplicação da delegação (`contract_conflict`). Teste `contract_formalization_refuses_each_condition_alone_in_the_database`. Provas R06 a R09. |
| I3 base desaprovada depois da formalização | **Corrigido.** Gatilho `contract_base_locked` recusa desaprovar a revisão e anular a escolha que sustentam contrato formalizado; a formalização trava as bases em modo compartilhado até o fim da transação, e a desaprovação trava a revisão antes de conferir, então a corrida se ordena. A aplicação recusa antes, com motivo (`revision_in_contract`, `selection_in_contract`); a ficha avisa se uma base de contrato formalizado deixar de valer. `docs/orcamentos.md` corrigido. K16. Provas R10 e R11. O teste de corrida simultânea não foi escrito; a ordem vem das travas. |
| I4 administrador indica gestor | **Corrigido e testado.** Sem gestor efetivo, o administrador com verificação em duas etapas e Consultar no contrato vê o formulário e indica; com gestor efetivo, não. Ação própria `contract_manager_designated` no histórico. K17. Prova R13. |
| I5 várias obras e outra empresa | **Parcial.** Testado: obra de outra empresa, orçamento e base que não pertencem à obra são recusados pela aplicação. **Não testado:** o contrato com duas obras e dois orçamentos somando o valor (lacuna registrada abaixo). |
| I6 teclado em `/contratos` | **Corrigido:** o ensaio de navegador grava a capa pelo teclado, confere a recusa de datas com foco na mensagem e os campos preservados, e depois grava com sucesso. |
| I7 sequência manipulável | **Corrigido.** O papel de execução perdeu todos os privilégios sobre `contract_sequences`; a numeração é feita pelo gatilho com direitos do dono, até 99.999 por ano, com recusa própria. A aplicação confere antes e diz o motivo e a saída. Teste: `UPDATE` direto recusado, limite, virada de ano (CT-00001 no ano novo). K20. Prova R12. |
| M1 motivos na ficha | **Corrigido:** mesma regra na ficha e no histórico (K18). Provas R14 e R15. |
| M2 quem registrou a assinatura | **Corrigido, pendente de confirmação** (K19): quem registrou a assinatura da versão do instrumento não formaliza. Prova R09. |
| M3 mensagens das recusas do banco | **Corrigido:** valor acima de 18 dígitos e limite anual com mensagem própria. Prova R16. |
| M4 motivo e autoria reescritos no rascunho | **Corrigido:** o gatilho recusa mudar motivo da devolução, de descarte e autoria do envio fora dos atos próprios. Teste por instrução direta; prova R17. |
| M5 alçada da origem | **Corrigido** junto com I2: a alçada do vínculo usado e a da origem da delegação precisam cobrir o valor. Prova R06. |
| M6 SHA da prova e recriação | **Corrigido nesta rodada:** o resumo das provas grava o SHA-256 de cada arquivo desligado e dos arquivos finais de teste e de código; o banco de desenvolvimento foi recriado e migrado com todos os comandos no registro. A recriação usa o papel administrativo local (`canteiro_test_admin`, o único com permissão de criar banco nesta instância); a migração usa o papel de migração. A evidência antiga não pode ser refeita. |
| M7 CT-03 "Repetir Em andamento falha" | **Registrado como aceite parcial:** inalcançável nesta etapa porque Em andamento é sempre recusado; fica para a etapa que trouxer o início da execução. |
| M8 consultas por item | **Corrigido:** nomes das partes numa consulta só e opções de base sem recarregar os acessos por opção. Sem teste de contagem de consultas. |
| M9 lista limitada a 500 | **Corrigido:** as referências com contrato vêm de consulta própria, sem o limite da lista. |
| M10 pendência sem Consultar | **Corrigido:** a pendência só vai a quem pode abrir o contrato. |
| M11 rodada do navegador | **Corrigido nesta rodada:** rodada completa de todos os arquivos depois de gerar o verificador, sem filtro, e registros com horário. |

### Regras desligadas da correção

Script e saídas em [correcao/regras-desligadas](issue-023/local/correcao/regras-desligadas/) ([resumo](issue-023/local/correcao/regras-desligadas/resumo.txt), com o SHA-256 de cada arquivo desligado e dos arquivos finais). Cada regra desligada sozinha, testes rodados, arquivo restaurado por cópia.

As 17 provas falharam com a regra desligada, cada uma pela asserção da regra. Na rodada completa, R05 e R10 caíram na preparação (o arquivo desligado quebrava a migração) e não valiam; os dois casos foram corrigidos no script e refeitos sozinhos, com falha na asserção da regra ([resumo-R05-R10.txt](issue-023/local/correcao/regras-desligadas/resumo-R05-R10.txt)).

Arquivos finais de teste (SHA-256): `contracts_review_tests.rs` `9c13f616101a10fa87d7bc5e4ab9031d211f923be9b62047ace2916fe47ddada`, `contracts_tests.rs` `e7dbe861a21a1acc05fb0e32cd81aa8befb3e8ea89bee96074727029494aab7b`, `quotations_tests.rs` `fd0b09c5e44d84d991ddeefc306ae036dde1b7e3d649669b44eeb4510a9846e0`; os SHA-256 de cada arquivo desligado e dos arquivos de código finais estão no resumo.

| ID | Regra desligada |
|---|---|
| R01 | opções de base só para gestor do contrato (banco, I1) |
| R02 | conferência do contrato só para quem tem vínculo (banco, I1) |
| R03 | pessoas da escolha só para quem gere ou formaliza (banco, I1) |
| R04 | contrato operável só responde a quem tem vínculo (banco, I1) |
| R05 | funções internas sem execução pelo papel de execução (I1) |
| R06 | alçada do vínculo e da origem (banco, I2 e M5) |
| R07 | quem participou não formaliza (banco, I2) |
| R08 | ligação por delegação impede formalizar (banco, I2) |
| R09 | quem registrou a assinatura não formaliza (banco, M2) |
| R10 | base de contrato formalizado não é desfeita (banco, I3) |
| R11 | desaprovação recusada antes do ato (aplicação, I3) |
| R12 | limite de 99.999 códigos por ano (banco, I7) |
| R13 | administrador só indica gestor sem gestor efetivo (aplicação, I4) |
| R14 | motivos só para quem gere ou formaliza na ficha (aplicação, M1) |
| R15 | motivos de contrato para quem gere ou formaliza no histórico (aplicação, M1) |
| R16 | teto do valor com mensagem própria (aplicação, M3) |
| R17 | motivo da devolução e autoria do envio fixos no rascunho (banco, M4) |

Sem prova própria: a política de orçamento com a marca (`budget_reader`) não tem prova isolada, porque as funções que a usam conferem quem chama antes; o teste confere que ligar a marca na sessão não abre orçamento.

### Gates da correção

Registros em [correcao/gates](issue-023/local/correcao/gates/), rodada no estado final do código, com o comando e as variáveis da integração contínua no navegador.

| Gate | Resultado |
|---|---|
| Banco de desenvolvimento recriado e migrado pelo papel de migração | rc=0; 0043 e 0044 aplicadas, migrador sem superusuário nem contorno de RLS, SHA-384 gravado igual ao dos arquivos ([dev-migrate.log](issue-023/local/correcao/gates/dev-migrate.log)) |
| `cargo fmt --all --check`, `cargo xtask check` | rc=0 |
| clippy SSR e WASM | rc=0 |
| Testes nativos (`cargo test --locked --workspace`) | 435 passaram, 0 falharam, 291 ignorados |
| Persistência (`--ignored`) | 106 passaram |
| Aplicação (`--ignored --test-threads=1`) | 136 passaram (4 novos em `contracts_review_tests`) |
| HTTP | 23 passaram |
| `cargo xtask build` e `cargo xtask budget`, depois da última mudança de interface | rc=0; WASM 988.923 de 1.048.576 B em Brotli, JS 9.297, CSS 16.608. A primeira tentativa de compilação falhou por disco cheio (cache incremental de compilação); o cache foi apagado e a compilação refeita ([build.log](issue-023/local/correcao/gates/build.log)) |
| Verificador de cálculo gerado em `target/site` depois do orçamento | rc=0 |
| Navegador, todos os 18 arquivos de `tools/e2e/tests`, uma rodada, comando e variáveis da integração contínua, sem filtro | rc=0, 25 passaram: access 1, auth 1, browser 2, budgets 3, calculations 2, catalogs 1, compositions 1, documents 1, forms 3, history 1, inbox 1, organizations 1, parties 1, portfolio 1, projects 1, prototype 1 (o teste não ignorado do arquivo fica fora de `--ignored`, como na integração contínua), quotations 2 (cotações e contratos, com o trecho por teclado), technical 1 |

Limpeza do limite de tentativas antes do HTTP e do navegador: 0 e 330 linhas ([rate-limits.log](issue-023/local/correcao/gates/rate-limits.log)). Capturas da rodada em [correcao/capturas](issue-023/local/correcao/capturas/), abertas e conferidas: o rascunho mostra o formulário de gestores separado da inativação e nenhum aviso de base; a consulta não mostra formulários nem e-mails.

### Limites da correção

- Contrato com duas obras e dois orçamentos sem teste positivo (I5).
- Sem teste de corrida simultânea entre formalização e desaprovação; a ordem vem das travas `FOR SHARE` e `FOR UPDATE` (I3).
- O aviso de base que deixou de valer em contrato formalizado não tem teste que o faça aparecer, porque os caminhos conhecidos estão travados.
- CT-03 "Repetir Em andamento falha" inalcançável nesta etapa (M7).
- K19 (quem registrou a assinatura não formaliza) pendente de confirmação.
- Na formalização, as pessoas da escolha ligada são quem propôs e quem aprovou; quem registrou proposta recebida na cotação (issue 22, I-2) não está entre elas.
- PostgreSQL local 16.15; a integração contínua usa 17.7.
