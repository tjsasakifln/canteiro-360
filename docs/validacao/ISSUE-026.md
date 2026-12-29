# Validação da issue #26

## Objeto

Cronograma contratual e versões de planejamento: cronograma zero com as datas e o valor da proposta original (contrato formalizado); calendário do contrato (mensal civil ou mensal de 30 dias) identificado antes das datas; períodos e grupos gerados pelo banco; percentual e valor de cada grupo por período, com cada grupo fechando 100% e o seu valor-base; aprovação por quem aprova alterações, segregada de quem preparou e de quem gere o contrato; reprogramações numeradas com motivo, vigência, referência do contrato e, quando o término muda, instrumento de prorrogação assinado e memória do novo prazo; comparação entre original, vigente e proposta; gráfico acessível com tabela equivalente, marcos e exportação CSV. Escolhas do produto na decisão [0024](../decisoes/0024-cronograma-contratual.md), pendentes de confirmação, com a opção mais restritiva; cálculos na política `C360-CRONOGRAMA-CONTRATO-1` ([cálculos 9.1](../regras/calculos.md)); origem SICOP em CR-01 e CR-02 ([regras de contrato](../regras/contratos.md)).

Testado: ramo `claude/charming-curie-n1nhbt` a partir do commit base `20c2033` ([gates/base-commit.txt](issue-026/local/gates/base-commit.txt)), com as alterações desta issue ainda não integradas; o commit da entrega é o que contém este arquivo. PostgreSQL local 16.15 (a integração contínua usa 17.7 e não foi executada nesta máquina). Bancos de teste descartáveis por teste e o banco de desenvolvimento local. Dados fictícios em todos os testes.

Entregas:

- Migração `0049_contract_schedules.sql`: tabelas `contract_schedules`, `contract_schedule_periods`, `contract_schedule_groups` e `contract_schedule_cells`; guardas da versão, de períodos e grupos e das células; geração de períodos, grupos e células na abertura; prontidão interna e conferência para quem tem vínculo; isolamento por empresa, leitura com Consultar no contrato e bloqueio de esvaziamento. Permissões do papel de execução em `crates/persistence/src/migration.rs`.
- Domínio `crates/domain/src/contract_schedule.rs` (papéis, calendário, períodos, reprogramação, fechamento, distribuição pelos dias, valores por maiores restos, pendências, totais, acumulado e marcos).
- Persistência `crates/persistence/src/contract_schedules.rs`; serviço `crates/application/src/auth/organizations/contract_schedules.rs` (submódulo de `contracts.rs`: visão da ficha, comparação, comandos abrir, gravar grupo, distribuir pelos dias, aprovar e descartar, exportação); autorização de aprovação em `access.rs` (`schedule_authority`); comandos e visões em `crates/contracts/src/contracts.rs`; rota `GET /api/contratos/cronograma/exportar`; cinco ações novas no histórico com rótulo, campos, papel de revisão e máscara do texto livre.
- Tela: seção "Cronograma contratual" na ficha de `/contratos` (`crates/web/src/contracts/schedule.rs`) e estilos em `style/technical.css`.
- Documentação: [contratos](../contratos.md), decisão 0024, cálculos 9.1, [alçadas](../permissoes-alcadas.md), modelo de dados, persistência e desenvolvimento.

## Critérios de aceite

| Critério | Verificação |
|---|---|
| Cronograma zero não permite alterar valores/datas como se fosse original após aprovação | Aplicação `contract_schedule_zero_reprogramming_and_approval_follow_the_rules`: aprovado, o papel passa a "Original e vigente"; gravar grupo recebe recusa; pelo papel de execução e como dono do esquema (gatilhos ativos), mudar célula, término, descartar, incluir período, apagar versão, mudar grupo e esvaziar a tabela são recusados com a mensagem própria. Depois da reprogramação aprovada, as células do cronograma zero são idênticas às de antes (comparação célula a célula, não só o total). Provas P10 (sem prova isolada, ver abaixo), P12. |
| Cada grupo fecha 100% e total financeiro coincide com base correspondente | Aplicação: sem distribuição, a aprovação recebe `contract_schedule_not_ready` com a pendência do grupo; 50% dá "Faltam 50 pontos"; acima de 100 e contagem errada são recusados; "Distribuir pelos dias" fecha 100,00 e R$ 532,00; três percentuais 33,33/33,33/33,34 de R$ 532,00 dão R$ 177,32, 177,31 e 177,37 (maiores restos, testado). Banco: valor fora da parte exata recusado; aprovação direta de versão que não fecha recusada; a conferência só responde verdadeiro com cada grupo em 100% e o seu valor e a soma igual ao valor do contrato. Domínio: 100,00 com 33,33/33,33/33,34; 0,10 com 50/25/25 dá 0,05/0,03/0,02; incompleto truncado. Provas P5, P7, P15. |
| Mensal civil e 30 dias geram datas distintas corretamente identificadas | Aplicação `contract_schedule_civil_calendar_concurrency_and_direct_guards`: contrato civil de 12 meses gera 12 períodos que começam no mesmo dia do mês a partir da âncora, sem residual, e as datas diferem das do calendário de 30 dias para o mesmo início; no contrato de 30 dias, os períodos têm 30 dias e o último é residual, e conferem com o domínio. A ficha e o CSV mostram "Mensal civil: ..." ou "Mensal de 30 dias: ...". Domínio: 31/01 a 30/04/2027 dá fins 28/02, 31/03, 30/04 no civil e 02/03, 01/04, 30/04 (residual) em 30 dias. Navegador: o calendário aparece no início da seção. Prova P14. |
| Nova programação não apaga a comparação com a versão inicial; não pressupor execução | Aplicação: com a reprogramação aberta, a comparação tem 2 colunas (cronograma zero e proposta); aprovada e aberta outra, 3 (original, vigente e proposta). O cronograma zero continua listado com papel "Original". O período encerrado até a vigência fica como estava (aplicação e banco). Nenhum ato do cronograma mudou a versão do contrato nem a situação de execução. Nada lê execução ou medição. Navegador: a comparação aparece com "Proposta de revisão" e "Original e vigente". Provas P4, P9, P13. |

## Testes negativos exigidos

| Cenário | Onde |
|---|---|
| Empresa errada e pessoa sem vínculo | Aplicação: pessoa de outra empresa recebe `contract_unavailable` no comando e na exportação. Banco: quem não tem Consultar no contrato lê 0 versões, períodos, grupos e células e a conferência responde falso. HTTP: os quatro comandos novos e a exportação respondem como contrato inexistente (404, mesmo texto); sem sessão, 401; sem CSRF, 403; campo desconhecido, 400; consulta inválida sem nome interno na resposta. |
| Sem permissão e segregação | Aplicação: quem consulta e quem aprova não abrem nem distribuem (`contract_manage_denied`); quem consulta e o gestor não aprovam (`contract_schedule_approve_denied`); gestor com Aprovar alteração e Gerir contrato recebe `contract_schedule_conflict`; sem segundo fator, `mfa_required`. Banco: quem distribuiu não aprova nem com o vínculo de outra pessoa; quem tem Gerir contrato vigente não aprova; quem consulta não muda célula; gestor que não editou não muda célula. Provas P1, P2, P3, P8. |
| Versão antiga | Aplicação: versão do cronograma e versão do contrato antigas recebem `version_conflict`. |
| Mesma chave | Aplicação: repetida com o mesmo conteúdo devolve o resultado (`replayed`); com outro conteúdo, `operation_key_reused`. |
| Concorrência | Aplicação: duas gravações simultâneas na mesma versão, uma passa e a outra recebe `version_conflict`; duas aberturas simultâneas, uma só versão nasce; duas aprovações simultâneas, uma passa e há um só registro de aprovação no histórico. A aplicação trava o contrato e depois a versão; o banco trava o contrato antes de ler o estado. |
| Duplicidade | Uma versão em preparação por contrato (índice único e `contract_schedule_open`); número nunca reutilizado depois do descarte (prova P13). |
| Instrução direta | Banco, pelo papel de execução e como dono: períodos, grupos e células fora da abertura; mudar motivo; mudança em nome de outra pessoa; célula sem avanço da versão na mesma transação; reprogramação com término diferente sem instrumento; zero com motivo; abertura por quem não é gestor; contrato não formalizado. Provas P7, P8, P11, P12. |
| Reprogramação | Aplicação: sem motivo, vigência anterior a hoje ou à vigente, término fora da vigência do contrato, término diferente sem instrumento ou com o instrumento original, e instrumento sem término diferente são recusados com a explicação; com termo aditivo assinado e memória, abre. |
| Dados pessoais | Motivo, memória e motivo do descarte entram na lista de textos livres: quem só consulta não lê o texto na ficha (nem no JSON) nem no histórico e vê a função no lugar do e-mail de quem aprovou; quem aprova lê. Prova P6. |
| Comunicação de erro | Navegador: percentual acima de 100 recusado com "Nada foi gravado" e o valor digitado mantido no campo; gravação, distribuição, aprovação e abertura só pelo teclado; o percentual gravado volta ao campo com vírgula. |
| Contratos privados | Nenhuma obrigação de contratação pública; prorrogação automática pública não é aplicada; o término não passa da vigência do contrato. |

## Regras desligadas

Cada regra foi desligada sozinha, na migração (aplicada ao banco de teste descartável), no domínio ou no serviço; o teste rodou, falhou na asserção da própria regra e o arquivo foi restaurado por cópia. Registro com o trecho, o SHA-256 do arquivo desligado e do restaurado, a linha da falha e o SHA-256 dos arquivos finais em [regras-desligadas.log](issue-026/local/regras-desligadas.log). Todas rodaram com o código e os testes finais.

| ID | Regra desligada | Falha |
|---|---|---|
| P1 | Banco: quem preparou ou distribuiu não aprova | aprovação direta do gestor aceita |
| P2 | Banco: quem tem Gerir contrato vigente não aprova | aprovação direta aceita |
| P3 | Servidor: quem gere o contrato não aprova | código diferente de `contract_schedule_conflict` |
| P4 | Servidor: período encerrado fica como estava | gravação aceita |
| P5 | Servidor: aprovação só com a versão fechada | código diferente de `contract_schedule_not_ready` |
| P6 | Servidor: texto livre só a quem pode vê-lo | motivo visível a quem só consulta |
| P7 | Banco: valor do período é a parte exata | valor fora da faixa aceito |
| P8 | Banco: célula muda junto com a versão | célula alterada sem avanço da versão |
| P9 | Banco: período encerrado fica como estava | instrução direta aceita |
| P10 | Banco: célula de versão definitiva | **o teste continuou passando**: outras guardas recusam antes (editor e avanço da versão na mesma transação; versão definitiva não avança). Camada extra, sem prova isolada |
| P11 | Banco: término diferente exige instrumento e memória | abertura direta aceita |
| P12 | Banco: conteúdo da versão gravado na abertura | recusa veio de uma restrição da tabela, sem a mensagem da guarda |
| P13 | Banco: número nunca reutilizado | número 2 reutilizado depois do descarte |
| P14 | Banco: períodos civis | período 1 começando em 08/01 no lugar de 09/01 |
| P15 | Domínio: valor do grupo fechado pelos maiores restos | 0,02 no lugar de 0,03 |

## Gates

Registros em [gates](issue-026/local/gates/), todos depois da última mudança de código (horários em [horarios.txt](issue-026/local/gates/horarios.txt); comandos no início de cada registro; chaves lidas de arquivo fora do repositório e não registradas):

| Gate | Resultado |
|---|---|
| `cargo fmt --all --check` | rc=0 (repetido às 19:33 UTC) |
| `cargo xtask check` | rc=0 (72 issues, 192 regras; política sem lógica JS/TS própria nem credenciais) |
| Clippy SSR (`--workspace --all-targets -D warnings`) | rc=0 |
| Clippy WASM (`hydrate`, `wasm32-unknown-unknown`) | rc=0 |
| Testes nativos `cargo test --locked --workspace` (19:02 a 19:06 UTC) | 457 passaram, 0 falharam, 305 ignorados (dependem de banco ou navegador); o teste `worksheet_html_contains_only_its_page_before_hydration` não travou nesta rodada |
| Persistência com PostgreSQL (`--ignored`) | 106 passaram, 0 falharam |
| Aplicação com PostgreSQL (`--ignored --test-threads=1`, 19:06 a 19:26 UTC) | 147 passaram, 0 falharam (2 desta issue) |
| HTTP (`canteiro-api --test auth`, banco de desenvolvimento) | 23 passaram, 0 falharam |
| `cargo xtask build` e `cargo xtask budget` | rc=0; WASM 1.017.538 de 1.048.576 B (Brotli), JS 9.276 B, CSS 16.952 B. O limite não foi alterado (antes desta issue, 1.005.940 B; acréscimo de 11.598 B) |
| Verificador de cálculo retirado de `target/site` antes do orçamento e regenerado depois | rc=0 |
| Navegador, todos os 18 arquivos numa rodada, sem filtro (`--no-fail-fast -- --ignored --nocapture`, 19:41 a 19:57 UTC) | 28 passaram, 0 falharam (1 desta issue) |
| Domínio desta issue (`contract_schedule`) | 6 passaram, dentro dos nativos |
| Banco de desenvolvimento | Migrado pelo papel de migração até a 0049, sem superusuário, SHA-384 registrado e igual ao do arquivo ([dev-migrate.log](issue-026/local/dev-migrate.log)) |

SHA-256 dos registros, das capturas e do registro das provas em [SHA256SUMS](issue-026/local/SHA256SUMS), gerado depois do último registro.

Capturas a 360 e 1280 px, abertas e conferidas: [proposta do gestor](issue-026/local/capturas/contracts-cronograma-proposta-1280.png) ([360](issue-026/local/capturas/contracts-cronograma-proposta-360.png)), [reprogramação com comparação](issue-026/local/capturas/contracts-cronograma-reprogramacao-1280.png) ([360](issue-026/local/capturas/contracts-cronograma-reprogramacao-360.png)) e [consulta sem formulários e sem o motivo](issue-026/local/capturas/contracts-cronograma-consulta-1280.png) ([360](issue-026/local/capturas/contracts-cronograma-consulta-360.png)). A página não rola na horizontal (asserção do ensaio); a 360 px a tabela de períodos rola dentro da própria área, com foco por teclado. O gráfico tem rótulo e a quantidade de pontos confere com as linhas da tabela. Abrir, gravar, distribuir, aprovar e abrir a reprogramação só pelo teclado no ensaio. O ensaio formaliza o contrato de verdade: envia o instrumento e o termo aditivo fictícios pela API de documentos, registra a assinatura e formaliza por outra pessoa.

## Revisão adversarial

Achados durante a implementação, corrigidos antes do commit:

- Quem tem Gerir contrato vigente, sem ser gestor indicado e sem ter distribuído, conseguia aprovar com Aprovar alteração (o teste pegou). Corrigido na aplicação e no banco, com teste próprio nas duas camadas (provas P2 e P3).
- Uma célula podia ser mudada por instrução direta depois de o aprovador ler a versão, sem mudar a versão da proposta. O banco passou a exigir que a célula mude na mesma transação em que a versão avançou, pela mesma pessoa (prova P8).
- Grupo ainda incompleto era marcado com diferença de valor; o valor incompleto passou a ser a parte truncada de cada percentual e a diferença só é conferida no grupo fechado.
- Os registros do histórico dos atos do cronograma citavam a versão da ficha do contrato como se o ato a mudasse; a referência foi retirada (os atos do cronograma não mudam a versão do contrato).
- Corpos de teste grandes estouravam a pilha nos testes de depuração; foram divididos em fases em caixa, sem aumentar a pilha.
- O campo de percentual mostrava o valor gravado com ponto; passou a mostrar com vírgula, como a pessoa digita (verificado no navegador).
- Concorrência, saldo (soma dos grupos igual ao valor do contrato), empresa errada, versão antiga, duplicidade e comunicação de erro: ver as tabelas acima.

## Limites que ficam

- Execução acumulada anterior no primeiro período da reprogramação (CR-01), reprogramação integrada com medição e aditivo de prazo e valor ficam para as issues 40 e 42; o período encerrado preserva o programado.
- Só o intervalo mensal (civil ou 30 dias); semanal, quinzenal e outros ficam para a issue 42 (decisão 0024, K4, pendente).
- A instrução direta pelo papel de execução trava a versão antes do contrato, enquanto a aplicação trava o contrato antes da versão; uma corrida entre os dois caminhos pode terminar com o PostgreSQL abortando uma das transações por impasse, sem gravar nada inconsistente. Não testado.
- O segundo fator da aprovação é conferido na aplicação; o banco confere vínculo, segregação, delegação e fechamento, mas não sabe se a sessão passou pelo segundo fator.
- A alçada da aprovação é conferida sobre zero, porque o cronograma não muda o valor do contrato (K7, pendente).
- A frase mostrada a quem não pode ler o motivo diz que ele é visível a quem gere ou formaliza o contrato; no cronograma, quem aprova alterações também o lê. A frase é comum às outras seções do contrato e não foi mudada.
- A exportação é CSV; planilha com fórmulas e PDF não foram feitos nesta etapa.
- PostgreSQL local 16.15; a integração contínua usa 17.7 e não foi executada nesta máquina.
- Nada disso afirma aprovação comercial; a aceitação é do responsável pelo produto.
