# Validação da issue #25

## Objeto

Empreitada global por etapas: regime explícito antes de qualquer percentual; grupos e etapas fotografados pelo banco a partir da base de cada obra, com o nó de origem no orçamento e cada item contratado ligado à sua etapa; valor-base da etapa pela soma exata dos itens; peso da etapa e participação dos itens pelos maiores restos, só como informação; critério de entrega por etapa; prontidão do contrato global (grupo com etapa, etapa com item, nenhum item fora de etapa, critério, valor maior que zero, soma das etapas igual ao preço global) no envio e na formalização; congelamento por estado de domínio e interface para o suplemento formal futuro. Escolhas do produto na decisão [0023](../decisoes/0023-empreitada-global.md), pendentes de confirmação, com a opção mais restritiva; cálculos na política `C360-CONTRATO-ETAPAS-1` ([cálculos 5.2](../regras/calculos.md)).

Testado: ramo `claude/charming-curie-n1nhbt` a partir do commit base `42fb90d` ([gates/base-commit.txt](issue-025/local/gates/base-commit.txt)), com as alterações desta issue ainda não integradas; o commit da entrega é o que contém este arquivo. PostgreSQL local 16 (a integração contínua usa 17.7 e não foi executada nesta máquina). Bancos de teste descartáveis por teste e o banco de desenvolvimento local. Dados fictícios em todos os testes.

Entregas:

- Migração `0047_contract_global_stages.sql`: tabelas `contract_stages` e `contract_stage_items`; fotografia e retirada por gatilho; guardas de etapa e de vínculo; recusa de incidência em contrato global; políticas de leitura (empresa e Consultar no contrato); `contract_stages_ready` dentro de `contract_ready`; `contract_stage_checks` para quem tem vínculo. Permissões do papel de execução em `crates/persistence/src/migration.rs` (SELECT nas duas tabelas, UPDATE só nas colunas do critério).
- Domínio `crates/domain/src/global_price.rs` (estrutura, pendências, preço global, pesos, participação interna, congelamento, plano de suplemento, troca de regime, texto do critério).
- Persistência `crates/persistence/src/contract_stages.rs`; serviço `crates/application/src/auth/organizations/contract_stages.rs` (submódulo de `contracts.rs`: pendências no envio, visão da ficha, comando "Gravar critério de entrega", recusa de incidência em contrato global); comando e visões em `crates/contracts/src/contracts.rs`; mesma rota de comandos do contrato; ação nova `contract_stage_criterion_saved` no histórico, com rótulo, papel de revisão (gestor do contrato) e máscara do texto livre.
- Tela: seção "Etapas do preço global" na ficha de `/contratos` (`crates/web/src/contracts/stages.rs`); o formulário de incidência some em contrato global, com a explicação.
- Documentação: [contratos](../contratos.md), decisão 0023, cálculos 5.2, modelo de dados e persistência.

## Critérios de aceite

| Critério | Verificação |
|---|---|
| Grupo sem etapa ou etapa sem item é inconsistente antes de autorizar medição | Aplicação `global_stages_inconsistent_structure_and_direct_changes_are_refused`: base com etapa vazia, grupo sem etapa e item direto no grupo; a ficha lista as três pendências com o nome da estrutura a corrigir; mesmo com critério em todas as etapas, o envio é recusado (`contract_not_ready`), a conferência no banco responde falso e o envio direto pelo papel de execução é recusado. Provas P1, P2. |
| Soma dos valores de etapas fecha o preço global | Aplicação `global_stages_structure_criterion_and_formalization_follow_the_rules`: etapa Canteiro com R$ 532,00 (502,00 + 30,00), peso 100,00%, soma das etapas = total dos serviços = R$ 532,00; com o critério gravado, fecha e o contrato é enviado e formalizado. Domínio: estrutura pronta fecha; valor-base diferente da soma dos itens e etapa zero são pendências. Navegador: "A soma das etapas fecha o preço global." depois do critério. Prova P6 (critério exigido no banco). |
| Decomposição interna não soma valores novamente ao contrato | Domínio: participação 99,99%/0,01% e preço global igual à soma das etapas, sem somar itens de novo; pesos de três etapas iguais 33,34% (resíduo), 33,33%, 33,33%. Aplicação: participação 94,36%/5,64%, valor calculado do contrato continua R$ 532,00 e o contrato continua com 2 serviços. Navegador: 80,00%/20,00% marcados como informativos. Prova P7. |
| Estrutura de preço unitário não se converte para global após efeitos sem revisão formal e rastreável | Aplicação: no contrato formalizado, gravar a capa com outro regime recebe `contract_locked`; pelo papel de execução, mudar o regime e o critério da etapa é recusado. A troca no rascunho (sem efeitos) fica registrada no histórico como edição da capa. Domínio: `change_regime` com efeitos exige revisão formal (`RegimeError::FormalRevision`). Prova P5. |

## Testes negativos exigidos

| Cenário | Onde |
|---|---|
| Empresa errada e pessoa sem vínculo | Banco, pelo papel de execução: pessoa de outra empresa, pessoa da empresa sem vínculo, quem só consulta a obra e o administrador sem vínculo não leem etapas nem vínculos; quem consulta o contrato lê (4 linhas, 1 vínculo). Aplicação: pessoa de outra empresa recebe `contract_unavailable`. HTTP: o comando novo recebe a mesma resposta 404 de contrato inexistente; sem CSRF, 403; campo desconhecido, 400. |
| Sem permissão e segregação | Aplicação: quem só consulta e quem formaliza não gravam critério (`contract_manage_denied`). Banco: quem consulta não grava critério por instrução direta. Navegador: quem consulta vê etapas, peso e critério, sem formulário visível. |
| Versão antiga | Aplicação: versão da etapa e versão do contrato antigas, `version_conflict`. |
| Mesma chave | Aplicação: repetida com o mesmo conteúdo devolve o resultado (`replayed`); com outro critério, `operation_key_reused`. |
| Concorrência | Aplicação: dois critérios gravados ao mesmo tempo na mesma versão; um grava e o outro recebe `version_conflict`. |
| Instrução direta | Banco, pelo papel de execução: mudar valor-base, inserir grupo digitado, apagar ou mover vínculo de item, apagar etapa; as funções internas de prontidão e de mapa não são executáveis (`42501`). Incidência inserida direto em contrato global recusada com a mensagem própria. Prova P4. |
| Regime e incidência | Aplicação: critério em contrato de preço unitário, `contract_not_global`; incidência em contrato global, `contract_global_incidence`. Prova P3. |
| Registro definitivo | Aplicação: depois do envio, critério recebe `contract_locked`; formalizado, nada muda por instrução direta. Retirar a obra no rascunho leva a estrutura junto. |
| Dados pessoais | O critério entra na lista de textos livres do histórico: o gestor o lê; quem só consulta não lê o texto. Teste com asserção própria. Prova P8. |
| Comunicação de erro | Navegador: critério curto recusado com o limite na mensagem e o texto mantido no campo; gravação só pelo teclado, foco na mensagem. |
| Contratos privados | Nenhuma obrigação de contratação pública. |

## Regras desligadas

Cada regra foi desligada sozinha, na migração (aplicada ao banco de teste descartável), no domínio ou no serviço; o teste rodou, falhou na asserção da própria regra e o arquivo foi restaurado por cópia. Registro com o trecho, o SHA-256 do arquivo desligado e do restaurado, a linha da falha e o SHA-256 dos arquivos finais em [regras-desligadas.log](issue-025/local/regras-desligadas.log).

| ID | Regra desligada | Falha |
|---|---|---|
| P1 | Banco: prontidão do contrato global dentro de `contract_ready` | envio direto aceito |
| P2 | Servidor: pendências da estrutura na ficha | pendência de grupo sem etapa ausente |
| P3 | Servidor: incidência recusada em contrato global (repetida depois da última mudança em `contracts.rs`) | código `contract_incidence_refused` no lugar de `contract_global_incidence` |
| P4 | Banco: incidência recusada em contrato global | inserção direta aceita |
| P5 | Banco: etapa só muda no rascunho, por gestor | instrução direta sobre a etapa aceita |
| P6 | Banco: critério exigido na prontidão | conferência respondeu verdadeiro sem critério |
| P7 | Domínio: preço global sem somar os itens de novo | 600,02 no lugar de 300,01 |
| P8 | Histórico: critério mascarado a quem não participa | texto visível a quem só consulta |

## Gates

Registros em [gates](issue-025/local/gates/), todos depois da última mudança de código, numa só execução do roteiro (comandos no início de cada registro, chaves lidas de arquivo fora do repositório), com uma exceção registrada abaixo:

| Gate | Resultado |
|---|---|
| `cargo fmt --all --check` | rc=0 |
| `cargo xtask check` | rc=0 |
| Clippy SSR (`--workspace --all-targets -D warnings`) | rc=0 |
| Clippy WASM (`hydrate`, `wasm32-unknown-unknown`) | rc=0 |
| Testes nativos `cargo test --locked --workspace` | Na rodada do roteiro, o teste `worksheet_html_contains_only_its_page_before_hydration` (protótipo, `canteiro-api --test forms`, sem relação com esta issue) ficou parado por mais de 15 minutos sem uso de processador e foi interrompido ([registro](issue-025/local/gates/native-rodada1-travada.log)). Repetido sozinho depois dos demais gates, sem mudança de código: 451 passaram, 0 falharam, 300 ignorados (dependem de banco ou navegador) ([native.log](issue-025/local/gates/native.log)) |
| Persistência com PostgreSQL (`--ignored`) | 106 passaram, 0 falharam |
| Aplicação com PostgreSQL (`--ignored --test-threads=1`) | 143 passaram, 0 falharam (2 desta issue) |
| HTTP (`canteiro-api --test auth`, banco de desenvolvimento) | 23 passaram, 0 falharam |
| `cargo xtask build` e `cargo xtask budget` | rc=0; WASM 1.006.482 de 1.048.576 B (Brotli), JS 9.270 B, CSS 16.736 B. O limite não foi alterado (antes desta issue, 1.001.568 B) |
| Verificador de cálculo regenerado em `target/site` depois do orçamento | rc=0 |
| Navegador, todos os 18 arquivos numa rodada, sem filtro (`--no-fail-fast -- --ignored --nocapture`) | 27 passaram, 0 falharam (1 desta issue) |
| Domínio desta issue (`global_price`) | 8 passaram, dentro dos nativos |
| Banco de desenvolvimento | Migrado pelo papel de migração até a 0047, SHA-384 registrado ([dev-migrate.log](issue-025/local/dev-migrate.log)) |

Capturas a 360 e 1280 px, abertas e conferidas: [ficha do gestor](issue-025/local/capturas/contracts-etapas-1280.png) ([360](issue-025/local/capturas/contracts-etapas-360.png)) e [consulta sem formulários](issue-025/local/capturas/contracts-etapas-consulta-1280.png) ([360](issue-025/local/capturas/contracts-etapas-consulta-360.png)). O regime aparece antes da tabela de etapas; a 360 px a tabela de itens rola dentro da própria área e a página não rola na horizontal. Critério gravado só pelo teclado no ensaio.

## Revisão adversarial

Achados durante a implementação, corrigidos antes do commit:

- A primeira versão da fotografia usava tabelas temporárias dentro de função com direitos do dono: uma sessão poderia criar antes uma tabela temporária de mesmo nome. Trocada por funções sem tabela temporária.
- Os itens da etapa saíam na ordem do identificador, não na da planilha; passaram a seguir a ordem dos serviços contratados (o teste pegou).
- A ficha com etapas cresceu e um teste antigo de contrato estourou a pilha de 2 MB na suíte completa; a visão das etapas foi para uma caixa e os futuros do contrato também, e a suíte voltou a passar sem aumentar a pilha.
- Critério de entrega é texto livre: entrou na lista de textos mascarados do histórico, com teste.
- Corrida entre dois critérios: o banco trava a linha da etapa e confere a versão; o segundo recebe conflito de versão (testado).

## Limites que ficam

- Validação da estrutura no orçamento (EPG02 pede também no orçamento): não feita, porque o orçamento não sabe o regime e bloquear ali barraria orçamentos de preço unitário; a validação está na referência contratual global (decisão 0023, E10, pendente).
- Subetapa contando para a etapa de cima (E2) e a base por escolha de fornecedor (grupos e etapas tocados pelos itens da proposta) estão na fotografia, mas os testes usam revisão aprovada com grupo e etapa de um nível.
- Congelamento depois da primeira medição e suplemento formal são testados só no domínio; a primeira medição chega na issue 33 e o suplemento na 40.
- Contratos globais em rascunho ou enviados antes da migração 0047 não têm etapas: o envio e a formalização são recusados até retirar e incluir a obra de novo (no enviado, devolver ao rascunho antes). Não há contrato real nesta situação; o banco de desenvolvimento só tem dados fictícios.
- PostgreSQL local 16; a integração contínua usa 17.7 e não foi executada nesta máquina.
- Nada disso afirma aprovação comercial; a aceitação é do responsável pelo produto.

## Correção das revisões 024-fix e 025

Objeto: commit de correção sobre `19a6fa2` (base registrada em [correcao/gates/base-commit.txt](issue-025/local/correcao/gates/base-commit.txt)), com a migração nova `0048_contract_choice_origin.sql`; nenhuma migração anterior foi alterada. As evidências acima, da implementação da issue 25, ficam como estavam; as desta seção estão em [correcao](issue-025/local/correcao/). Achados tratados: I-1, I-2 e m1 a m5 da revisão da correção da issue 24 (024-fix) e I-1 e m1 a m6 da revisão da issue 25.

### Achados e correções

| Achado | Situação | Verificação |
|---|---|---|
| 024-fix I-1 e 025 I-1 (mesma raiz): a revisão de origem da cotação, finalizada, podia ser devolvida para conferência, editada e finalizada de novo; etapas e rastreio do contrato seguiam a revisão viva | **Corrigido.** Banco (0048): a guarda dos atos de revisão recusa também a devolução da revisão que sustenta contrato formalizado como origem da escolha, depois de esperar a formalização em curso. Aplicação: a devolução é recusada antes, com a saída (aditivo; nova revisão do orçamento), o botão some e a tela explica. Rascunho e enviado: a escolha só vale com a revisão de origem intacta desde a criação da cotação (nenhum ato de devolução ou de desaprovação depois dela); a obra já incluída deixa de valer (pendência na ficha, envio e formalização recusados no banco) e a escolha não é incluída de novo, na aplicação e no banco. A estrutura da escolha lida na inclusão é, assim, a cotada. Opção mais restritiva, registrada em K21 (decisão 0021): uma devolução sem mudança também derruba a escolha | `contract_supplier_choice_base_segregation_and_concurrency` deixou de percorrer a devolução e passou a exigir a recusa (aplicação, botão, nota e instrução direta). Novo `global_stages_from_supplier_choice_follow_the_quoted_structure`: duas etapas, uma subetapa e um grupo sem item cotado (fora da estrutura), valores da proposta e pesos; depois a devolução com o item movido de etapa e a nova finalização: cotação não obsoleta, obra sem valer, envio recusado na aplicação e no banco, nova inclusão recusada na aplicação e por instrução direta. Provas Q1 a Q5 |
| 024-fix I-2: a restrição de promoção é permanente na prática e a mensagem oferecia saída que o sistema recusa | **Corrigido na mensagem e na documentação; regra mantida** (opção mais restritiva). A mensagem só oferece saídas que funcionam (retirar o convite ou cancelar a cotação em preparação ou aberta; cancelar a encerrada sem escolha pendente ou aprovada) e diz que, com escolha, a restrição pode não ter prazo. C21, `permissoes-alcadas.md` e a nova pergunta pendente C22 (decisão 0020) descrevem o caso real, inclusive o convite declinado, que **não** encerra a restrição | `quotation_review_fixes_close_promotion_registrar_and_scope`: texto da mensagem depois do encerramento; depois da escolha aprovada, cancelamento recusado e promoção recusada na aplicação (mensagem) e no banco. Prova Q9 |
| 024-fix m2: impasse de duas formalizações com a mesma revisão base | **Falso positivo no fluxo, endurecido mesmo assim.** O orçamento é filho de um só contrato (a origem do escopo não muda, 0005) e a obra só usa orçamento do próprio contrato (0043), então dois contratos não compartilham revisão base nem revisão de origem; duas formalizações do mesmo contrato se enfileiram na linha do contrato. Ainda assim, a formalização subia a trava (compartilhada, depois a marca de vínculo): a 0048 trava de uma vez as revisões de base e de origem, para atualização sem chave, em ordem de identificador, antes das demais guardas. A afirmação de `ISSUE-024.md` ("a ordem vem das travas") ganhou nota de correção | Sem teste de corrida: o cenário da revisão não é montável sem violar as regras acima. O teste existente de duas formalizações simultâneas do mesmo contrato continua passando |
| 024-fix m1: B1 sem teste da cadeia de cópias e do reajuste | **Registrado, sem teste novo.** S14 (decisão 0022) passou a dizer que a cadeia lê o preço atual de cada elo (cópia de linha de revisão editável passa a "digitado ou alterado" se a origem mudar depois) e que a cadeia, a revisão duplicada e o reajuste por fator pelo fluxo da planilha não têm teste próprio | Limite declarado |
| 024-fix m3: contagens da validação | **Corrigido** em `ISSUE-024.md` com nota (831 e 330 linhas; início do registro da migração às 12:35:51Z) | Conferido contra `rate-limits-e2e.log` da issue 24 |
| 024-fix m4: resumo vazio para revisão que não sucede a cotada | **Corrigido.** Banco: o resumo de escopo de revisão sem serviço que suceda os cotados é nulo, e nulo não conta como escopo diferente na anulação da escolha aprovada. Aplicação: a nova rodada a partir dessa revisão é recusada com mensagem própria | No teste de revisão das cotações: resumo nulo para identificador sem itens, não nulo para a revisão sucessora, e anulação direta recusada com a rodada gravada apontando para ela. A revisão "irmã" do achado é representada por esse identificador sem itens (mesma condição: nenhum sucessor), não por uma irmã criada pelo fluxo. Prova Q6 |
| 024-fix m5: K08 e K09 desligavam banco e aplicação juntos | **Corrigido**: provas K08b e K09b desligam só a chamada no gatilho; a aplicação continua avisando e o teste falha na recusa direta do banco | Provas K08b e K09b |
| 025 m1: contratos globais antigos sem etapas | **Corrigido na tela e registrado.** Obra sem estrutura fotografada gera uma pendência única com a saída real (retirar e incluir de novo; enviado, devolver antes), no lugar das mensagens que pediam mudar o orçamento. Contrato global formalizado antes da 0047 fica sem etapas (limite). No banco de desenvolvimento: 0 formalizados e 0 rascunhos ou enviados nessa situação (consulta de 2026-12-29) | `global_stages_regime_switch_guards_and_reinclusion` (estrutura apagada direto no teste). Prova Q8 |
| 025 m2: troca para preço global com incidência; regime lido sem trava | **Corrigido.** A guarda do banco lê o regime com o contrato travado; o caminho da troca com incidência gravada é testado (pendência, envio recusado na aplicação e no banco, retirada, envio pronto) | Mesmo teste. A corrida não tem teste de duas transações |
| 025 m3: guardas alcançadas só pelo privilégio; nova inclusão sem teste | **Corrigido.** Com o privilégio concedido só ao papel de execução do banco isolado do teste (e retirado depois), cada ramo das duas guardas recusa com o próprio texto: valor-base, inclusão de grupo, exclusão de etapa, inclusão, troca e exclusão de vínculo de item. Retirada e incluída de novo, a obra traz outra fotografia da mesma base, com critérios em branco | Mesmo teste |
| 025 m4: critério mascarado no histórico e visível na ficha | **Corrigido pela regra mais restritiva**: a ficha usa a regra do histórico e da justificativa de origem (S15); quem só consulta lê "Registrado; visível a quem gere ou formaliza o contrato e ao administrador". E9 (decisão 0023) registra a pergunta pendente | `global_stages_structure_criterion_and_formalization_follow_the_rules` e o navegador da consulta. Prova Q7 |
| 025 m5: botão de suplemento no rascunho; afirmação sobre `change_regime` | **Corrigido.** O bloco do suplemento só aparece no contrato formalizado; E7 diz que `change_regime` ainda não está ligado e que o critério 4 vem da trava da capa | Navegador: o rascunho não mostra o botão |
| 025 m6: teste nativo travado classificado sem investigação | **Investigado: intermitente real, causa não identificada.** Reproduzido com o binário deste branch: isolado, 60 de 60 passaram; a suíte `forms` com os 5 testes em paralelo travou 1 vez em 40, 1 em 1 e 1 em 14 (outra série: 60 de 60); com `--test-threads=1`, 60 de 60. A pilha mostra o runtime do teste parado em `epoll_wait` sem prazo e sem tarefa pronta: um despertar perdido na renderização assíncrona do servidor quando há outros testes no mesmo processo. Não envolve contratos nem esta issue; a correção fica para acompanhamento próprio | [correcao/teste-travado.log](issue-025/local/correcao/teste-travado.log) |

### Regras desligadas

[correcao/regras-desligadas.log](issue-025/local/correcao/regras-desligadas.log) traz, para cada prova, o trecho original e o desligado, o SHA-256 do arquivo original, do desligado e do restaurado (restauração por cópia), o teste e a linha da falha. Rodaram de 16:24Z a 16:28Z, depois da última mudança de conteúdo do código e antes dos gates, com os arquivos de teste finais (SHA-256 no início do registro).

| Prova | Regra desligada | Falha |
|---|---|---|
| Q1 | Recusa da devolução da origem no banco | recusa direta sem o texto da regra (`contracts_tests.rs:1318`) |
| Q2 | Recusa da devolução da origem na aplicação | código `budget_refused` no lugar de `revision_in_contract` (`:1294`) |
| Q3 | Escolha com origem devolvida na inclusão (banco) | inclusão direta aceita (`contract_stages_tests.rs:829`) |
| Q4 | Obra com origem devolvida deixa de valer (banco e ficha) | pendência ausente (`:784`) |
| Q5 | Escolha com origem devolvida na inclusão (aplicação) | `contract_base_refused` no lugar de `contract_choice_origin_changed` (`:815`) |
| Q6 | Resumo nulo sem sucessor | resumo não nulo (`contracts_review_tests.rs:1060`) |
| Q7 | Critério na ficha com a regra do histórico | texto à vista de quem só consulta (`contract_stages_tests.rs:300`) |
| Q8 | Pendência da obra sem estrutura | três mensagens no lugar de uma (`:1029`) |
| Q9 | Mensagem só com saídas que funcionam | texto antigo (`contracts_review_tests.rs:784`) |
| K08b | Só o gatilho da base sustentada (desaprovação) | recusa direta ausente (`contracts_tests.rs:1349`) |
| K09b | Só o gatilho da promoção de quem respondeu | recusa direta ausente (`contracts_review_tests.rs:791`) |

Sem prova: a trava em ordem da formalização e a trava do contrato na recusa de incidência (sem teste de corrida) e o botão de suplemento (verificado só no navegador).

### Gates da correção

Registros em [correcao/gates](issue-025/local/correcao/gates/), numa só execução do roteiro, de 16:31:40Z a 17:27:15Z de 2026-12-29, depois da última mudança de código (16:27:12Z, restauração da última prova); SHA-256 do código e dos registros em [arquivos-sha256.txt](issue-025/local/correcao/gates/arquivos-sha256.txt). Chaves lidas de arquivo fora do repositório e mascaradas nos registros.

| Gate | Início e fim (UTC) | Resultado |
|---|---|---|
| `cargo fmt --all --check` | 16:31:40 a 16:31:43 | rc=0 |
| `cargo xtask check` | 16:31:43 a 16:31:45 | rc=0 |
| Clippy SSR e WASM (`-D warnings`) | 16:31:45 | rc=0 nos dois (compilação já em cache de uma execução minutos antes, com o mesmo código) |
| Nativos `cargo test --locked --workspace` | 16:31:45 a 16:35:41 | 451 passaram, 0 falharam, 302 ignorados (os que pedem banco ou navegador); sem travamento nesta rodada |
| Persistência com PostgreSQL | 16:35:41 a 16:36:51 | 106 passaram, 0 falharam |
| Aplicação com PostgreSQL (`--test-threads=1`, completa) | 16:36:51 a 16:57:00 | 145 passaram, 0 falharam (2 novos nesta correção) |
| Limite de tentativas antes do HTTP | 16:57:00 | `DELETE 1760` |
| HTTP (`canteiro-api --test auth`) | 16:57:00 a 17:03:00 | 23 passaram, 0 falharam |
| `cargo xtask build` | 17:03:00 a 17:10:41 | rc=0 (o build apaga `target/site/pkg`, verificador incluído) |
| `cargo xtask budget` | 17:10:41 | rc=0; WASM 1.005.940 de 1.048.576 B (Brotli), JS 9.270 B, CSS 16.736 B; limite não alterado (antes 1.006.482 B) |
| Verificador de cálculo regenerado em `target/site` | 17:10:41 | rc=0 |
| Limite de tentativas antes do navegador | 17:10:41 | `DELETE 330` |
| Navegador, os 18 arquivos numa rodada, sem filtro | 17:10:41 a 17:27:15 | 27 passaram, 0 falharam |
| Banco de desenvolvimento | 16:09:18 a 16:09:20 | Migrado pelo papel de migração (sem superusuário nem dispensa de RLS) até a 0048; SHA-384 `23f408f2dad46c8ce8fe243ae58ebd9b5eb6aca252d027aacad74394e18e33bbdae55c11c57b180d20d2e7971802d820` ([dev-migrate.log](issue-025/local/correcao/dev-migrate.log)) |

Capturas da rodada em [correcao/capturas](issue-025/local/correcao/capturas/), abertas e conferidas: na consulta, o critério de entrega aparece como registrado e visível a quem gere ou formaliza; no rascunho do gestor, sem o bloco de suplemento. Os conectores do próprio Chrome tentaram serviços externos, recusados pelo ambiente, sem efeito nos testes.

### Limites que ficam (correção)

- Uma devolução da revisão de origem sem nenhuma mudança também derruba a escolha no rascunho e no envio (opção mais restritiva, K21).
- Restrição de promoção depois da escolha: pergunta pendente C22.
- Critério de entrega oculto a quem só consulta: pendente em E9.
- Sem testes de corrida para a trava da formalização e para a do regime na incidência; a cadeia de cópias de B1 sem teste pelo fluxo.
- Teste `worksheet_html_contains_only_its_page_before_hydration`: travamento intermitente com causa não identificada.
- PostgreSQL local 16; a integração contínua usa 17.7. Nada disto afirma aprovação comercial.

### Nota da revisão da correção (revisão 025-fix, registrada na correção da issue 26)

As evidências acima ficam como estavam. Duas inexatidões apontadas pela revisão 025-fix, sem efeito no resultado:

- m3: na tabela das provas, a falha de K08b não é "recusa direta ausente". O INSERT direto de `unapprove` continuou recusado por outra guarda; o teste falhou porque a recusa veio sem o texto da base sustentada (`contracts_tests.rs:1349`). Leia "recusa por outra regra, sem o texto da base sustentada". A devolução da origem no banco está implementada em dois ramos da 0048; a prova que desliga `'return'` na lista da linha 86 (as duas recusas juntas) foi feita na correção da issue 26 (prova R6 de [ISSUE-026.md](ISSUE-026.md)).
- m4: a última mudança de código foi às 16:27:27Z, não 16:27:12Z: K09b alterou a `0046` das 16:27:12 às 16:27:27Z e a restaurou por cópia. A `0046` não está em `arquivos-sha256.txt`; o SHA-256 restaurado é o do commit `20c2033`, e os gates começaram às 16:31:40Z, depois da restauração.
