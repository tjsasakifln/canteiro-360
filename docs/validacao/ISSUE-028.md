# Validação da issue #28

## Objeto

Diário de obra, fotos e registros de campo: uma folha por obra e dia, só em obra com contrato Em andamento e entre o início autorizado e hoje; revisões numeradas (Rascunho, Em conferência, Confirmada) com tempo, terreno, equipes, serviços do contrato, impedimentos, responsáveis e observações; confirmação por quem confere e não escreveu; revisão confirmada definitiva, corrigida só por nova revisão com motivo que preserva a anterior; fotos da categoria Fotografia da própria obra pelo fluxo de documentos, com legenda, local, hora, serviço e coordenada lida pelo servidor do próprio arquivo, com a origem registrada; consulta "como estava em" e relatório da revisão confirmada. Escolhas do produto na decisão [0026](../decisoes/0026-diario-de-obra.md), pendentes de confirmação, com a opção mais restritiva; origem em OP16 (Adaptada, [regras de operação](../regras/operacao.md), fonte SIC-028 p.2); guia do módulo em [diario-obra.md](../diario-obra.md).

Testado: ramo `claude/charming-curie-n1nhbt` a partir do commit base `6e24aac` ([gates/base-commit.txt](issue-028/local/gates/base-commit.txt)), com as alterações desta issue ainda não integradas; o commit da entrega é o que contém este arquivo. PostgreSQL local 16.15 (a integração contínua usa 17.7 e não foi executada nesta máquina). Bancos de teste descartáveis por teste e o banco de desenvolvimento local. Dados fictícios em todos os testes; as imagens são geradas no próprio teste, com ponto de exemplo em alto-mar.

Entregas:

- Migração `0053_field_diaries.sql`: sete tabelas (`field_diaries`, `field_diary_revisions`, equipes, serviços, impedimentos, responsáveis e fotos) com restrições dos limites do domínio, índices únicos (folha por obra e dia, revisão aberta, serviço e documento por revisão), gatilhos `guard_field_diary`, `check_field_diary_revision` (adiado), `guard_field_diary_revision` e `guard_field_diary_content`, isolamento por empresa forçado, política de leitura só com Consultar na obra, bloqueio de esvaziamento e funções de leitura `field_diary_start` e `field_diary_services`. Permissões do papel de execução em `crates/persistence/src/migration.rs`; lista de versões até a 53 em `database_tests.rs`.
- Domínio `crates/domain/src/field_diary.rs`: limites, validações, estados, rótulos e a leitura da coordenada do arquivo (EXIF do JPEG e bloco eXIf do PNG, em decimal exato com 7 casas; sem coordenada, coordenada ilegível ou ponto 0,0, nada é preenchido), com gerador de arquivos fictícios para testes.
- Persistência `crates/persistence/src/field_diaries.rs`; serviço `crates/application/src/auth/organizations/field_diaries.rs` (consulta, consulta temporal, comandos, relatório, idempotência e auditoria); nove ações novas no histórico (`history.rs`) com rótulo, campos, papel de revisão e máscara do motivo; contratos `crates/contracts/src/field_diary.rs`; rotas `GET /api/diario-obra/contexto`, `GET /api/diario-obra/relatorio` e `POST /api/diario-obra/comando` (CSRF, origem, chave de operação, limite de 64 KiB) em `crates/api/src/field_diary.rs`.
- Tela `/diario-obra` (`crates/web/src/field_diary.rs`, Leptos com SSR e hidratação), item "Diário de obra" na navegação, estilos em `style/field-diary.css`; o envio de foto reaproveita o fluxo de documentos (abertura, transferência com progresso, inspeção) e anexa pelo envio aceito da própria pessoa.
- Documentação: guia [diario-obra.md](../diario-obra.md), decisão 0026, [alçadas](../permissoes-alcadas.md), [modelo de dados](../modelo-dados.md), [persistência](../persistencia.md) e [desenvolvimento](../desenvolvimento.md).

## Critérios de aceite

| Critério | Verificação |
|---|---|
| Foto sem geolocalização não recebe coordenada falsa | Domínio: JPEG e PNG sem localização, bloco ilegível, referência inválida e ponto 0,0 dão `Absent` ou `Unreadable`, nunca coordenada. Aplicação `field_diary_records_photos_confirms_and_revises`: a foto sem localização fica "Sem coordenada no arquivo", com latitude e longitude nulas no banco; a com localização fica "arquivo" com -30.2584722, -40.5042361. O pedido não tem campo de coordenada (HTTP: campo `latitude` recusado com 400). Banco: coordenada com origem "ausente", ponto 0,0 e coordenada diferente para a mesma versão do arquivo recusados. Navegador: as duas fotos, com e sem localização, mostram exatamente isso. Prova R2. |
| Registro confirmado só muda por revisão, mantendo conteúdo anterior | Aplicação: depois da confirmação, gravar, anexar e enviar são recusados (`field_diary_state`); nova revisão exige motivo; a revisão 2 começa com o conteúdo copiado; a revisão 1 continua com o conteúdo, as fotos e o relatório (mesmo SHA-256 antes e depois da revisão 2); a consulta "como estava em" um instante entre as confirmações mostra a revisão 1. Banco, como papel de execução: UPDATE do conteúdo da revisão confirmada e volta ao rascunho recusados ("definitiva"); DELETE de equipes e fotos da revisão confirmada recusados ("só em rascunho"); DELETE de revisão e de folha sem privilégio. Navegador: nova revisão com motivo e consulta da revisão 1 confirmada. Provas R6, R7. |
| Fotos de outra obra não são associadas por trocar ID | Aplicação: documento de outra obra, de outra categoria e inexistente recebem a mesma resposta (`field_diary_photo_unavailable`); envio inexistente ou os dois identificadores juntos, a mesma resposta. Banco, pelo papel de execução: inserção direta da foto de outra obra recusada ("Fotografia desta obra"); foto em nome de outra pessoa, por quem não é autor ou sem Registrar execução, recusada. HTTP: obra de outra empresa e obra inexistente com a mesma resposta 404. Prova R1. |
| Salvar novamente após timeout não duplica diário ou anexo | Aplicação `field_diary_company_version_retries_and_concurrency`: a mesma chave com o mesmo pedido devolve a resposta registrada (`replayed`) e há uma folha; a mesma chave com outro pedido é recusada (`operation_key_reused`); duas criações simultâneas do mesmo dia com chaves diferentes geram uma folha; duas transações com a mesma chave devolvem o mesmo resultado; a mesma foto com a mesma chave entra uma vez; duas anexações simultâneas da mesma foto, uma passa. Banco: índice único da folha por dia (23505) e da foto por revisão. A tela guarda a chave do pedido e a reutiliza na repetição do mesmo pedido. |

Experiência exigida: tela a partir de 360 px, barra fixa com obra, dia, revisão e situação que continua na tela ao rolar até o fim (asserção do ensaio), envio de foto com barra de progresso (observada no ensaio) e recusa que mantém o que foi digitado (equipe com quantidade 0: mensagem com o motivo e os campos, a observação e o responsável continuam como estavam).

## Testes negativos exigidos

| Cenário | Onde |
|---|---|
| Empresa errada e pessoa sem vínculo | Aplicação: obra de outra empresa e obra inexistente recebem `field_diary_unavailable`; contexto de outra empresa, `context_changed`; quem não tem Consultar na obra não vê o diário nem o relatório (a mesma conferência de Consultar na própria obra vale para o administrador da empresa sem vínculo na obra, sem teste próprio do administrador; ver limites). Banco: outra empresa não lê a folha e não cria folha na obra; quem não consulta a obra não lê folhas nem fotos e as funções de leitura não devolvem nada. HTTP: anônimo 401, sem CSRF 403, sem chave 400, campo desconhecido 400, envio acima de 64 KiB 413, outra empresa com a mesma resposta de inexistente. Prova R8. |
| Sem permissão e segregação | Aplicação: quem só consulta não registra (`field_diary_record_denied`); quem registra não confirma sem Conferir medição (`field_diary_review_denied`); quem escreveu, abriu ou enviou não confirma (`field_diary_segregation`). Banco: confirmação por autor recusada ("não a confirma"), sem Conferir medição recusada, envio sem Registrar execução recusado. Prova R3. |
| Versão antiga | Aplicação: todo comando com versão antiga da folha recebe `version_conflict`. Banco: mudança sem avanço de versão recusada. **Afirmação corrigida (revisão 028, B1):** a versão original dizia "com o texto digitado mantido na tela", mas a tela recarregava a folha e substituía o formulário; a correção está na seção "Correção das revisões 027-fix e 028". |
| Datas | Aplicação e banco: dia no futuro e dia antes do início autorizado recusados; obra sem contrato Em andamento recusada com a saída real (a ordem de início). Prova R4. |
| Integridade da folha | Banco: folha sem a revisão do seu último número na mesma transação recusada ao fim da transação. Prova R5. |
| Arquivo adulterado | Aplicação: arquivo guardado com outro conteúdo não é anexado (`document_integrity`). **Afirmação corrigida (revisão 028, I1):** a versão original dizia "o fato vai ao histórico", mas o registro era desfeito com o anexo; a correção está na seção "Correção das revisões 027-fix e 028". |
| Conteúdo inválido | Domínio e aplicação: equipe sem função ou com quantidade fora de 1 a 999, serviço repetido ou que não é item com preço de contrato Em andamento da obra, responsável sem vínculo na obra, impedimento curto, motivo curto e observação com caractere de controle recusados; envio sem equipe ou impedimento e sem responsável recusado. Banco repete os limites. |
| Dados pessoais | Quem só consulta vê funções no lugar de e-mails na trilha, no resumo e no relatório, e não recebe a lista de pessoas da obra; o relatório não traz coordenadas nem imagens. |
| Comunicação de erro | Mensagens com o motivo e a saída real, terminando em "Nada foi gravado." quando nada mudou; os testes conferem o código e trecho da mensagem, e que ela não traz nome interno nem travessão. |
| Contratos privados | Nenhuma obrigação de contratação pública. |

## Regras desligadas

Cada regra foi desligada sozinha na migração (aplicada ao banco de teste descartável); o teste rodou e falhou, e o arquivo foi restaurado por cópia. Registro com o trecho, o SHA-256 do arquivo original, desligado e restaurado, a linha da falha e o SHA-256 dos testes e do código em [regras-desligadas.log](issue-028/local/regras-desligadas.log). Duas rodadas anteriores foram descartadas e estão explicadas no registro (na primeira, R2 falhava pelo índice único, e o teste foi corrigido).

| ID | Regra desligada | Falha |
|---|---|---|
| R1 | Foto de outra obra (`guard_field_diary_content`) | inserção direta aceita ("o banco devia recusar") |
| R2 | Coordenada da mesma versão não muda entre revisões | inserção em outra folha com outra coordenada aceita |
| R3 | Quem escreveu, abriu ou enviou não confirma (`guard_field_diary_revision`) | a restrição da tabela (confirmador fora da lista de autores) ainda recusou, com outra mensagem; o teste falhou na asserção da mensagem da regra ("não a confirma"). A segregação tem duas camadas no banco |
| R4 | Data entre o início autorizado e hoje (`guard_field_diary`) | folha no futuro aceita |
| R5 | Folha com a revisão do último número (`check_field_diary_revision`) | folha sem revisão aceita |
| R6 | Conteúdo só em rascunho (`guard_field_diary_content`) | equipe incluída em revisão em conferência aceita |
| R7 | Revisão confirmada é definitiva (`guard_field_diary_revision`) | a regra "o conteúdo da revisão muda só em rascunho" ainda recusou, com outra mensagem; o teste falhou na asserção da mensagem da regra ("definitiva"). A revisão confirmada tem duas camadas no banco |
| R8 | Leitura só com Consultar na obra (política de `field_diaries`) | quem não consulta a obra leu a folha (1 no lugar de 0) |

## Gates

Registros em [gates](issue-028/local/gates/), todos depois da última mudança de código (horários em [horarios.txt](issue-028/local/gates/horarios.txt); comandos no início de cada registro; chaves lidas de arquivo fora do repositório e não registradas). SHA-256 dos arquivos de código desta issue no início e no fim da rodada em [codigo-sha256-inicio.txt](issue-028/local/codigo-sha256-inicio.txt) e [codigo-sha256-fim.txt](issue-028/local/codigo-sha256-fim.txt), iguais. As provas de regra desligada rodaram antes da rodada, com o mesmo código.

| Gate | Resultado |
|---|---|
| `cargo fmt --all` | rc=0, nenhum arquivo mudou |
| `cargo xtask check` | rc=0 (72 issues, 192 regras; política sem lógica JS/TS própria nem credenciais); repetido depois da última mudança da documentação |
| Clippy SSR (`--workspace --all-targets -D warnings`) | rc=0 |
| Clippy WASM (`hydrate`, `wasm32-unknown-unknown`) | rc=0 |
| Testes nativos `cargo test --locked --workspace` | 469 passaram, 0 falharam, 321 ignorados (dependem de banco ou navegador); 4 do domínio desta issue |
| Persistência com PostgreSQL (`--ignored`) | 108 passaram, 0 falharam (1 desta issue, mais a lista de versões até a 53) |
| Aplicação com PostgreSQL (`--ignored --test-threads=1`) | 158 passaram, 0 falharam (3 desta issue), 04:50 a 05:12 UTC |
| HTTP (`canteiro-api --test auth`, banco de desenvolvimento) | 24 passaram, 0 falharam (1 desta issue) |
| `cargo xtask build` e `cargo xtask budget` | rc=0; WASM 1.047.486 de 1.048.576 B (Brotli), JS 9.276 B, CSS 17.459 B. O limite não foi alterado (antes desta issue, 1.022.899 B; acréscimo de 24.587 B; folga de 1.090 B) |
| Verificador de cálculo retirado de `target/site` antes do orçamento e regenerado depois | rc=0 (o diretório não existia antes do orçamento; regenerado depois) |
| Navegador, todos os arquivos numa rodada, sem filtro (`--no-fail-fast -- --ignored --nocapture`) | 30 passaram, 0 falharam, em 18 arquivos (1 desta issue; o ensaio da ordem de início, refeito para reaproveitar a preparação, também passou), 05:26 a 05:43 UTC. Limites de tentativa do banco de desenvolvimento limpos antes do HTTP (22 linhas) e do navegador (353 linhas) ([rate-limits-http.log](issue-028/local/gates/rate-limits-http.log), [rate-limits-e2e.log](issue-028/local/gates/rate-limits-e2e.log)) |
| Banco de desenvolvimento | Migrado pelo papel de migração até a 0053, sem superusuário, SHA-384 `18f22f3b...f25f41c3` registrado e igual ao do arquivo ([dev-migrate.log](issue-028/local/dev-migrate.log)) |

SHA-256 dos registros, das capturas e do registro das provas em [SHA256SUMS](issue-028/local/SHA256SUMS), gerado depois do último registro; manifesto em [manifest.txt](issue-028/local/manifest.txt).

Capturas a 360 e 1280 px, abertas e conferidas: [rascunho com fotos](issue-028/local/capturas/field-diary-rascunho-1280.png) ([360](issue-028/local/capturas/field-diary-rascunho-360.png)), [revisão confirmada para quem confere](issue-028/local/capturas/field-diary-confirmada-1280.png) ([360](issue-028/local/capturas/field-diary-confirmada-360.png)), [revisão 1 consultada durante a revisão 2](issue-028/local/capturas/field-diary-revisao-anterior-1280.png) ([360](issue-028/local/capturas/field-diary-revisao-anterior-360.png)) e [consulta sem formulários](issue-028/local/capturas/field-diary-consulta-1280.png) ([360](issue-028/local/capturas/field-diary-consulta-360.png)). A página não rola na horizontal, todo campo tem rótulo e não há ids repetidos (asserções do ensaio).

## Revisão adversarial própria

Feita antes da rodada final, com as correções incluídas na entrega:

- Concorrência e duplicidade: criação simultânea do mesmo dia, mesma chave em duas transações e anexação simultânea da mesma foto cobertas por teste; a única ficha de concorrência é a versão da folha, conferida por todos os comandos.
- Empresa e obra erradas: a foto recém-enviada não aceitava ligação pela tela porque o envio de documento novo não guarda o documento no próprio envio; a correção passou a anexar pelo envio aceito **da própria pessoa** nesta empresa, resolvido no servidor, e o banco continua conferindo obra, categoria, tipo e resumo.
- Dados pessoais: quem só consulta recebia o e-mail dos responsáveis no resumo e a lista de pessoas da obra; corrigido (função no lugar do e-mail e lista só para quem registra), com teste.
- Comunicação: quem confere via o aviso de quem só consulta; passou a ler que confere e o que mais exige outro ato. O estado intermediário passou a se chamar "Em conferência", como os botões e as mensagens.
- Orçamento WASM: a tela levou o pacote de 1.022.899 para 1.047.486 B (limite 1.048.576 B, não alterado). Numa etapa o pacote passou do limite em 172 B; o botão de imprimir (a impressão continua pelo navegador, com estilo que esconde formulários e navegação) e um texto montado no navegador foram retirados. Folga final: 1.090 B; a próxima tela precisa reduzir código antes de crescer.

## Limites

- Versão de divulgação da imagem sem metadados não é gerada; o original fica nos documentos da obra e o relatório não traz imagens nem coordenadas. Corrigido na revisão 028-fix, I-A: o original era entregue pela tela Documentos a quem só consulta a obra, com a localização; desde a correção da issue 29 sai sem os dados de localização para quem não registra nem confere.
- Dados gravados sob a 0053 (revisão 028-fix, m-C): a mesma imagem duas vezes na mesma revisão impede a 0054; desde a correção da issue 29, `canteiro-db migrate` confere isso antes e para com a explicação, sem alterar nada. Foto gravada como sem coordenada com dados de localização não lidos recebe recusa própria com a saída ao ser anexada de novo.
- Sem aviso na caixa de pendências quando a revisão vai à conferência.
- A leitura do arquivo para a coordenada acontece dentro da transação do anexo.
- ~~Na tela, quem consulta a obra vê a coordenada lida do arquivo.~~ Substituído pela revisão 028, I3: a coordenada aparece só para quem registra ou confere (decisão 0026, D15).
- Sem miniaturas das fotos na tela do diário (o download continua na tela de documentos).
- ~~Anexação pelo envio aceito tem teste negativo na aplicação (envio inexistente) e positivo só no navegador; não há teste automatizado com envio aceito de outra pessoa.~~ Resolvido pela revisão 028, I4: há testes da aplicação com envio aceito de outra pessoa, de outra obra, em quarentena e rejeitado, e o controle positivo.
- Não há teste próprio de que o administrador da empresa sem vínculo na obra não vê o diário; a regra é a mesma conferência de Consultar na obra testada com quem não tem vínculo.
- A integração contínua (PostgreSQL 17.7) não foi executada nesta máquina.
- Não há aprovação comercial nem aceite do responsável pelo produto; as decisões da 0026 estão pendentes de confirmação.

## Correção das revisões 027-fix e 028

Objeto testado: base `f2a02f9` (branch `claude/charming-curie-n1nhbt`) com as alterações desta correção, migração nova `0054_diary_photos_and_start_order_dates.sql` (nenhuma migração anterior editada). Revisões corrigidas: a da issue 28 (B1, I1 a I4, M1 a M5) e a da correção da issue 27 (I-1, m1 a m3). Evidências em [issue-028/local/correcao](issue-028/local/correcao/). As seções acima ficam como estavam, com as afirmações falsas marcadas e corrigidas no lugar.

### Achados e correções

| Achado | Confirmado no código? | Correção | Teste (código ou texto conferido) | Prova |
|---|---|---|---|---|
| 028 B1: versão antiga apagava o que foi digitado | Sim: a recarga depois de `version_conflict` substituía o formulário pela nova versão | Com a revisão ainda em rascunho, a tela mantém o formulário digitado e mostra à parte o aviso "Gravado agora na folha" com o resumo gravado por outra pessoa; gravar de novo substitui. Mensagem do servidor diz exatamente isso para Gravar; corrigido na revisão 028-fix, m-A: para Enviar, Confirmar, Devolver, Nova revisão, Anexar e Retirar a mensagem própria diz que a tela mostra a situação atual da folha, sem prometer o aviso, que só aparece a quem grava; e (m-B) Enviar com o formulário diferente do gravado avisa e mantém o digitado no primeiro clique, em vez de enviar o gravado e descartar o formulário sem aviso | Navegador, duas sessões (outra pessoa com Registrar execução grava pela própria sessão enquanto a tela está aberta): recusa com "alterada por outra pessoa", "Nada foi gravado" e "Gravado agora na folha"; observação e equipe digitadas mantidas; aviso visível; resumo com o texto da outra sessão; nova gravação aceita, aviso escondido e resumo com o texto digitado. Aplicação: texto de `version_conflict` | Comportamento da tela, sem guarda de servidor; coberto pelo ensaio |
| 028 I1: falha de integridade sumia do histórico | Sim: o registro era feito na transação desfeita | O fato `document_integrity_failed` é gravado em transação própria, confirmada antes da resposta; a mensagem acrescenta "Nada foi gravado no diário." | Aplicação: uma linha `document_integrity_failed` do documento adulterado e nenhuma foto | F6 |
| 028 I2: mesma imagem por outro documento | Sim: único só por documento | Índice único por empresa, revisão e resumo SHA-256 (`field_diary_photos_content`) e conferência na aplicação com `field_diary_photo_same_content` | Aplicação: reenvio da mesma imagem como outro documento; banco: inserção direta recusada pelo índice | F1, F2 |
| 028 I3: coordenada para quem só consulta | Sim | Coordenada só para quem registra ou confere (tela, API e página do servidor usam a mesma resposta). Corrigido na revisão 028-fix, I-A: esta linha afirmava uma restrição que o sistema não garantia, porque a tela Documentos entregava o original da fotografia, com a localização, a quem só consulta; desde a correção da issue 29 a imagem sai sem os dados de localização para quem não registra nem confere (decisão 0027, D19; teste `documents_serve_images_without_location_to_viewers`; prova R13 em [regras-desligadas.log](issue-029/local/correcao/regras-desligadas.log)); decisão 0026, D15, pendente; versão de divulgação sem metadados registrada como decisão pendente, proposta para a issue 58, sem alterar a especificação dela | Aplicação: quem confere vê a coordenada; quem só consulta lê "Coordenada visível só para quem registra ou confere o diário desta obra" em todas as fotos | F5 |
| 028 I4: faltavam testes negativos do envio aceito | Código correto; testes ausentes | Quatro testes e o controle positivo | Aplicação: envio aceito de outra pessoa, envio aceito de outra obra, envio em quarentena e envio rejeitado recebem `field_diary_photo_unavailable`; envio aceito da própria pessoa anexa | Regra já existente, sem mudança |
| 028 M1: localização não lida virava "sem coordenada" | Sim | Origem própria `unreadable`, "Coordenada não lida do arquivo", na aplicação, no histórico e no banco | Domínio: JPEG com localização só em XMP; aplicação: rótulo, origem gravada `unreadable:-` e auditoria; banco: origem não lida com coordenada e origem desconhecida recusadas | F3, F4 |
| 028 M2: R3 e R7 provavam só a mensagem | Sim | R3: prova nova com as duas camadas desligadas juntas (regra da guarda e restrição da tabela): a confirmação pelo autor passa a ser aceita. R7: a regra própria existe para a mensagem; a garantia também vem da recusa de conteúdo fora do rascunho e da recusa final de transição não prevista (que, desligada, ainda devolve linha nula e não grava) | Teste existente da segregação | F7 |
| 028 M3: mensagem citava o banco | Sim | "A mudança do diário não foi aceita porque a situação, o vínculo ou o conteúdo mudou agora. Atualize a tela e confira. Nada foi gravado." | Teste unitário do texto | Texto |
| 028 M4: soma sem verificação no leitor PNG | Sim (só em 32 bits) | `checked_add` nos dois termos | Domínio: tamanho de bloco que estoura não causa pânico | Sem guarda nova |
| 028 M5: envio sem abertura ficava em "Enviando a foto." | Sim | A tela mostra a recusa "O envio da foto não foi aberto..." com legenda e local mantidos e a saída de escolher a foto e enviar de novo | Teste da tela (texto e código `document_upload_not_open`) | Comportamento da tela |
| 027-fix I-1: prazo que não cabe mais na vigência | Sim | Quando o último registro de situação mais o prazo passa do fim da vigência: ficha (`prepare_blocker`), preparação e autorização com `contract_start_no_room` e o banco recusam com a mensagem de que a ampliação depende de aditivo, que ainda não existe; a ficha da ordem viva diz que descartar e preparar outra não resolve; alternativa de início retroativo pendente em O18 | Aplicação: vigência justa (10 dias, de D-20 a D-10), pendência aberta no início e encerrada em D-15 depois do início da ficha; ficha, autorização, preparação (dois inícios) e banco (inserção e autorização diretas) com o texto; nenhum item "O contrato mudou" | C1, C2, C4 a C7 |
| 027-fix m1: evento corrigido contava pela data original | Sim | Função `contract_last_status_on` (dono, fora do PUBLIC e do papel de execução) e a aplicação usam a correção mais recente de cada evento normal | Aplicação: correção do encerramento para data anterior libera a preparação (aplicação e banco) | C3, C8 |
| 027-fix m2: textos da segregação | Sim | Bloqueio: "Você preparou esta ordem, gere ou geriu este contrato, ou tem ligação por delegação com quem preparou ou gere."; preparação: "... a uma pessoa que nunca teve Gerir contrato neste contrato e não tem ligação por delegação com quem preparou a ordem ou gere o contrato." O item opcional em `pending_of` para "ninguém pode autorizar" depois da preparação **não foi feito** | Aplicação (delegado vê "gere ou geriu") e teste unitário dos dois textos | Texto |
| 027-fix m3: saída do I1 não percorrida na ordem | Sim | Teste reordenado | Aplicação: pendência encerrada com a ordem viva, item "O contrato mudou depois da preparação", `contract_start_changed`, descarte e nova preparação aceita | Teste |

### Provas de regra desligada

Cada regra nova ou alterada foi desligada sozinha (F7 desliga as duas camadas juntas), o teste rodou contra o banco de teste descartável e falhou na asserção da própria regra, e o arquivo foi restaurado por cópia com SHA-256 conferido. Registro completo, com trechos, SHA-256 original, desligado e restaurado e SHA-256 dos testes, em [regras-desligadas.log](issue-028/local/correcao/regras-desligadas.log).

| ID | Regra desligada | Falha |
|---|---|---|
| C1 | Banco: preparação sem início possível na vigência | o banco recusou com outra mensagem (último registro); falhou no texto da regra |
| C2 | Banco: autorização sem início possível na vigência | o banco recusou com "O contrato mudou"; falhou no texto "preparar outra não resolve" |
| C3 | Banco: correção mais recente no último registro | a preparação depois da correção foi recusada pelo banco |
| C4 | Servidor: preparação com `contract_start_no_room` | veio `contract_start_after_events` |
| C5 | Servidor: autorização com `contract_start_no_room` | veio `contract_start_changed` |
| C6 | Servidor: ficha da preparação | a ficha passou a oferecer a preparação |
| C7 | Servidor: pendência da ordem viva | apareceu "O contrato mudou", saída que não resolve |
| C8 | Servidor: correção mais recente no último registro | a ficha continuou sem preparação depois da correção |
| F1 | Banco: índice único pelo resumo | inserção direta da mesma imagem aceita |
| F2 | Servidor: mesma imagem por outro documento | veio `field_diary_photo_exists` |
| F3 | Banco: origens da coordenada | origem desconhecida aceita |
| F4 | Domínio: localização não lida | XMP lido como `Absent` |
| F5 | Servidor: coordenada só para quem registra ou confere | quem só consulta viu a coordenada |
| F6 | Servidor: integridade no histórico em transação própria | nenhum registro `document_integrity_failed` |
| F7 | Banco: segregação da confirmação, guarda e restrição da tabela juntas | confirmação pelo autor aceita |

### Orçamento WASM

O pacote estava a 1.090 B do limite. A maior parte da seção de dados vinha da base completa de fusos (`chrono-tz`), usada só para o horário de Brasília. Ela foi trocada por `crates/web/src/brasilia.rs`, com as 91 transições de America/Sao_Paulo; um teste nativo compara a função com a base completa (que continua como dependência só de teste) a cada 15 minutos nas 12 horas antes e depois de cada mudança e em instantes espalhados de 1900 a 2100 (passo de cerca de 37 dias), nos dois sentidos (instante para hora local e hora local para instante). Seção de dados de 1.312.005 para 445.205 B. O limite não mudou e nenhuma funcionalidade foi retirada; o botão Imprimir voltou à folha (conferido no ensaio). Antes: 1.047.486 B; depois da troca, só com ela: 1.009.993 B; final, com as telas desta correção e o botão Imprimir: 1.010.438 B (folga de 38.138 B; recuperados 37.048 B em relação ao início). JS 9.291 B, CSS 17.459 B.

### Gates

Registros em [gates](issue-028/local/correcao/gates/), todos depois da última mudança de código, numa só rodada de 06:56:30 a 07:57:15 UTC ([horarios.txt](issue-028/local/correcao/gates/horarios.txt); comando no início de cada registro; chaves lidas de arquivo fora do repositório e não registradas). SHA-256 dos 19 arquivos de código alterados no início e no fim da rodada ([codigo-sha256-inicio.txt](issue-028/local/correcao/gates/codigo-sha256-inicio.txt), [codigo-sha256-fim.txt](issue-028/local/correcao/gates/codigo-sha256-fim.txt)), iguais. As provas de regra desligada rodaram antes da rodada, com o mesmo código.

| Gate | Resultado |
|---|---|
| `cargo fmt --all` | rc=0, nenhum arquivo mudou |
| `cargo xtask check` | rc=0; repetido depois da última mudança da documentação ([xtask-check-docs.log](issue-028/local/correcao/gates/xtask-check-docs.log)) |
| Clippy SSR (`--workspace --all-targets -D warnings`) | rc=0 |
| Clippy WASM (`hydrate`, `wasm32-unknown-unknown`) | rc=0 |
| Testes nativos `cargo test --locked --workspace` | 474 passaram, 0 falharam, 322 ignorados (dependem de banco ou navegador), em 66 resultados |
| Persistência com PostgreSQL (`--ignored`) | 108 passaram, 0 falharam (lista de versões até a 54; função nova fora do PUBLIC e do papel de execução) |
| Aplicação com PostgreSQL (`--ignored --test-threads=1`) | 159 passaram, 0 falharam (1 novo: `start_order_term_that_no_longer_fits_and_corrected_dates`) |
| HTTP (`canteiro-api --test auth`, banco de desenvolvimento) | 24 passaram, 0 falharam |
| `cargo xtask build` e `cargo xtask budget` | rc=0; WASM 1.010.438 de 1.048.576 B (Brotli), JS 9.291 B, CSS 17.459 B; limite não alterado |
| Verificador de cálculo retirado de `target/site` antes do orçamento e regenerado depois | rc=0 (o diretório não existia antes do orçamento; regenerado depois) |
| Navegador, todos os arquivos numa rodada, sem filtro (`--no-fail-fast -- --ignored --nocapture`) | 30 passaram, 0 falharam, em 18 arquivos (20 resultados). Limites de tentativa do banco de desenvolvimento limpos antes do HTTP (1.254 linhas) e do navegador (353 linhas) ([rate-limits-http.log](issue-028/local/correcao/gates/rate-limits-http.log), [rate-limits-e2e.log](issue-028/local/correcao/gates/rate-limits-e2e.log)) |
| Banco de desenvolvimento | Migrado pelo papel de migração até a 0054, sem superusuário, SHA-384 `a0454350...f84f5883` registrado e igual ao do arquivo ([dev-migrate.log](issue-028/local/correcao/dev-migrate.log)) |

Capturas a 360 e 1280 px em [capturas](issue-028/local/correcao/capturas/), da rodada final; a nova é a [versão antiga com o digitado mantido](issue-028/local/correcao/capturas/field-diary-versao-antiga-1280.png) ([360](issue-028/local/correcao/capturas/field-diary-versao-antiga-360.png)), aberta e conferida: mensagem de recusa, aviso "Gravado agora na folha" com o resumo da outra sessão e o formulário com o texto digitado. SHA-256 em [SHA256SUMS](issue-028/local/correcao/SHA256SUMS), gerado depois do último registro; manifesto em [manifest.txt](issue-028/local/correcao/manifest.txt).

### Limites e pendências desta correção

- Decisões pendentes de confirmação do responsável pelo produto: D15 e a versão de divulgação sem metadados (proposta para a issue 58) na decisão 0026; O18 com a alternativa de início retroativo na decisão 0025.
- O item opcional da revisão 027-fix m2 (aviso na ficha, depois da preparação, de que ninguém pode autorizar) não foi feito.
- B1 e M5 são comportamento da tela; não há prova de regra desligada para eles (o ensaio no navegador e o teste do texto cobrem).
- A integração contínua (PostgreSQL 17.7) não foi executada nesta máquina; os testes rodaram com PostgreSQL 16.15 local.
- Não há aprovação comercial nem aceite do responsável pelo produto.
