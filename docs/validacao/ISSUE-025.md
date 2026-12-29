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
