# Validação da issue #29

## Objeto

Qualidade, advertências e ações corretivas: não conformidade (NC) com requisito, constatação, responsável, prazo, evidência, correção, devolução com novo ciclo e encerramento com aceite segregado e definitivo; advertência em contrato formalizado em que a empresa contrata, com fatos, referências (serviço, projeto, folha do diário, NC), anexos (fotos e documentos), destinatário Fornecedor do contrato, emissão por outro gestor, revisão definitiva com comprovante (SHA-256 do conteúdo, destinatário e data), envio pela fila de comunicações existente com falha visível e reenvio, e resposta do destinatário. Nenhuma multa ou sanção automática. Escolhas do produto na decisão [0027](../decisoes/0027-qualidade-advertencias.md), pendentes de confirmação, com a opção mais restritiva; origem em OP15 (Adaptada, [regras de operação](../regras/operacao.md), fonte SIC-028 pp.1-4); guia em [qualidade.md](../qualidade.md).

Testado: ramo `claude/charming-curie-n1nhbt` a partir do commit base `29dea3b` ([gates/base-commit.txt](issue-029/local/gates/base-commit.txt)), com as alterações desta issue ainda não integradas; o commit da entrega é o que contém este arquivo. PostgreSQL local 16.15 (a integração contínua usa 17.7 e não foi executada nesta máquina). Bancos de teste descartáveis por teste e o banco de desenvolvimento local. Dados fictícios em todos os testes; imagens e PDFs gerados no próprio teste.

Entregas:

- Migração `0055_quality.sql`: oito tabelas, gatilhos de guarda, duas verificações adiadas, políticas restritivas de leitura, funções de leitura e o tipo `quality_warning` na saída transacional (detalhe em [persistência](../persistencia.md)). Permissões do papel de execução em `crates/persistence/src/migration.rs`; lista de versões até a 55 em `database_tests.rs`.
- Domínio `crates/domain/src/quality.rs` (limites, estados, prazo, destaque, segregação do aceite, imagem sem localização); persistência `crates/persistence/src/quality.rs`; serviço `crates/application/src/auth/organizations/quality.rs` (tela descrita pelo servidor, comandos, arquivos, idempotência e auditoria); entrega pela fila em `crates/application/src/jobs.rs` (tipo `quality_warning`, destinatário que perdeu o vínculo vira falha visível); contratos `crates/contracts/src/quality.rs`; rotas `GET /api/qualidade/contexto`, `GET /api/qualidade/arquivo` e `POST /api/qualidade/comando` (CSRF, origem, chave de operação, 64 KiB) em `crates/api/src/quality.rs`.
- Histórico: os 13 eventos novos têm rótulo, entidade, campos, papel de revisão e máscara do motivo em `crates/application/src/auth/organizations/history.rs` (é ali que ficam os rótulos do histórico; `crates/persistence/src/history.rs` só guarda a fila e não precisou mudar). A comunicação de advertência aparece como "Advertência de qualidade", com texto próprio para destinatário sem vínculo.
- Tela `/qualidade` (`crates/web/src/quality.rs`), item "Qualidade" na navegação, estilos em `style/quality.css` (copiado pelo `xtask build`). O ensaio da ordem de início ganhou `ready_as(h, perspectiva)`; `ready` continua igual (receita).

## Critérios de aceite

| Critério | Verificação |
|---|---|
| Alterar advertência enviada cria revisão e mantém comprovante anterior | Aplicação `quality_warning_change_after_sending_creates_revision_and_keeps_previous_proof`: depois da emissão e da entrega, gravar é recusado (`quality_state`, "abra nova revisão com motivo"); motivo curto recusado; nova revisão copia conteúdo e anexo; emitida a revisão 2, o SHA-256 da revisão 1 é o mesmo de antes, a ficha mostra a revisão 1 com os fatos originais, o resumo, o anexo e "Envio 1 ... entregue" (destinatário e data). Banco, pelo papel de execução: UPDATE do conteúdo emitido, DELETE de anexo e de envio e UPDATE do envio recusados. Navegador: emissão e ficha com envio entregue e resumo. Prova P2. |
| NC só encerra com evidência e aceite competente | Aplicação `quality_nc_closes_only_with_current_evidence_and_competent_acceptance`: sem evidência da correção, informar é recusado (`quality_evidence_required`); outro executor não é o responsável; quem só registra não encerra; devolução abre o ciclo 2 e a evidência do ciclo 1 não conta; quem informou a correção (e confere) não encerra (`quality_segregation`); outra pessoa que confere encerra; encerrada é definitiva. Banco: correção sem evidência, encerramento pelo próprio corretor, salto de Aberta para Encerrada, mudança da encerrada, apagar evidência e mudar o histórico recusados. Navegador: correção, aceite e ficha sem formulários. Prova P1. |
| E-mail repetido pela fila não cria uma nova advertência | Aplicação `quality_queue_repetition_does_not_create_new_warning_and_failure_is_visible`: emissão repetida com a mesma chave devolve a resposta registrada; a mesma chave de deduplicação na fila é recusada (23505); entrega feita antes da queda e repetida pela fila gera um aviso; duas rodadas da fila não mudam nada; contagens de advertência, revisões, envios e mensagens iguais. Reenvio de envio entregue ou pendente recusado ("depois de falha"); com o serviço fora, a ficha mostra "Falha de comunicação" e o reenvio cria a tentativa 2, que é entregue; destinatário que perdeu o vínculo gera falha visível sem aviso. Banco: tentativa sem falha anterior recusada. Prova P3. Corrigido na revisão 029, I1: esta linha dizia que o "e-mail" do critério correspondia ao aviso na caixa de avisos, sem envio de e-mail, o que não atendia ao critério; desde a 0056 cada tentativa leva também uma cópia por e-mail pela fila de e-mail existente, guardada até a entrega do aviso e entregue uma vez com dois processos de entrega e dois consumidores (teste `quality_old_revision_is_not_delivered_and_mail_follows_the_notice_once`; decisão 0027, D16). |
| Fornecedor restrito não vê ocorrência de outra obra nem anexo fora do escopo | Aplicação `quality_restricted_supplier_sees_neither_other_work_nor_attachment_out_of_scope`: o fornecedor do contrato A não vê obras, recebe só a advertência do seu contrato, sem a revisão em rascunho; a advertência e a NC da obra B, por qualquer combinação de identificadores, dão `quality_unavailable`; o próprio anexo sai sem localização; anexo da obra B, anexo do rascunho, evidência da NC e troca de anexo entre advertências dão `quality_unavailable`; fornecedor de outro contrato não é aceito como destinatário; arquivo da obra A não entra na advertência da obra B; o fornecedor A não responde à advertência B (aplicação e banco). Banco, pelo papel de execução: zero linhas de B e do rascunho em todas as tabelas; função interna sem permissão; leitura da entrega só sem pessoa na transação. Navegador: fornecedor vê só "Advertências recebidas". Prova P4. |

Experiência: a lista da obra põe primeiro o que está vencido ou perto do prazo, com aviso em texto e prazo; a ficha mostra bloqueios com o motivo e a saída real (por exemplo, "Envie o arquivo em Documentos e volte a esta ficha"); a resposta do destinatário é um campo de texto na própria ficha. Recusa por versão antiga mantém o texto digitado (navegador: outra sessão altera a NC pela API enquanto a correção está digitada; a recusa diz "continua no formulário", o campo mantém o texto, o aviso "O formulário mantém o que você digitou" aparece e o reenvio grava).

## Testes negativos exigidos

| Cenário | Onde |
|---|---|
| Empresa errada | Aplicação `quality_wrong_company_and_wrong_work_get_the_same_answer`: pessoa de outra empresa recebe `quality_unavailable` em consulta e comandos; contexto de outra empresa, `context_changed`; banco: zero linhas. HTTP: obra e NC de outra empresa com o mesmo texto da inexistente (404), comandos 404. |
| Obra errada e troca de ID | NC da obra A citada com a obra B, folha do diário inexistente, documento de outra obra (aplicação e inserção direta no banco), anexo de advertência trocado, evidência inexistente pela rota de arquivo (HTTP 404). |
| Versão antiga e concorrência | `quality_old_version_keeps_typed_text_and_concurrent_acceptance_has_one_winner`: versão antiga com `version_conflict` e a mensagem do formulário mantido; encerrar e devolver ao mesmo tempo na mesma versão (duas pessoas que conferem): um vence, o outro recebe `version_conflict`, histórico com 5 passos; rascunho alterado por outro gestor. HTTP: 409 com a mesma mensagem. Banco: avanço de versão fora de um recusado. |
| Duplicidade e repetição | Mesma chave com o mesmo pedido devolve a resposta (`replayed`); com outro pedido, `operation_key_reused`; evidência repetida `quality_duplicate`; fila acima. |
| Sem permissão e segregação | Abrir NC sem Conferir medição; corrigir sem ser o responsável; preparar advertência sem ser gestor (`quality_manager_denied`); receita recusada (aplicação e banco); quem escreveu não emite (aplicação e banco); responder sem ser destinatário (`quality_recipient_denied`). Banco: em nome de outra pessoa, responsável sem Registrar execução, prazo fora do limite, colunas permanentes e lista de quem escreveu sem permissão do papel de execução, `TRUNCATE` recusado (`quality_database_guards_refuse_direct_instructions`). |
| Entrada inválida | Ação inexistente, campos demais, sem chave de operação (`operation_key_required`); HTTP: sem CSRF 403, sem chave 400, campo desconhecido 400, acima de 64 KiB 413, consultas e alvos de arquivo malformados 400. |
| Comunicação de erro | Mensagens com motivo e saída real, terminando em "Nada foi gravado." quando nada mudou; teste unitário confere que os textos não citam banco, tabela nem travessão. |
| Sanção e contratação pública | A ficha diz que o sistema não calcula multa, desconto nem sanção (conferido no teste e no navegador). Nenhuma obrigação de contratação pública. |

## Regras desligadas

Cada prova desliga juntas as camadas da mesma regra (aplicação e banco), roda o teste contra o banco descartável e restaura por cópia com SHA-256 conferido. Registro completo, com trechos, SHA-256 antes, desligado e restaurado e as linhas da falha, em [regras-desligadas.log](issue-029/local/regras-desligadas.log). Em todas, o ato passou a ser aceito e o teste falhou na asserção da própria regra ("o ato devia ser recusado" ou "rascunho escondido"). Uma primeira rodada (antes de `cargo fmt`) foi descartada e está explicada no registro: em P2 o ramo de emissão do gatilho ainda recusava a mudança com outro código, e a prova passou a desligar também essa camada.

| ID | Regra desligada (camadas) | Falha |
|---|---|---|
| P1 | Correção só com evidência da correção do ciclo (aplicação e `guard_quality_nc`) | informar a correção sem evidência foi aceito |
| P2 | Revisão emitida é definitiva (aplicação `draft_only` e bloco da emitida em `guard_quality_warning_revision`, que também protege o ramo de emissão) | gravar a revisão emitida foi aceito |
| P3 | Nova tentativa só depois de falha (aplicação e `guard_quality_warning_send`) | reenvio de envio entregue foi aceito |
| P4 | Rascunho só para gestor (filtro da aplicação e `quality_revision_reader`) | o fornecedor viu a revisão 2 em rascunho |

## Gates

Registros em [gates](issue-029/local/gates/), todos depois da última mudança de código, numa só rodada (horários em [horarios.txt](issue-029/local/gates/horarios.txt); comando no início de cada registro; chaves lidas de arquivo fora do repositório e não registradas). SHA-256 dos arquivos de código desta issue no início e no fim da rodada em [codigo-sha256-inicio.txt](issue-029/local/codigo-sha256-inicio.txt) e [codigo-sha256-fim.txt](issue-029/local/codigo-sha256-fim.txt). Uma rodada anterior foi interrompida por disco cheio (o cache incremental de compilação ocupava 23 GB) e um aviso do clippy no arquivo de testes; o cache foi apagado, o aviso corrigido e a rodada inteira refeita com `CARGO_INCREMENTAL=0` (não muda as flags de compilação). As provas de regra desligada rodaram antes da rodada, com o mesmo código da aplicação e da migração.

| Gate | Resultado |
|---|---|
| `cargo fmt --all -- --check` | rc=0 |
| `cargo xtask check` | rc=0; repetido depois da última mudança da documentação ([xtask-check-docs.log](issue-029/local/gates/xtask-check-docs.log)) |
| Clippy SSR (`--workspace --all-targets -D warnings`) | rc=0 |
| Clippy WASM (`hydrate`, `wasm32-unknown-unknown`) | rc=0 |
| Testes nativos `cargo test --locked --workspace` | 480 passaram, 0 falharam, 331 ignorados (dependem de banco ou navegador), em 66 resultados; 6 desta issue (5 do domínio, 1 das mensagens) |
| Persistência com PostgreSQL (`--ignored`) | 108 passaram, 0 falharam (lista de versões até a 55, papel de execução sem DDL) |
| Aplicação com PostgreSQL (`--ignored --test-threads=1`) | 166 passaram, 0 falharam (7 desta issue), 09:41 a 10:07 UTC |
| HTTP (`canteiro-api --test auth`, banco de desenvolvimento) | 25 passaram, 0 falharam (1 desta issue) |
| `cargo xtask build` e `cargo xtask budget` | rc=0; WASM 1.024.307 de 1.048.576 B (Brotli), JS 9.296 B, CSS 18.027 B. O limite não foi alterado (antes desta issue, 1.010.438 B; acréscimo de 13.869 B; folga de 24.269 B) |
| Verificador de cálculo retirado de `target/site` antes do orçamento e regenerado depois | rc=0 (o diretório não existia antes do orçamento; regenerado depois) |
| Navegador, todos os arquivos numa rodada, sem filtro (`--no-fail-fast -- --ignored --nocapture`) | 31 passaram, 0 falharam, em 18 arquivos (20 resultados; 1 desta issue, `quality_works_in_the_browser`; os ensaios que usam a preparação da ordem de início, agora `ready_as`, também passaram), 10:24 a 10:45 UTC |
| Banco de desenvolvimento | Migrado pelo papel de migração até a 0055, sem superusuário, SHA-384 `66bc33e4...f4a9da6` registrado e igual ao do arquivo ([dev-migrate.log](issue-029/local/dev-migrate.log)); conferido de novo na rodada |

Limites de tentativa do banco de desenvolvimento limpos antes do HTTP (0 linhas) e do navegador (375 linhas) com `DELETE FROM canteiro_auth.rate_limits;` ([rate-limits-http.log](issue-029/local/gates/rate-limits-http.log), [rate-limits-e2e.log](issue-029/local/gates/rate-limits-e2e.log)).

Capturas a 360 e 1280 px da rodada final, abertas e conferidas: [NC aberta pelo teclado](issue-029/local/capturas/quality-nc-aberta-1280.png) ([360](issue-029/local/capturas/quality-nc-aberta-360.png)), [versão antiga com o texto mantido](issue-029/local/capturas/quality-versao-antiga-1280.png) ([360](issue-029/local/capturas/quality-versao-antiga-360.png)), [NC encerrada](issue-029/local/capturas/quality-nc-encerrada-1280.png) ([360](issue-029/local/capturas/quality-nc-encerrada-360.png)), [advertência em rascunho](issue-029/local/capturas/quality-advertencia-rascunho-1280.png) ([360](issue-029/local/capturas/quality-advertencia-rascunho-360.png)), [advertência emitida e entregue](issue-029/local/capturas/quality-advertencia-emitida-1280.png) ([360](issue-029/local/capturas/quality-advertencia-emitida-360.png)) e [fornecedor](issue-029/local/capturas/quality-fornecedor-1280.png) ([360](issue-029/local/capturas/quality-fornecedor-360.png)). Teclado: abrir a NC, encerrar e emitir foram feitos com Tab a partir do título e Enter (asserções do ensaio). A página não rola na horizontal, todo campo tem rótulo e não há ids repetidos (asserções do ensaio). SHA-256 em [SHA256SUMS](issue-029/local/SHA256SUMS), gerado depois do último registro; manifesto em [manifest.txt](issue-029/local/manifest.txt).

## Revisão adversarial própria

- Concorrência: aceite e devolução simultâneos na mesma versão; a NC e a advertência têm versão própria, conferida por todos os comandos e pelo banco.
- Saldo: não se aplica (sem valor financeiro).
- Empresa e obra erradas, troca de ID: cobertas em aplicação, banco e HTTP; o rascunho dependia só do banco para ficar fora do alcance do fornecedor, e a aplicação passou a repetir o filtro (prova P4 desliga as duas camadas).
- Versão antiga: a tela não substitui o formulário em nenhuma recarga; os valores digitados ficam guardados por ação e campo e só são limpos depois de uma gravação aceita.
- Duplicidade: chave de operação, chave de deduplicação da fila, entrega idempotente pela origem e reenvio só depois de falha.
- Comunicação de erro: PDF sem cópia segura e imagem que não pôde ser limpa recebem mensagem com a saída real (nova versão em Documentos); a falha de entrega aparece como "Falha de comunicação" na ficha e no histórico.
- Arquivos: PDF é entregue pela cópia segura (a primeira versão entregava o original; corrigido antes da rodada).

## Limites

- Corrigido na revisão 029, I1: esta versão dizia que o e-mail externo não era enviado; desde a 0056 a advertência leva uma cópia mínima por e-mail (decisão 0027, D16), sem os fatos nem anexos.
- Não há arquivo de relatório da advertência para baixar; a ficha reúne revisões, anexos, resumo, envios e respostas. OP15 cita "relatório"; esta versão não gera documento próprio. Pendente de decisão, proposta para a issue 59 (decisão 0027).
- Corrigido na revisão 029, I7: gestores e destinatário viam os e-mails uns dos outros; desde a 0056 o e-mail aparece só ao administrador com verificação em duas etapas e à própria pessoa, salvo o do destinatário, parte do comprovante (decisão 0027, D22).
- Sem aviso na caixa de pendências ao responsável quando a NC é aberta ou devolvida.
- O envio de arquivo é feito na tela Documentos; a ficha de qualidade só escolhe arquivos já aceitos.
- Não há teste próprio de que o administrador da empresa sem vínculo na obra não vê as NCs; a regra é a mesma conferência de Consultar na obra testada com quem não tem vínculo.
- A integração contínua (PostgreSQL 17.7) não foi executada nesta máquina.
- Não há aprovação comercial nem aceite do responsável pelo produto; as decisões da 0027 estão pendentes de confirmação.

## Correção das revisões 028-fix e 029

Objeto testado: branch `claude/charming-curie-n1nhbt`, base `e7dfabb` (fim da issue 29), com a migração `0056_quality_review.sql` e as mudanças de código desta correção; commit registrado no PR e no relatório da rodada. Revisões: `028-fix` (correção da issue 28) e `029` (issue 29). Cada achado foi conferido no código antes da correção; nenhum foi tratado como falso positivo. Decisões novas na [decisão 0027](../decisoes/0027-qualidade-advertencias.md), D15 a D24, e na [decisão 0026](../decisoes/0026-diario-de-obra.md), D15, todas pendentes de confirmação. Evidências em [issue-029/local/correcao](issue-029/local/correcao/).

| Achado | Confirmado | Correção | Teste | Prova |
|---|---|---|---|---|
| 029 B1: comprovante dependia da fila mutável; revisão anterior podia ser entregue depois da nova | Sim: "Tentar de novo" na tela de comunicações e a API do histórico recolocavam a mensagem na fila, e a ficha lia a situação da fila | Resultado de cada tentativa gravado pelo banco em tabela só de inclusão; a ficha lê esse registro; a tela de comunicações não oferece o reenvio de advertência e diz onde fazer; a API recusa (`quality_retry_elsewhere`); o banco recusa devolver à fila, também ao dono; revisão superada termina como falha "superada" (D15, D17) | `quality_send_proof_is_immutable_and_generic_retry_is_refused`: tela de comunicações sem botão e com a saída; API recusada sem mudança; instrução direta do papel de execução e do dono recusada; registro de resultados não muda nem é apagado; a ficha mantém a falha e o reenvio cria a tentativa 2 com comprovante próprio. `quality_old_revision_is_not_delivered_and_mail_follows_the_notice_once`: a revisão 1 pendente não é entregue depois da emissão da 2, um aviso só | R1, R2, R3 |
| 029 I1: o critério 3 fala em e-mail e só havia aviso interno | Sim | Cópia por e-mail pela fila de e-mail existente, cifrada, guardada até a entrega do aviso, uma por origem, sem fatos nem anexos; descartada sem aviso entregue; situação da cópia na ficha (D16). Caminho escolhido: e-mail implementado, critério 3 atendido com e-mail | Mesmo teste: cópia retida antes da entrega; dois processos de entrega e dois consumidores ao mesmo tempo entregam uma cópia; destinatário certo; texto sem os fatos; marcada como enviada, não volta; segunda cópia da mesma origem recusada (23505); mensagem sem código nem origem recusada (23514). `quality_queue_repetition_does_not_create_new_warning_and_failure_is_visible`: sem aviso entregue, a cópia é descartada. API: `quality_warning_mail_keeps_id_and_carries_no_facts` | R15 |
| 029 I2 e 028-fix I-A: documento do contrato como anexo e imagem com localização pela tela Documentos | Sim | Anexo só da obra (aplicação e banco); pela tela Documentos, imagem para quem não registra nem confere sai sem EXIF e XMP, e a que não pode ser limpa não é entregue (D19; 0026 D15); aviso do diário, guia e limites da ISSUE-028 corrigidos | `documents_serve_images_without_location_to_viewers`: foto com GPS fictício baixada e vista por quem só consulta sem coordenada nem bloco Exif; quem registra recebe o original; auditoria "sem_localizacao"; caso difícil, o PDF do contrato como anexo de rascunho, recusado também por instrução direta. `quality_restricted_supplier_sees_neither_other_work_nor_attachment_out_of_scope`: o PDF do contrato não é oferecido nem aceito | R12, R13 |
| 029 I3: fornecedor via NCs de outro fornecedor na mesma obra | Sim | Quem consulta a obra só como Fornecedor vê só as NCs de que é responsável e as que citam contrato que consulta; aplicação e política restritiva do banco (D18) | `quality_supplier_sees_only_own_or_own_contract_nonconformities`: dois fornecedores na mesma obra, cada um vê só as suas (lista, ficha e banco, inclusive o histórico da NC); quem consulta como Leitor vê todas; com outro papel, o fornecedor passa a ver todas | R7 |
| 029 I4: responsável sem vínculo deixava a NC sem saída | Sim | Troca do responsável com motivo, por quem confere, na NC aberta, com histórico e auditoria; a ficha oferece a troca quando o responsável perdeu o vínculo (D20) | `quality_refusals_have_a_real_exit`: bloqueio com a saída, troca recusada a quem só registra, a quem não tem Registrar execução, com motivo curto e por instrução direta; troca aceita e visível no histórico | R8 |
| 029 I5: quem não envia arquivos não tinha caminho; quem enviou o arquivo da correção podia aceitar; a mesma evidência servia à constatação e à correção | Sim | O responsável escolhe entre os arquivos da obra sem precisar de Anexar documentos e a ficha diz a quem pedir; quem enviou o arquivo da correção não dá o aceite (aplicação e banco); cada arquivo uma vez por NC (D21) | `quality_refusals_have_a_real_exit` e `quality_nc_closes_only_with_current_evidence_and_competent_acceptance` | R9, R10 |
| 029 I6 e M1: limite por NC sem saída | Sim | Até 20 evidências por ciclo e tipo, com a mensagem de que a devolução abre novo ciclo ou que se abra outra NC; o outro tipo continua aceito (D21) | `quality_refusals_have_a_real_exit`: 20 evidências da constatação, bloqueio e recusa com a saída, recusa do banco, evidência da correção aceita | R11 |
| 029 I7: e-mails de gestores e de quem escreveu para todos | Sim | Regra da decisão 0018, R12: e-mail só ao administrador com verificação em duas etapas e à própria pessoa; os demais leem a função; o e-mail do destinatário fica com gestores e o destinatário (D22) | `quality_warning_shows_roles_instead_of_emails` e `quality_refusals_have_a_real_exit`; navegador: outro gestor não lê o e-mail de quem escreveu | R14 |
| 029 M2: queda entre entregar e confirmar gerava falha | Sim | A nova passada confirma a entrega já feita antes de qualquer outra conferência (D24) | `quality_send_proof_is_immutable_and_generic_retry_is_refused`, parte final | R4 |
| 029 M3: provas faltantes | Sim | Três provas novas: deduplicação do critério 3 (R4), escopo do critério 4 (R5) e imutabilidade do comprovante (R6, com R2) | Testes já existentes | R4, R5, R6 |
| 029 M4: resumo ambíguo | Sim | Codificação com prefixo de tamanho, política `C360-QUALIDADE-2` (D23) | `quality_review_functions_and_privileges_are_narrow`: par que colide sem o prefixo dá resumos diferentes; nulo diferente de vazio | R18 |
| 029 M5: uma consulta por advertência | Sim | Uma consulta para todas as revisões visíveis, agrupadas pela advertência | Testes da lista e da ficha | Sem prova (desempenho) |
| 029 M6: falha temporária invisível | Sim | A ficha mostra a falha temporária, o número de tentativas e que o sistema tenta de novo | `quality_send_proof_is_immutable_and_generic_retry_is_refused` | Coberta por R1 e R2 (mesmo registro) |
| 028-fix m-A: mensagem de versão antiga prometia aviso inexistente | Sim | Mensagem própria para os comandos que não são Gravar | `field_diary_company_version_retries_and_concurrency`: Enviar com versão antiga recebe a mensagem própria, sem "Gravado agora" | R16 |
| 028-fix m-B: Enviar com o digitado mantido descartava o formulário | Sim | Primeiro clique avisa e mantém o digitado; o segundo envia o gravado | Navegador `field_diary_works_in_the_browser`, captura `field-diary-envio-sem-gravar` | Comportamento da tela; sem guarda de servidor |
| 028-fix m-C: dados da 0053 | Sim | Conferência prévia de `canteiro-db migrate` com a saída por situação; foto com outra leitura recusada com a saída (nova versão em Documentos) | `diary_duplicates_from_0053_block_the_migration_with_an_exit` (persistência) e `field_diary_company_version_retries_and_concurrency` | R17, R19 |
| 029: relatório para baixar e cópia da notificação ao fornecedor | Não são defeitos de implementação | Registrados como pendências de decisão na 0027, com issue de destino proposta (59 e 58), sem afirmação de atendimento | Não se aplica | Não se aplica |

Limites repetidos no banco: 99 revisões, 20 anexos por revisão, 20 tentativas por revisão, 50 respostas por advertência, 20 evidências por ciclo e tipo, cada arquivo uma vez por NC, motivo da troca de 10 a 1.000 caracteres, até 1.000 resultados por tentativa. A cópia por e-mail não liberada é descartada em 7 dias (fila de e-mail).

### Regras desligadas

Registro completo em [regras-desligadas.log](issue-029/local/correcao/regras-desligadas.log), com os trechos, o SHA-256 original, desligado e restaurado por cópia de cada arquivo e as linhas da falha. Todas as camadas da mesma regra foram desligadas juntas. Uma rodada anterior foi descartada e está explicada no registro.

| ID | Regra desligada (camadas) | Falha na asserção própria |
|---|---|---|
| R1 | Advertência com resultado não volta à fila (tela de comunicações, API do histórico e gatilho `guard_quality_outbox`) | a tela de comunicações ofereceu "Tentar de novo" para a advertência |
| R2 | Resultado de cada tentativa só de inclusão (gatilhos de recusa e privilégio do papel de execução) | a mudança do registro pelo papel de execução passou pelas duas camadas e só parou no índice único do resultado final (23505, no lugar da recusa 42501) |
| R3 | Revisão anterior não é entregue depois de outra (fila e `quality_warning_delivery`) | a revisão 1 não terminou como falha "superada": foi entregue depois da emissão da 2 |
| R4 | Entrega repetida gera um aviso (conferência do aviso já entregue e `ON CONFLICT` da caixa de avisos) | a mensagem cujo aviso foi entregue antes da queda não terminou como entregue (a repetição pela fila não foi reconhecida) |
| R5 | Escopo do critério 4 (`quality_revision_reader` e junção pela advertência na consulta do arquivo) | um arquivo fora do escopo do fornecedor (anexo da obra B, do rascunho ou trocado de advertência) foi entregue a ele |
| R6 | Envio registrado não muda nem é apagado (gatilho e privilégio do papel de execução) | a exclusão do envio passou pelas duas camadas e só parou na chave estrangeira do registro de resultados (23503, no lugar da recusa 42501) |
| R7 | NCs para quem consulta só como Fornecedor (filtro da aplicação e política do banco) | o primeiro fornecedor viu as quatro NCs da obra |
| R8 | Troca do responsável é de quem confere (aplicação e banco) | quem só registra trocou o responsável |
| R9 | Quem enviou o arquivo da correção não dá o aceite (ficha, comando e banco) | a ficha ofereceu o aceite a quem enviou o arquivo |
| R10 | Cada arquivo entra uma vez na NC (aplicação e banco) | a mesma foto entrou de novo como evidência |
| R11 | 20 evidências por ciclo e tipo (ficha, comando e banco) | a ficha ofereceu a 21.ª evidência |
| R12 | Anexo da advertência só da obra (ficha, comando e banco) | o PDF do contrato entrou como anexo |
| R13 | Imagem sem localização para quem só consulta, pela tela Documentos (servidor) | quem só consulta recebeu a coordenada no arquivo |
| R14 | E-mail só ao administrador e à própria pessoa (servidor) | o fornecedor leu o e-mail de quem escreveu a advertência |
| R15 | Cópia por e-mail retida até a entrega do aviso (fila de e-mail) | a cópia saiu antes da entrega do aviso |
| R16 | Conflito de versão com mensagem do comando (servidor) | Enviar recebeu a mensagem de Gravar, com "Gravado agora" |
| R17 | Foto com outra leitura recusada com saída (servidor) | veio a recusa genérica do banco, sem a saída |
| R18 | Prefixo de tamanho no resumo (banco) | o par de campos colidiu |
| R19 | Conferência prévia da migração (processo de migração) | nenhum bloqueio com as fotos repetidas |

### Gates

Registros em [gates](issue-029/local/correcao/gates/), todos depois da última mudança de código, numa só rodada de 14:13 a 15:09 UTC ([horarios.txt](issue-029/local/correcao/gates/horarios.txt); comando no início de cada registro; chaves lidas de arquivo fora do repositório e não registradas). SHA-256 dos 26 arquivos de código alterados no início e no fim da rodada ([codigo-sha256-inicio.txt](issue-029/local/correcao/gates/codigo-sha256-inicio.txt), [codigo-sha256-fim.txt](issue-029/local/correcao/gates/codigo-sha256-fim.txt)), iguais. Duas rodadas anteriores foram interrompidas e descartadas: na primeira, o teste unitário novo do transporte de e-mail falhava porque o provedor fictício respondia sem o identificador da mensagem (corrigido no próprio teste); na segunda, o ensaio de qualidade no navegador ainda usava a mesma evidência duas vezes e um documento do contrato como anexo, o que as regras novas recusam (corrigido no ensaio). As provas de regra desligada rodaram antes dessas correções, com o mesmo código da aplicação, da persistência e da migração; os dois arquivos alterados depois (`crates/api/src/auth.rs`, só o módulo de teste, e `tools/e2e/tests/quotations/quality.rs`) não são tocados por nenhuma prova.

| Gate | Resultado |
|---|---|
| `cargo fmt --all` | rc=0, nenhum arquivo mudou |
| `cargo xtask check` | rc=0; repetido depois da última mudança da documentação ([xtask-check-docs.log](issue-029/local/correcao/gates/xtask-check-docs.log)) |
| Clippy SSR (`--workspace --all-targets -D warnings`) | rc=0 |
| Clippy WASM (`hydrate`, `wasm32-unknown-unknown`) | rc=0 |
| Testes nativos `cargo test --locked --workspace` | 481 passaram, 0 falharam, 339 ignorados (dependem de banco ou navegador), em 66 resultados; novo: `quality_warning_mail_keeps_id_and_carries_no_facts` |
| Persistência com PostgreSQL (`--ignored`) | 110 passaram, 0 falharam (2 novos; lista de versões até a 56) |
| Aplicação com PostgreSQL (`--ignored --test-threads=1`) | 172 passaram, 0 falharam (6 novos), 14:16 a 14:42 UTC |
| HTTP (`canteiro-api --test auth`, banco de desenvolvimento) | 25 passaram, 0 falharam |
| `cargo xtask build` e `cargo xtask budget` | rc=0; WASM 1.026.073 de 1.048.576 B (Brotli), JS 9.290 B, CSS 18.027 B. O limite não foi alterado (antes desta correção, 1.024.307 B; acréscimo de 1.766 B; folga de 22.503 B) |
| Verificador de cálculo retirado de `target/site` antes do orçamento e regenerado depois | rc=0 (o diretório não existia antes do orçamento, porque a construção recria `target/site`; regenerado depois) |
| Navegador, todos os arquivos numa rodada, sem filtro (`--no-fail-fast -- --ignored --nocapture`) | 31 passaram, 0 falharam, em 18 arquivos (20 resultados), 14:50 a 15:09 UTC |
| Banco de desenvolvimento | 0056 aplicada pelo papel de migração, sem superusuário, na rodada descartada das 13:25 UTC ([dev-migrate.log](issue-029/local/correcao/dev-migrate.log)); conferida de novo nesta rodada ([gates/dev-migrate.log](issue-029/local/correcao/gates/dev-migrate.log)); SHA-384 registrado `b0063a50...355c4a1a`, igual ao do arquivo |

Limites de tentativa do banco de desenvolvimento limpos antes do HTTP (375 linhas) e do navegador (106 linhas) com `DELETE FROM canteiro_auth.rate_limits;` ([rate-limits-http.log](issue-029/local/correcao/gates/rate-limits-http.log), [rate-limits-e2e.log](issue-029/local/correcao/gates/rate-limits-e2e.log)).

Capturas a 360 e 1280 px da rodada final em [capturas](issue-029/local/correcao/capturas/), abertas e conferidas: [advertência emitida](issue-029/local/correcao/capturas/quality-advertencia-emitida-1280.png) ([360](issue-029/local/correcao/capturas/quality-advertencia-emitida-360.png)), com "Escrita por gestor do contrato", o próprio e-mail só como "você" e "Cópia por e-mail na fila de envio"; [fornecedor](issue-029/local/correcao/capturas/quality-fornecedor-1280.png) ([360](issue-029/local/correcao/capturas/quality-fornecedor-360.png)), com quem escreveu e emitiu como função e anexo da obra; [envio com alteração não gravada](issue-029/local/correcao/capturas/field-diary-envio-sem-gravar-1280.png) ([360](issue-029/local/correcao/capturas/field-diary-envio-sem-gravar-360.png)), com o aviso e o texto digitado mantido; as demais telas de qualidade da mesma rodada estão na mesma pasta. SHA-256 em [SHA256SUMS](issue-029/local/correcao/SHA256SUMS), gerado depois do último registro; manifesto em [manifest.txt](issue-029/local/correcao/manifest.txt).

### Limites e pendências desta correção

- Decisões D15 a D24 da 0027 e D15 da 0026 pendentes de confirmação do responsável pelo produto.
- Pendências de decisão, sem afirmação de atendimento: relatório da advertência para baixar (proposta: issue 59) e cópia do conteúdo da comunicação para o fornecedor guardar (proposta: issue 58).
- O e-mail é uma cópia mínima e foi testado com o transporte de teste e a fila real; o envio pelo provedor externo não foi exercitado nesta máquina.
- M5 é desempenho e m-B é comportamento da tela; não há prova de regra desligada para eles.
- Revisões confirmadas sob a 0053 com a mesma imagem duas vezes não têm saída dentro do sistema; a conferência prévia diz isso e remete à decisão do responsável pelo produto.
- A integração contínua (PostgreSQL 17.7) não foi executada nesta máquina; os testes rodaram com PostgreSQL 16.15 local.
- Não há aprovação comercial nem aceite do responsável pelo produto.
