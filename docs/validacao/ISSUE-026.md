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

## Correção das revisões 025-fix e 026

As seções acima ficam como estavam e descrevem o commit `9988feb`. Esta seção descreve a correção dos achados das revisões adversariais da correção da issue 25 (revisão 025-fix: Importantes I-1 e I-2, Menores m1 a m5) e da issue 26 (Bloqueante B-1, Importantes I-1 a I-3, Menores m1 a m7). Testado: ramo `claude/charming-curie-n1nhbt` a partir de `9988feb`, com as alterações ainda não integradas; o commit da correção é o que contém esta seção. PostgreSQL local 16.15. Dados fictícios.

Entregas: migração nova `0050_schedule_and_quotation_origin_review.sql` (as 0001 a 0049 não mudaram), domínio, serviço, tela, testes e documentação. Nenhum evento novo no histórico: os atos continuam os mesmos, só mudam a regra e as mensagens.

### Achados e correções

| Achado | Correção | Teste (positivo e negativo) | Prova |
|---|---|---|---|
| 026 B-1: com período encerrado, regravar recalculava o valor dele e o banco recusava, com "Atualize a página" | Domínio `amounts_kept`: o valor do encerrado fica como estava e só o que sobra do valor-base é repartido entre os livres, pelos percentuais sobre os pontos livres, por maiores restos (desempate pela posição); a mesma regra nas pendências (`issues`), em "Distribuir pelos dias" e na política 9.1. Banco (0050): o período livre aceita de `trunc(resto × pct / pontos livres, 2)` a um centavo acima. A recusa final do banco passou a ter código próprio (`contract_schedule_cell_refused`) e diz que repetir não resolve e o que informar ao suporte, sem mandar atualizar a página. Na abertura, os valores dos livres são recalculados pela regra nova (sem teste nesta correção; teste e prova acrescentados na correção da revisão 026-fix, m2, registrada em [ISSUE-027](ISSUE-027.md)) | Domínio `frozen_periods_keep_their_value_and_only_the_rest_is_split`: R$ 532,00, 33,33% encerrado a 177,32 e 33,30%/33,37% livres dão 177,32, 177,15 e 177,53 (a repartição global daria 177,31, 177,16 e 177,53); o caso de R$ 1,01; incompleto truncado; contagem errada e encerrados acima do valor recusados. Aplicação `contract_schedule_frozen_value_residual_copy_and_definitive_versions`: cronograma zero 33,33/33,33/33,34 aprovado; reprogramação com o período 1 encerrado a R$ 177,32; gravar 33,33/33,30/33,37 pela aplicação dá certo, mantém 177,32 e soma 100,00 e R$ 532,00; regravar diz "já conferem"; "Distribuir pelos dias" mantém 177,32; aprovada. Banco: 177,15 e 177,53 aceitos, 177,20 recusado, e 0,25% com 1,34 recusado (a regra antiga aceitaria) e com 1,32 aceito | R1 (banco), R2 (domínio) |
| 026 I-2: o período residual da versão vigente não era copiado na reprogramação com término maior | 0050: a cópia é pela data de início do período (o residual passa ao período cheio que começa na mesma data); a abertura avisa o grupo que, depois da cópia, não fecha 100% | Aplicação: no cronograma de critério 1, a reprogramação copia o residual, sem "não fecha"; contrato com término vencido (12 dias) reprogramado até o dia 40 com aditivo: o período 1 nasce encerrado com 100,00% e R$ 532,00 | R3 |
| 026 I-1: P10 não tinha prova isolada; no descarte, só a guarda de estado protege as células | Teste novo: descarte e mudança de célula na mesma transação, pelo papel de execução e como dono, recusados com o texto da guarda de estado | Aplicação, mesma função de teste | R4 (P10 refeita) |
| 026 I-3: o critério 1 conferia só que houve erro | Os laços do critério 1 usam `refused_with` com o texto de cada guarda: célula de versão aprovada ("Versão aprovada ou descartada é definitiva"), avanço da versão ("Versão de cronograma aprovada ou descartada é definitiva"), término ("são gravados na abertura e não mudam"), descarte; períodos pelo papel de execução, falta de privilégio (`42501`, declarado como tal); como dono, célula, apagar células, versões e períodos, mudar períodos e grupos e esvaziar ("não podem ser alterados ou removidos"), o que mostra que a recusa vem da guarda e não da chave estrangeira | `contract_schedule_zero_reprogramming_and_approval_follow_the_rules` | Tabela de critério 1 corrigida abaixo |
| 026 m1: P1 desligava a recusa inteira | Teste novo: pessoa que distribuiu a versão (incluída entre os editores no banco de teste) e não gere o contrato, com o próprio vínculo de Aprovar alteração, é recusada no banco ("Aprovar o cronograma exige") e na aplicação (`contract_schedule_conflict`); fora dos editores, aprova | Mesma função de teste | R5 (P1 refeita, só a cláusula dos envolvidos) |
| 026 m2: "Aprove ou descarte" ao gestor | "Peça a aprovação a quem aprova alterações neste contrato ou descarte a versão antes de abrir outra" | Aplicação: segunda abertura com `contract_schedule_open` e o texto novo, sem o antigo | - |
| 026 m3: "Grave a distribuição de novo" sem efeito | Regravar recalcula os valores; "Nada mudou" só quando percentuais e valores já conferem; a pendência diz "Grave a distribuição desse grupo para recalcular os valores" | Aplicação: "já conferem"; o texto da pendência não tem teste próprio (a pendência não aparece depois da correção pelo fluxo) | - |
| 026 m4: "aditivo de vigência" inexistente | A mensagem diz que o término fica até o fim da vigência atual e que a ampliação por aditivo ainda não está disponível nesta versão | Aplicação: término depois da vigência com o termo aditivo, `invalid_input` com o texto novo | - |
| 026 m5: mais grupos que o limite, causa falsa | A abertura confere antes a quantidade de códigos de grupo e recusa com `contract_schedule_groups_limit` e mensagem própria | Sem teste automatizado (exigiria mais de 200 códigos de grupo); limite | - |
| 026 m6: gravar um grupo apagava o digitado nos outros | A limpeza depois do sucesso usa o prefixo do grupo (`sc-v-{grupo}-`) | Sem teste próprio no navegador (o ensaio tem um grupo); conferido no código | - |
| 026 m7: K15 sem o limite de leitura direta | K15 declara que a leitura direta pelo papel de execução com Consultar vê o texto (como S15 e E9) | Documentação | - |
| 025-fix I-1: escolha com origem devolvida morria em silêncio | A conferência avisa antes de devolver ou desaprovar revisão que é origem de cotação não cancelada (função `budget_revision_quoted`, 0050, conferindo pessoa, empresa e Conferir ou Aprovar orçamento); a mensagem do ato repete; a cotação mostra "A revisão cotada voltou para ajuste"; a proposta e a aprovação da escolha são recusadas com `quotation_origin_changed` (aplicação) e a aprovação também no banco (gatilho `guard_quotation_decision_origin`); "pronta para formalizar" só com a origem íntegra; o cancelamento com escolha pendente diz para recusá-la antes, e com escolha aprovada aponta nova cotação; a opção de base aparece marcada como indisponível | Aplicação `quotation_origin_returned_is_announced_and_blocks_the_choice` (devolução: aviso, mensagem, `origin_changed`, escolha não pronta, recusa com código e saída, recusa direta no banco, saída percorrida: recusar e cancelar, e nova cotação limpa) e `quotation_origin_unapproved_after_choice_is_announced` (ramo da desaprovação, com escolha aprovada); quem não confere o orçamento não tem a resposta | R7, R8, R9 |
| 025-fix I-2: saída "crie uma nova revisão" recusada | A recusa da devolução diz a saída real: aprovar a origem por quem tem a alçada e, depois, criar a nova revisão a partir dela; sem aprovador, falar com o administrador (decisão pendente). A criação de revisão com a origem finalizada recusa com a mesma explicação, e o motivo do bloqueio deixou de oferecer "devolva-a". K21 registra a alternativa pendente de marcar a origem como vinculada na formalização | `contract_supplier_choice_base_segregation_and_concurrency`: mensagens, nota, motivo do bloqueio, criação recusada antes e aceita depois da aprovação (saída percorrida) | - |
| 025-fix m1: hora de criação da cotação gravável pelo cliente | 0050: gatilho que grava `created_at` pelo relógio do banco no INSERT | Cotação inserida direto com 2099-01-01 fica com a hora do banco | R10 |
| 025-fix m2: E9 sem o limite de leitura direta | E9 e `contratos.md` declaram o limite | Documentação | - |
| 025-fix m3 e m4: inexatidões em ISSUE-025.md | Nota acrescentada em [ISSUE-025.md](ISSUE-025.md); a devolução no banco provada desligando `'return'` na lista da 0048 | `contract_supplier_choice_base_segregation_and_concurrency` | R6 |
| 025-fix m5: lacunas pequenas | Mensagem da nova rodada para revisão descendente sem serviço cotado; opção de base com origem mudada marcada como indisponível (teste); cancelamento confere código e texto; ramo da desaprovação testado; mensagem da promoção com a recusa da escolha pendente; pendência de estrutura em contrato formalizado sem a saída inexistente (teste) | `global_stages_*`, `quotation_review_fixes_close_promotion_registrar_and_scope` | - |

Correção da tabela de critério 1 (seção acima): "são recusados com a mensagem própria" passou a valer só agora, com os textos conferidos; a recusa de `UPDATE` em períodos pelo papel de execução vem da falta de privilégio (`42501`), não de guarda. Correção da linha P10: a observação "outras guardas recusam antes" era inexata. Na versão aprovada, a guarda de estado é a primeira a recusar a célula; o teste antigo passava sem ela porque só conferia que houve erro, e a guarda seguinte (célula na mesma transação do avanço da versão) recusava. No descarte, o gestor está entre os editores e avança a versão na mesma transação, e só a guarda de estado protege as células. R4 desliga essa guarda e o teste novo falha (`contract_schedules_tests.rs:1255`).

Achado desta correção, registrado: R1 continuou passando na primeira rodada das provas. Nos números do caso de R$ 532,00, a faixa antiga (parte do valor-base inteiro) e a nova (parte do que sobra) aceitam os mesmos valores; a recusa do B-1 vinha da mudança do valor do período encerrado, que a aplicação corrigiu. O teste ganhou o caso de 0,25% com 1,34, que só a regra nova recusa, e as provas foram refeitas. R10 também continuou passando na primeira rodada: a divisão por zero do teste era constante e o banco a avaliava antes de ler a linha; o teste foi corrigido e R7 a R10 foram refeitas.

### Regras desligadas (correção)

Cada regra foi desligada sozinha, o teste rodou com o código e os testes finais, falhou na asserção da própria regra e o arquivo foi restaurado por cópia, com o SHA-256 conferido. Trecho, SHA-256 do arquivo desligado e do restaurado, linha da falha e SHA-256 dos testes em [correcao/regras-desligadas.log](issue-026/local/correcao/regras-desligadas.log) (29/12/2026, de 20:58:51 a 21:17:30 UTC, com R7 a R10 refeitas depois da correção do teste da hora e R1, R3, R4 e R5 refeitas de 21:16:20 a 21:17:30 depois das asserções de m2 e m4; as linhas abaixo são as da última rodada). Nota da revisão 026-fix, m5 (30/12/2026): o fim do intervalo dizia 21:10:17 e a linha de R7 dizia 1246, que são da primeira rodada; os dois foram corrigidos aqui conforme o próprio registro, sem mudar o resultado (os gates começaram às 21:17:45).

| ID | Regra desligada | Falha |
|---|---|---|
| R1 | Banco (0050): o valor do livre é a parte do que sobra (`IF s.number > 0` desligado, resto igual ao valor-base inteiro) | 0,25% com 1,34 aceito (`contract_schedules_tests.rs:1351`) |
| R2 | Domínio: repartir só o que sobra (`amounts_kept` sempre global) | 177,31/177,16/177,53 no lugar de 177,32/177,15/177,53 |
| R3 | Banco (0050): cópia pela data de início (exigindo também o mesmo fim) | a abertura avisa que o grupo não fecha 100% (`:1427`) |
| R4 | Banco (0050): célula de versão aprovada ou descartada (P10 refeita) | descarte e célula na mesma transação aceitos (`:1255`) |
| R5 | Banco (0049): só a cláusula dos envolvidos na aprovação (P1 refeita) | quem distribuiu aprova com o próprio vínculo (`:1289`) |
| R6 | Banco (0048): `'return'` retirado da lista (as duas recusas da devolução) | devolução direta aceita (`contracts_tests.rs:1317`) |
| R7 | Banco (0050): aprovação da escolha com origem mudada | aprovação direta aceita (`contract_stages_tests.rs:1248`) |
| R8 | Servidor: recusa da aprovação com origem mudada | código `quotation_refused` (do banco) no lugar de `quotation_origin_changed` |
| R9 | Servidor: aviso na conferência | a nota da origem de cotação não aparece |
| R10 | Banco (0050): hora de criação pelo relógio do banco | cotação gravada com 2099-01-01 |

### Gates da correção

Registros em [correcao/gates](issue-026/local/correcao/gates/), numa só execução do roteiro, de 21:17:45 a 22:14:51 UTC de 29/12/2026, depois da última mudança de código (as provas terminaram antes e restauraram os arquivos por cópia; o SHA-256 dos arquivos de código no início e no fim da rodada é o mesmo, em `codigo-sha256-inicio.txt` e `codigo-sha256-fim.txt`). Horários em [horarios.txt](issue-026/local/correcao/gates/horarios.txt). Chaves lidas de arquivo fora do repositório e não registradas.

| Gate | Horário (UTC) | Resultado |
|---|---|---|
| `cargo fmt --all -- --check` | 21:17:45 | rc=0 (repetido depois da última mudança de documentação, ver abaixo) |
| `cargo xtask check` | 21:17:47 | rc=0 (72 issues, 192 regras; política sem lógica JS/TS própria nem credenciais) |
| Clippy SSR (`--workspace --all-targets -D warnings`) | 21:17:49 | rc=0 |
| Clippy WASM (`hydrate`, `wasm32-unknown-unknown`) | 21:17:57 | rc=0 |
| Testes nativos `cargo test --locked --workspace` | 21:17:57 a 21:22:05 | 458 passaram, 0 falharam, 308 ignorados (dependem de banco ou navegador); `worksheet_html_contains_only_its_page_before_hydration` passou, sem travar |
| Persistência com PostgreSQL (`--ignored`) | 21:22:05 a 21:23:02 | 106 passaram, 0 falharam |
| Aplicação com PostgreSQL (`--ignored --test-threads=1`) | 21:23:02 a 21:43:40 | 150 passaram, 0 falharam (3 novos nesta correção) |
| Limite de tentativas antes do HTTP | 21:43:40 | `DELETE 1847` |
| HTTP (`canteiro-api --test auth`, banco de desenvolvimento) | 21:43:40 a 21:49:43 | 23 passaram, 0 falharam |
| `cargo xtask build` | 21:49:43 a 21:57:57 | rc=0 |
| `cargo xtask budget`, com o verificador retirado de `target/site` | 21:57:57 | rc=0; WASM 1.017.539 de 1.048.576 B (Brotli), JS 9.278 B, CSS 16.952 B; limite não alterado (antes 1.017.538 B) |
| Verificador de cálculo regenerado em `target/site` | 21:57:58 | rc=0 |
| Limite de tentativas antes do navegador | 21:58:09 | `DELETE 331` |
| Navegador, os 18 arquivos numa rodada, sem filtro (`--no-fail-fast -- --ignored --nocapture`) | 21:58:09 a 22:14:51 | 28 passaram, 0 falharam |
| Banco de desenvolvimento | 21:10:33 a 21:10:42 | Migrado pelo papel de migração (sem superusuário nem dispensa de RLS) até a 0050; SHA-384 `8c1e6f9b433476c725ac3730a186ffd56ce68a9b689ad394f994d777d79da09327026592f5265fa2ffb31ef4a70fe789`, igual ao do arquivo ([correcao/dev-migrate.log](issue-026/local/correcao/dev-migrate.log)) |

Os conectores do próprio Chrome tentaram serviços externos durante o ensaio, recusados pelo ambiente, sem efeito nos testes.

Capturas da rodada em [correcao/capturas](issue-026/local/correcao/capturas/), abertas e conferidas: na [reprogramação](issue-026/local/correcao/capturas/contracts-cronograma-reprogramacao-1280.png), o período 7 (antes residual, 1,10% e R$ 2,75) foi copiado para o período que começa na mesma data, e o grupo fecha 100%; a seção diz "Peça a aprovação a quem aprova alterações neste contrato ou descarte a versão antes de abrir outra". SHA-256 dos registros, das capturas e das provas em [correcao/SHA256SUMS](issue-026/local/correcao/SHA256SUMS).

### Limites que ficam (correção)

- A escolha já aprovada com origem devolvida continua sem saída própria (não é cancelada nem anulada pela nova rodada do mesmo escopo), e a restrição de promoção de quem respondeu continua; a saída é nova cotação. Pendente de decisão (K21).
- Sem aprovador possível para a origem finalizada da escolha de contrato formalizado, a variação fica sem nova revisão. Pendente de decisão (K21), com a alternativa de marcar a origem como vinculada na formalização.
- A conferência do limite de grupos na abertura não tem teste automatizado.
- A leitura direta no banco por quem tem Consultar continua vendo motivo, memória e critério (K15, E9, S15).
- PostgreSQL local 16.15; a integração contínua usa 17.7. Nada disso afirma aprovação comercial.
