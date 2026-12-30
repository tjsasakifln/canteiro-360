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
| Versão antiga | Aplicação: todo comando com versão antiga da folha recebe `version_conflict`, com o texto digitado mantido na tela. Banco: mudança sem avanço de versão recusada. |
| Datas | Aplicação e banco: dia no futuro e dia antes do início autorizado recusados; obra sem contrato Em andamento recusada com a saída real (a ordem de início). Prova R4. |
| Integridade da folha | Banco: folha sem a revisão do seu último número na mesma transação recusada ao fim da transação. Prova R5. |
| Arquivo adulterado | Aplicação: arquivo guardado com outro conteúdo não é anexado (`document_integrity`) e o fato vai ao histórico. |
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

- Versão de divulgação da imagem sem metadados não é gerada; o original fica nos documentos da obra e o relatório não traz imagens nem coordenadas.
- Sem aviso na caixa de pendências quando a revisão vai à conferência.
- A leitura do arquivo para a coordenada acontece dentro da transação do anexo.
- Na tela, quem consulta a obra vê a coordenada lida do arquivo (a política de exposição restritiva vale para o relatório, que é o documento que sai do sistema).
- Sem miniaturas das fotos na tela do diário (o download continua na tela de documentos).
- Anexação pelo envio aceito tem teste negativo na aplicação (envio inexistente) e positivo só no navegador; não há teste automatizado com envio aceito de outra pessoa.
- Não há teste próprio de que o administrador da empresa sem vínculo na obra não vê o diário; a regra é a mesma conferência de Consultar na obra testada com quem não tem vínculo.
- A integração contínua (PostgreSQL 17.7) não foi executada nesta máquina.
- Não há aprovação comercial nem aceite do responsável pelo produto; as decisões da 0026 estão pendentes de confirmação.
