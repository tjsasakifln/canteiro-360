# Validação da issue #10

## Objeto

Documentos privados por empresa e por referência (obra, contrato ou orçamento), com envio em duas etapas, identificação do formato pelo conteúdo, inspeção de PDF inclusive em fluxos comprimidos, quarentena com verificação fail-closed, versões imutáveis com hash SHA-256, assinaturas externas presas a versão e hash, retirada definitiva com motivo, download por endereço temporário e prévia somente de imagens. Inclui a migração `0007_documents.sql`, o ato de acesso "Anexar documentos", a tela `/documentos`, o reexame da quarentena no `canteiro-jobs` e a auditoria na cadeia da issue 9.

Base: `1e6afbb` (issue 9). O commit desta etapa é o primeiro posterior a essa base no ramo `claude/charming-curie-n1nhbt`; o [manifesto local](issue-010/local/manifest.json) registra a base e os hashes das evidências. Guia em [documentos](../documentos.md) e decisões, ainda pendentes de confirmação do responsável pelo produto, em [0003](../decisoes/0003-documentos.md).

## Critérios observáveis

| Critério | Verificação implementada |
|---|---|
| Arquivo com extensão falsa ou conteúdo proibido é rejeitado e não vaza por URL direta | Domínio: `type_comes_from_content_never_from_the_name`, `active_pdf_content_is_rejected_in_clear_text_and_inside_compressed_streams` (JavaScript em fluxo de objetos Flate, `/Launch` escrito com `#xx`, `/AA` encadeado), `pdf_that_cannot_be_inspected_safely_is_never_released` (filtro desconhecido, Flate danificado, filtro indireto, PDF cifrado), `decompression_bomb_stops_at_the_expansion_limit`, `images_are_checked_structurally`. Aplicação: `rejected_and_quarantined_files_are_never_reachable_by_any_url` (o identificador do envio nunca gera endereço; arquivo recusado apagado; quarentena sem versão). HTTP: página disfarçada de PDF e PDF com JavaScript comprimido recebem 422 e nenhum endereço. Navegador: recusa com explicação e nenhum arquivo em `quarantine` ou `tmp` |
| Usuário sem vínculo não baixa mesmo conhecendo o ID | Aplicação: `documents_versions_keep_history_hash_and_exact_scope_access` (pessoa da empresa sem vínculo, pessoa de outra empresa, endereço de outra sessão e endereço adulterado recebem a mesma recusa; o dono sem direito em outra obra não anexa). Persistência: `documents_are_isolated_by_company_and_foreign_ids_are_invisible` (RLS). HTTP e navegador: endereço sem a sessão que o pediu é recusado |
| Substituir mantém versão anterior e não transfere assinatura | Aplicação: versão 2 preserva a 1 com o mesmo hash; assinatura com hash diferente da versão é recusada; assinatura da versão 1 aparece como não aplicável à ativa. Persistência: `versions_and_signatures_are_permanent_even_for_the_schema_owner`, `versions_must_match_the_verified_upload_and_follow_the_sequence`. Navegador: duas versões listadas, somente a nova ativa, hash da anterior inalterado |
| Interrupção não cria anexo válido; repetição não duplica | Aplicação: transferência interrompida não deixa arquivo nem documento e o mesmo envio aceita nova tentativa; mesma chave e mesmos dados devolvem o mesmo envio; dados diferentes com a mesma chave são recusados; repetir a transferência concluída devolve a situação sem efeito. Arquivo `files`: `interrupted_transfer_leaves_nothing_and_limit_is_exact`. HTTP: tamanho diferente do declarado recusado |

Experiência: o navegador confirma barra de progresso até 100%, mensagem de recusa com motivo e orientação, campos de título, categoria e descrição mantidos após a recusa, versão ativa marcada, prévia de imagem e ausência de prévia para PDF.

## Exigências de segurança adicionais

| Exigência | Resultado |
|---|---|
| PDF com conteúdo ativo detectado, inclusive em fluxo FlateDecode; inspeção impossível nunca libera; limite contra bomba de descompressão | Nomes `JavaScript`, `OpenAction`, `Launch`, `EmbeddedFile(s)`, `RichMedia`, `XFA`, `SubmitForm`, `ImportData`, `GoToE` e as chaves `/JS` e `/AA` são procurados no texto e em cada fluxo decodificado (Flate, ASCIIHex, ASCII85), com nomes `#xx` decodificados. Filtro desconhecido, indireto ou danificado, mais de 20.000 fluxos ou mais de 64 MiB expandidos no total resultam em recusa. Verificador indisponível mantém em quarentena |
| Prévia e download nunca executam no domínio | Respostas de arquivo com `Content-Security-Policy: sandbox; default-src 'none'`, `X-Content-Type-Options: nosniff`, `Cross-Origin-Resource-Policy: same-origin`, `Cache-Control: no-store`. PDF sempre `attachment`; `inline` somente para PNG e JPEG na prévia. `Content-Type` vem do formato verificado, nunca do nome. Observado no servidor real pelo navegador ([relatório](issue-010/local/documents-interface.json)) |
| Recusado ou em quarentena inalcançável por qualquer URL, mesmo com o ID | Testado em aplicação e HTTP: não existe versão para esses envios, o identificador do envio não é aceito para leitura, o arquivo recusado é apagado e o objeto em quarentena fica fora de `objects` |

## Método

Execução local com dados fictícios, depois do reinício do PostgreSQL, sobre a árvore que forma o commit desta etapa. PostgreSQL local 16.15; a CI usa 17.7. A migração não usa recurso exclusivo da 17, mas a CI é a referência para 17.7. Navegador Chrome for Testing 156.0.8078.80 completo, com ChromeDriver da mesma versão. As quatro capturas foram abertas e conferidas.

## Resultados locais comprovados

| Verificação | Resultado observado | Cobertura ou limite |
|---|---|---|
| `cargo fmt --check` | Aprovado após `cargo fmt --all` (a primeira checagem apontou só quebra de linha em `crates/api/src/documents.rs`) | [Registro](issue-010/local/gates.txt) |
| `cargo xtask check` | Aprovado | 72 issues, 192 regras; política de arquivos |
| Clippy SSR com todos os alvos e WASM hidratado | Aprovados com `-D warnings` | Verificação estática |
| Conjunto nativo | 197 aprovados, zero falhas, 99 ignorados | Ignorados exigem PostgreSQL ou navegador e rodaram abaixo ([log](issue-010/local/native.log)) |
| Persistência com PostgreSQL | 42 aprovados, incluindo 5 novos de documentos | Migrações 1 a 7 ([log](issue-010/local/persistence.log)) |
| Aplicação com PostgreSQL | 34 aprovados em 272,82 s, incluindo 3 novos de documentos | Execução serial ([log](issue-010/local/application.log)) |
| Migração do banco de desenvolvimento | Aprovada | Usuário de execução conferido |
| API HTTP | 10 aprovados em 136,18 s, incluindo 1 novo de documentos | ([log](issue-010/local/http.log)) |
| Compilação otimizada e limites | Aprovados | WASM 948.640 de 1.048.576 bytes (era 857.065 na issue 9); JS 9.181 de 81.920; CSS 12.148 de 61.440 ([compilação](issue-010/local/build.json)) |
| Navegador: documentos | 1 aprovado em 31,67 s | Envio, progresso, recusa, nova versão, prévia, cabeçalhos, 360 e 1280 px ([log](issue-010/local/e2e-documents.log)) |
| Navegador: histórico, organizações e permissões (regressão) | 1 aprovado em 55,52 s; 1 em 40,73 s; 1 em 51,00 s | Percursos das issues 7 a 9 com o novo ato de acesso |

| Tela | 360 px | 1280 px |
|---|---|---|
| Recusa com campos mantidos | [Captura](issue-010/local/documents-refused-360.png) | |
| Versões após substituição | | [Captura](issue-010/local/documents-versions-1280.png) |
| Prévia de imagem | [Captura](issue-010/local/documents-preview-360.png) | [Captura](issue-010/local/documents-preview-1280.png) |

Nas quatro capturas a rolagem horizontal não excede a janela, todos os campos visíveis têm rótulo e não há identificador repetido na página. O único erro de console é a resposta 422 esperada da transferência recusada; qualquer outro falha o teste.

## Revisão adversarial

| Ponto | Resultado |
|---|---|
| Concorrência | Duas substituições da mesma versão concluídas ao mesmo tempo: uma vira versão 2, a outra fica em conflito para registrar ou descartar. A revisão encontrou falha real: em cerca de metade das execuções a segunda transação recebia "indisponível", porque `FOR UPDATE` sobre consulta com junção, em `READ COMMITTED`, reavaliava a linha travada contra a versão antiga e não devolvia nada. Corrigido travando a linha sem junção e lendo em seguida (documento e envio); o teste passou 8 de 8 vezes isolado e em todas as execuções completas seguintes |
| Empresa errada | RLS recusa leitura e gravação de outra empresa; a aplicação responde igual para identificador inexistente e de outra empresa; o endereço temporário inclui a empresa na assinatura |
| Versão antiga | Nova versão, resolução de conflito e retirada exigem a versão atual do documento; o banco recusa avançar a partir de versão esperada antiga |
| Mesma chave com outro conteúdo | Recusa explícita, nunca o envio anterior |
| Usuário revogado | Direito do autor conferido de novo na decisão: revogado durante a transferência, o arquivo é recusado e nada é registrado; sem direito, lista e endereços somem |
| Acesso direto por identificador | Endereço exige sessão, empresa e direito vigentes a cada acesso; identificador de envio nunca serve para leitura; arquivo alterado no armazenamento é bloqueado e auditado |
| Comunicação de erro | Mensagens em português com motivo e ação; sem códigos internos na tela (conferido no navegador) |
| Rascunho | Recusa mantém título, categoria e descrição; transferência interrompida oferece reenviar pelo mesmo envio |

Outras correções da revisão: o título da página e o campo de título usavam o mesmo identificador; a lista de versões e de assinaturas reaproveitava itens e mostrava duas versões como ativas depois da substituição (chave da lista passou a incluir a situação); espaçamento do texto de limites.

## Limites

- O verificador estrutural reconhece a assinatura de teste EICAR e as regras de formato; não é antivírus. A issue 72 exige verificador real.
- PDFs com compressão LZW, RunLength, DCT em fluxo de objetos ou outros filtros não inspecionáveis são recusados; alguns arquivos legítimos serão recusados (fail-closed).
- Se o commit falhar depois da promoção do arquivo, o objeto fica sem referência (não alcançável por endereço) até uma limpeza futura.
- Não há correção de título ou categoria (decisão D5, pendente).
- A mensagem de sucesso continua visível depois de abrir outro documento; a navegação mostra "Entrar" com sessão ativa, comportamento herdado das etapas anteriores.
- Vínculo à entidade orçamento, revisão e aprovação chega nas issues seguintes; cenários compostos pertencem à issue 70.
- Esta etapa não declara execução de CI nem prontidão comercial (issue 72).

## Correções pós-revisão

Objeto testado: árvore do commit `fix: corrigir achados da revisão da issue 10`, imediatamente posterior a `2c8c5e6` (issue 10 com as correções da revisão da 09) no ramo `claude/charming-curie-n1nhbt`, com a nova migração `0009_document_integrity.sql`. As evidências acima, da entrega original, foram preservadas sem alteração; as novas estão em [pos-revisao](issue-010/local/pos-revisao/) com [manifesto](issue-010/local/pos-revisao/manifest.json). Decisões de produto adotadas em [0005](../decisoes/0005-correcoes-revisao-issue-010.md).

| Achado | Confirmação no código anterior | Correção | Teste negativo |
|---|---|---|---|
| B1. Dicionário do fluxo achado por `rfind` de `obj`; `(obj)`, `/Xobj`, comentário ou dicionário maior que 64 KiB escondiam JavaScript em fluxo de objetos; fluxo de objetos sem `/Type` era pulado com qualquer nome `/Image` ou inflado sem preditor | Confirmado: seis PDFs maliciosos novos foram **aceitos** pelo código anterior ([registro](issue-010/local/pos-revisao/mutacoes.log)) | Leitura pela sintaxe do PDF: comentários, cadeias e nomes consumidos inteiros; dicionário delimitado do `<<` correspondente ao `>>` anterior a `stream`; chave repetida, dicionário acima de 64 KiB, `stream` não reconhecida fora dos dados, `/Length` direto divergente, dados externos e sintaxe que não fecha são recusados. Fluxo com `/Type /ObjStm`, `/N` ou `/First` é sempre decodificado, com preditor PNG ou TIFF; só imagem declarada pula a decodificação | Domínio: `stream_dictionary_is_found_by_syntax_not_by_loose_words` (7 variantes com JavaScript em ObjStm Flate) e `ambiguous_stream_structure_is_refused_and_legitimate_variants_pass` (12 recusas por ambiguidade e 5 PDFs legítimos aceitos: imagem JPEG, imagem com preditor, tabela de referências com preditor, comprimento indireto com comentário, texto com parênteses e nomes parecidos). Os testes anteriores de PDF continuam aprovados |
| I1. Arquivo saía da quarentena antes do commit; falha posterior recusava arquivo limpo como "compactação desconhecida", prendia o conflito em "armazenamento indisponível" e a transferência por 10 minutos | Confirmado: com falha injetada depois da promoção, a nova rodada do verificador recusou o arquivo (`rejected: 1`) e a nova tentativa de registrar o conflito recebeu `document_storage_unavailable` | Objeto definitivo gravado a partir dos bytes inspecionados, com hash conferido; quarentena apagada só depois do commit; falha na transferência libera a reserva e apaga o arquivo se não ficou registrado; arquivo ilegível na quarentena conta como verificação não concluída, nunca como defeito do arquivo | `review_worker_failure_after_promotion_retries_without_false_refusal`, `review_failure_in_conflict_resolution_and_transfer_recovers` (conflito, transferência com falha depois e antes da promoção) |
| I2. Transferências sobrepostas compartilhavam o caminho da quarentena; a versão podia guardar bytes de outra transferência | Confirmado: com a transferência vencida terminando durante a promoção da vencedora, o download da versão aceita falhou por integridade (`document_integrity`) | Arquivo de quarentena por transferência (`{envio}.{reserva}`), colocado só depois de conferida a reserva com o envio travado; transferência registrada uma única vez no envio (`content_lease`); promoção a partir dos bytes verificados | `review_overlapping_transfers_never_swap_bytes`; arquivo `files`: `interrupted_transfer_leaves_nothing_and_limit_is_exact` (transferência não colocada não deixa nada, outra transferência não lê o arquivo, promoção confere hash) |
| I3. Banco aceitava versão ativa de outro documento, envio aceito sem versão própria e envio de criação virando versão de documento existente | Confirmado: as três instruções diretas do usuário de execução foram aceitas antes da migração 0009 | Migração 0009: chave estrangeira adiada `(empresa, documento, versão ativa, número)`, chave estrangeira do envio aceito para a versão criada dele, gatilho de versão exige envio de criação somente na versão 1, gatilho de inserção de documento | Persistência: `review_current_version_accepted_upload_and_document_identity_are_bound` (códigos 23503, 23514 e 42501 observados) |
| M1. Título e categoria alteráveis no banco, contra D5 | Confirmado: alteração aceita pelo usuário de execução e pelo proprietário | Gatilho recusa a mudança; privilégio retirado; inicialização confere a ausência do privilégio | Mesmo teste de persistência (usuário de execução e administrador) |
| M2. Repetição da transferência lia o corpo inteiro sem limite | Confirmado | Exige `Content-Length` igual ao recebido, sem ler o corpo quando difere; para ao passar do tamanho; prazo de 10 minutos | Aplicação: `concurrent_replacements_conflict_repeat_and_revoked_author_are_safe` (tamanho diferente, corpo maior, corpo incompleto). HTTP: repetição com corpo 2 MiB maior recebe 409 |
| M3. Arquivo ficava na quarentena sem dono quando a decisão falhava | Confirmado | Falha depois de colocar o arquivo desfaz a tentativa (reserva liberada, arquivo apagado se não registrado) | `review_failure_in_conflict_resolution_and_transfer_recovers` confere quarentena e temporários vazios após cada falha |
| M4. Erro de um envio interrompia a rodada do verificador | Confirmado: `run_once` devolveu erro e o segundo envio não foi processado | A rodada continua e conta a falha (`failed`), registrada também no `canteiro-jobs` | `review_worker_failure_after_promotion_retries_without_false_refusal` |
| M5. Conflito resolvido reaproveitava verificação antiga | Confirmado: com o verificador fora do ar, o conflito foi registrado como versão | Nova inspeção e verificação dos bytes com o verificador configurado; indisponível mantém o conflito e orienta tentar mais tarde (`document_scan_unavailable`) | `review_conflict_resolution_rechecks_with_the_configured_scanner` |
| M6. Resultado da marcação de conflito ignorado para documento retirado | Confirmado | Resultado conferido como nos demais ramos | Sem teste negativo próprio: com o envio travado a atualização não pode deixar de ocorrer; o caminho continua coberto pelos testes de conflito |

**Correção na rodada 2:** B1 não ficou fechado por esta rodada. A revisão da correção encontrou duas construções ainda aceitas (B1a e B1b) e a regra foi refeita; ver [Correções pós-revisão, rodada 2](#correções-pós-revisão-rodada-2). Dois dos casos legítimos acima (comprimento indireto e texto com `endobj`) passaram a ser recusados.

Prova de que os testes novos detectam os defeitos: os testes de B1, I3/M1, I1, I2, M4 e M5 foram escritos e executados **antes** da correção e falharam pelos motivos acima. Depois da correção, quatro mutações (M2, M3, M4, M5) foram aplicadas isoladamente e fizeram o teste correspondente falhar; o código foi restaurado em seguida ([registro](issue-010/local/pos-revisao/mutacoes.log)).

A migração 0009 retira a força da RLS só durante a criação das chaves estrangeiras, dentro da sua transação, e a restaura no mesmo arquivo. *Texto corrigido na rodada 2:* a versão anterior deste parágrafo afirmava que, com RLS forçada, a conferência das chaves sobre os dados existentes "acusou falta de versão" e que as chaves foram validadas sobre "26 envios aceitos existentes". Nem o erro nem a contagem foram registrados (`migrate.log` tem uma linha), e a documentação do PostgreSQL diz que conferências de integridade referencial não passam pela segurança por linha; a necessidade do passo não está demonstrada. A revisão confirmou que ele não traz risco: o arquivo roda numa transação com bloqueio exclusivo, qualquer falha desfaz tudo e a inicialização recusa tabela de `canteiro` sem RLS forçada. Migrações aplicadas não são editadas, então o passo permanece.

### Resultados locais

Objeto testado: commit `95549b2516a61502dd6260f9674e0c482a3050ce` (base `2c8c5e6`). As verificações rodaram sobre a árvore de trabalho idêntica ao código desse commit; o commit seguinte só registra esta referência. Ambiente local com PostgreSQL 16.15; a CI usa 17.7. Navegador Chrome for Testing 156.0.8078.80. Registros em `issue-010/local/pos-revisao/`, com hashes em `manifest.json`.

| Verificação | Resultado |
|---|---|
| `cargo fmt --all --check` | aprovado |
| `cargo xtask check` | aprovado (72 issues, 192 regras; política em 696 arquivos) |
| clippy SSR, todos os alvos, `-D warnings` | aprovado |
| clippy WASM (hydrate), `-D warnings` | aprovado |
| Suíte nativa | 200 aprovados, 0 falhas, 109 ignorados (dependem de banco) |
| Persistência | 44 aprovados, 0 falhas |
| Aplicação | 42 aprovados, 0 falhas |
| HTTP | 10 aprovados, 0 falhas |
| Migração do banco de desenvolvimento até 0009 | aprovada (`migrate.log`) |
| `cargo xtask build` e orçamento | aprovado: WASM 949060 de 1048576 B, JS 9177 de 81920 B, CSS 12148 de 61440 B |
| e2e documentos | 1 aprovado |
| e2e histórico | 1 aprovado |
| e2e organizações | 1 aprovado |
| e2e permissões | 1 aprovado |

As capturas de documentos (360 e 1280 px, inclusive envio recusado e lista de versões) foram conferidas visualmente após a correção.

### Limites que permanecem

- O verificador estrutural continua sem substituir antivírus (issue 72).
- A inspeção recusa por cautela PDFs legítimos com a palavra `stream` em texto fora de fluxo, `/Length` direto errado ou chave repetida no dicionário de fluxo.
- Objeto definitivo gravado antes de uma falha de banco fica sem referência se o envio for abandonado; arquivo de tentativa cuja limpeza falhe por banco inacessível fica na quarentena sem referência. Nenhum dos dois é alcançável por endereço; a limpeza periódica não faz parte desta etapa.
- M6 sem teste negativo dedicado, como descrito acima.
- Execução em CI (PostgreSQL 17.7) não foi feita nesta etapa; a referência remota deve ser conferida pelo commit.

## Correções pós-revisão, rodada 2

Objeto testado: árvore do commit `fix: endurecer inspeção de PDF (revisão da correção da issue 10)`, imediatamente posterior a `42d0924` (issues 1 a 11) no ramo `claude/charming-curie-n1nhbt`. Sem migração nova. As evidências das rodadas anteriores foram preservadas; as novas estão em [pos-revisao-2](issue-010/local/pos-revisao-2/). Decisão de produto em [0005, seção "Inspeção estrutural do PDF (rodada 2)"](../decisoes/0005-correcoes-revisao-issue-010.md#inspeção-estrutural-do-pdf-rodada-2).

A rodada anterior afirmou que B1 estava fechado. Não estava. Em vez de acrescentar padrões a uma lista, a inspeção passou a exigir uma estrutura sem as ambiguidades conhecidas (comprimento direto e exato, palavras de estrutura só onde foram reconhecidas, tabelas de referências apontando para objetos reconhecidos). *Correção da rodada 3 (m3): a redação original dizia que a estrutura lida precisava ser "a única possível"; a inspeção não prova isso, e a revisão seguinte mostrou leitores que reconstroem a tabela por outra leitura.*

| Achado | Confirmação no código anterior | Correção | Teste |
|---|---|---|---|
| B1a. Fluxo de objetos com JavaScript inteiro dentro dos dados brutos de outro fluxo (sem filtro ou imagem declarada), apontado pela tabela de referências em fluxo | Confirmado: as duas variantes foram **aceitas** (`Ok(Pdf)`) | Palavras de estrutura (`N G obj`, `endobj`, `stream`, `endstream`, `xref`, `trailer`) recusadas em qualquer lugar onde a leitura não as reconheceu, inclusive dados brutos de imagem; deslocamentos das tabelas conferidos contra os inícios de objeto reconhecidos; objeto comprimido só em fluxo de objetos inspecionado | `object_stream_hidden_inside_raw_stream_data_is_refused` |
| B1b. `/Length` indireto cobrindo dados além do primeiro `endstream`, restante em comentário ou cadeia | Confirmado: ASCII85 em comentário, ASCIIHex em comentário e ASCIIHex em cadeia foram **aceitos** | `/Length` precisa ser inteiro direto; os dados terminam exatamente nele, seguidos só de fim de linha e `endstream` | `indirect_length_hiding_the_rest_of_a_stream_is_refused` |
| Tabelas de referências não conferidas | Confirmado: deslocamento clássico errado em um byte, objeto comprimido em fluxo comum ou inexistente e palavras de estrutura em cadeia ou comentário foram **aceitos** | Conferência de toda entrada clássica e em fluxo (`/W`, `/Size`, `/Index`), de `startxref`, `/Prev` e `/XRefStm` | `cross_reference_must_point_to_recognized_objects` |
| Palavras de estrutura em dados decodificados de fluxo comum | Teste novo escrito depois da correção; a mutação que desliga a regra faz o teste falhar | Recusa nos dados decodificados de fluxo que não é de objetos (`stream` só com fim de linha) | `structure_words_inside_decoded_streams_are_refused` |
| I-novo. Anexo (`FileAttachment`, `EF`), 3D (`3D`, `3DD`, `U3D`, `PRC`, `OnInstantiate`) e mídia (`Screen`, `Rendition`, `MediaClip`, `Movie`, `Sound`) passavam sem nome procurado | Confirmado: 24 de 38 casos (19 nomes, em texto claro e compactado) foram **aceitos**; os já existentes (`EmbeddedFiles`, `EmbeddedFile`, `GoToE`, `ImportData`, `SubmitForm`, `RichMedia`, `Launch`) já eram recusados | Nomes acrescentados, mais `RichMediaExecute` e `GoTo3DView`; lista e motivo de cada nome em [documentos.md](../documentos.md#7-inspeção-de-pdf) | `embedded_files_media_3d_and_file_actions_are_refused` |
| m1. Evidência de B1 citada em `native.log` sem nomes de testes | Confirmado | O registro anterior foi preservado; a nota e a saída com nomes estão no novo `mutacoes.log` | Não se aplica |
| m2. Justificativa da migração 0009 com erro e contagem não registrados | Confirmado | Parágrafo corrigido acima, sem o número e com a ressalva sobre a necessidade do passo | Não se aplica |

Legítimos que continuam aceitos: os PDFs de teste anteriores (`samples::pdf`, imagens declaradas JPEG e com preditor, dicionário com comentário, texto com parênteses e nomes parecidos) e um PDF moderno novo, com catálogo e páginas num fluxo de objetos e tabela de referências em fluxo com preditor PNG (`modern_pdf_with_object_and_cross_reference_streams_is_accepted`). Mudaram de legítimo para recusado, por decisão registrada: comprimento indireto e texto com `endobj`.

Prova: os testes de B1a, B1b, tabelas e nomes foram escritos e executados **antes** da correção e falharam por aceitar as construções; depois, cinco mutações (palavras de estrutura, conferência das tabelas, dados decodificados, chaves curtas novas e `/Length` indireto com o comportamento anterior) foram aplicadas uma por vez e cada uma fez ao menos um teste falhar. Com a de `/Length` indireto, o teste `ambiguous_stream_structure_is_refused_and_legitimate_variants_pass` acusou a mutação e B1b continuou recusado pela camada de palavras de estrutura; com a de palavras de estrutura, B1a continuou recusado pela conferência das tabelas. Saídas reais em [mutacoes.log](issue-010/local/pos-revisao-2/mutacoes.log).

### Resultados locais

Objeto testado: commit `51ae32e347a375fc25f6c5d718e953172a0dfbfc` (base `42d0924`). As verificações rodaram sobre a árvore de trabalho com o código idêntico ao desse commit; o commit seguinte só registra esta referência e o manifesto. Registros em `issue-010/local/pos-revisao-2/`, com hashes em `manifest.json`. Ambiente local com PostgreSQL 16.15; a CI usa 17.7. Navegador Chrome for Testing 156.0.8078.80.

| Verificação | Resultado |
|---|---|
| `cargo fmt --all --check` | aprovado |
| `cargo xtask check` | aprovado (72 issues, 192 regras; política em 765 arquivos) |
| clippy SSR, todos os alvos, `-D warnings` | aprovado |
| clippy WASM (hydrate), `-D warnings` | aprovado |
| Suíte nativa | 217 aprovados, 0 falhas, 120 ignorados (dependem de banco ou navegador) |
| Domínio, testes de documentos | 19 aprovados, 0 falhas |
| Persistência | 48 aprovados, 0 falhas |
| Aplicação | 47 aprovados, 0 falhas |
| HTTP | 11 aprovados, 0 falhas |
| `cargo xtask build` e orçamento | aprovado: WASM 1037363 de 1048576 B, JS 9179 de 81920 B, CSS 12781 de 61440 B |
| e2e documentos | 1 aprovado; capturas 360 e 1280 px conferidas visualmente (a de recusa mostra a mensagem de conteúdo ativo) |

### Limites que permanecem

- A inspeção recusa por cautela PDFs legítimos com `/Length` indireto (alguns geradores baseados em Ghostscript), tabela de referências deslocada, espaço extra antes de `endstream` e as palavras `trailer`, `xref`, `endobj` ou `N G obj` em texto. O impacto em PDFs reais não foi medido: as construções testadas são montadas em memória, com dados fictícios, e não foram abertas em Acrobat ou pdf.js nesta etapa. Pendência registrada na decisão 0005.
- O verificador estrutural continua sem substituir antivírus (issue 72).
- O WASM está a 11 KiB do orçamento; esta rodada mudou na interface só o texto de uma mensagem de recusa.
- Execução em CI (PostgreSQL 17.7) não foi feita nesta etapa.

## Correções pós-revisão, rodada 3

Objeto testado: commit `c13f5e61d78bd4757c201175f116b66fa8c62a80` (`fix: regravar PDF de forma canônica por lista de permissão (issue 10)`), sobre `4870455` (issues 1 a 11 e correções) no ramo `claude/charming-curie-n1nhbt`. Migração nova 0012. As evidências das rodadas anteriores foram preservadas; as novas estão em [pos-revisao-3](issue-010/local/pos-revisao-3/). Decisão de produto em [0007](../decisoes/0007-copia-segura-pdf.md) (D9), **pendente de confirmação do responsável pelo produto**.

A revisão da rodada 2 (010-fix2) mostrou que B1 continuava aberto por outro caminho: leitores que reconstroem a tabela de referências procurando objetos por expressão regular enxergam cabeçalhos escondidos em comentários e cadeias, que a verificação estrutural, corretamente, não lê como objetos. Três rodadas de "detectar e recusar" foram contornadas. A garantia deixou de ser a verificação do original: o arquivo entregue passa a ser uma cópia regravada do zero, só com o que a árvore de páginas usa, por lista de permissão. A verificação estrutural continua, aplicada à cópia, como segunda barreira.

| Achado | Confirmação no código anterior | Correção | Teste |
|---|---|---|---|
| B1. Catálogo com `/OpenAction` JavaScript escondido para a reconstrução da tabela (cabeçalho em comentário, em cadeia, `.endobj.` em cadeia e `%startxref` falso) | Confirmado: a verificação do original **aceita** as quatro variantes (`Ok`) | Cópia segura: leitura completa pelo `lopdf` 0.48.0 (Rust puro, versão fixada, `cargo deny` sem novo achado), percurso só de `/Root` -> `/Pages`, cópia só da lista de permissão, saída canônica (sem comentários, tabela única, `/Length` direto, cadeias em hexadecimal); a cópia passa pela verificação; só a cópia é entregue | `hostile_constructions_are_refused_or_become_clean_copies`, `reconstruction_construction_loses_every_active_object_in_the_copy`, `the_copy_alone_has_no_active_content_before_any_verification`, `verifier_alone_accepts_reconstruction_constructions`; HTTP e banco: `review_round3_pdfs_are_served_only_as_safe_copies` |
| I1. Tempo quadrático sem prazo (apontadores contra tabelas, chave repetida no `trailer`) | Confirmado pela leitura do código (`contains` em lista; `any` nas chaves) | Conjuntos (`HashSet`) nos dois laços; no máximo 256 tabelas e 512 apontadores; orçamento de 30 milhões de itens na verificação e 40 milhões de passos na cópia; cancelamento cooperativo; prazo de 30 s por inspeção (`INSPECTION_SECONDS`), com recusa e pedido de cancelamento ao vencer; 1 a 4 inspeções simultâneas, com a permissão devolvida só quando o trabalho termina | `hostile_structures_are_checked_in_linear_time_and_within_the_step_budget`, `hostile_files_finish_quickly_with_refusal` (7,9 MB com muitas tabelas recusado em 0,6 s; `trailer` com 300 mil chaves concluído em 2,0 s), `cancellation_and_step_budget_stop_the_work`, `inspection_deadline_refuses_and_copy_is_produced_in_time` |
| I2. PDFs comuns recusados (`/Length` indireto de Apple Quartz, LibreOffice, cairo, Ghostscript) | Confirmado com imitações fictícias de cada estilo: Quartz, cairo e Ghostscript recusados por estrutura, LibreOffice por `/OpenAction` de navegação | O original não precisa mais ter a forma estrita; a cópia tem. Os quatro estilos (com `/Length` indireto, fluxo de objetos, tabela em fluxo, XMP e `/OpenAction /XYZ`) são aceitos e regravados | `common_generator_styles_are_accepted_and_rewritten`, `rewriting_the_copy_gives_the_same_copy` (idempotência byte a byte), `files_without_cross_reference_table_are_copied_with_a_single_table`, `page_tree_is_flattened_with_inherited_attributes` |
| m1. Chaves curtas procuradas em dados binários decodificados | Confirmado | Dados decodificados de fluxo que não é de objetos são tratados como binários (nomes longos continuam procurados) | `short_keys_in_binary_stream_data_do_not_refuse_the_file` |
| m2. Teste dizia conferir recusa de JavaScript e não conferia | Confirmado | O teste passou a conferir `Err(ActiveContent)` para JavaScript em fluxo de objetos compactado (alteração só de teste, no commit de registro desta seção) | `modern_pdf_with_object_and_cross_reference_streams_is_accepted` |
| m3. Validação e decisão 0005 afirmavam "a única estrutura possível" | Confirmado | Redação corrigida na rodada 2 desta página e na decisão 0005, com nota; a verificação não prova equivalência com todos os leitores, e esta rodada não depende dessa equivalência | Não se aplica |

Entrega e interface: o original de PDF fica guardado com hash, sem rota de entrega; o download entrega a cópia e confere o hash dela (PDF continua sem prévia na página; a prévia segue só para imagens). A versão guarda hash, tamanho e chave da cópia (migração 0012, com restrições de coerência; as versões novas em PDF precisam ter cópia). PDF registrado antes desta rodada aparece sem botão Baixar e o servidor recusa o endereço com orientação para novo envio. A mensagem de aceite, o texto do formulário e cada versão dizem, em português simples, que o PDF virou cópia segura e que assinaturas digitais embutidas não valem na cópia; a versão mostra os dois hashes. O parser roda só no servidor: `cargo tree` do alvo WASM não contém `lopdf` nem `canteiro-application`.

Consequências registradas na decisão 0007: assinaturas digitais embutidas, anotações (inclusive aparência de campos preenchidos e carimbos), ligações, marcadores e conteúdo opcional não existem na cópia; PDF com conteúdo ativo deixa de ser recusado e passa a ser aceito sem esse conteúdo.

Prova: as construções B1 e os estilos de gerador foram montados como amostras antes da cópia, e a verificação aplicada ao original registra o estado anterior (B1 aceito, geradores recusados). Cinco mutações foram aplicadas uma por vez: catálogo copiado sem filtro, página com `/Annots` e `/AA`, cópia sem orçamento de passos, cópia sem verificação estrutural e verificação sem orçamento. Cada uma fez ao menos um teste falhar. A primeira versão de duas delas não introduzia conteúdo ativo. A análise mostrou que faltava um teste da cópia antes da verificação, e ele foi acrescentado. Saídas reais em [mutacoes.log](issue-010/local/pos-revisao-3/mutacoes.log).

### Resultados locais

Objeto testado: commit `c13f5e61d78bd4757c201175f116b66fa8c62a80` (base `4870455`). As verificações rodaram sobre a árvore desse commit. O commit seguinte registra esta seção, o manifesto e a alteração de teste de m2; depois dela rodaram de novo os testes e o clippy do domínio (aprovados). Registros em `issue-010/local/pos-revisao-3/`, com hashes em `manifest.json`. Ambiente local com PostgreSQL 16.15; a CI usa 17.7. Navegador Chrome for Testing 156.0.8078.80.

| Verificação | Resultado |
|---|---|
| `cargo fmt --all --check` | aprovado |
| `cargo xtask check` | aprovado (72 issues, 192 regras; política em 789 arquivos) |
| clippy SSR, todos os alvos, `-D warnings` | aprovado |
| clippy WASM (hydrate), `-D warnings` | aprovado |
| Suíte nativa | 239 aprovados, 0 falhas, 129 ignorados (dependem de banco ou navegador) |
| Domínio, testes de documentos | 23 aprovados, 0 falhas |
| Cópia segura (`pdf_copy`) | 12 aprovados, 0 falhas |
| Persistência | 49 aprovados, 0 falhas |
| Aplicação | 54 aprovados, 0 falhas |
| Migração da base de desenvolvimento | aprovada (`canteiro-db migrate`: migrações verificadas e usuário de execução conferido) |
| HTTP | 12 aprovados, 0 falhas |
| `cargo xtask build` e orçamento | aprovado: WASM 1039428 de 1048576 B, JS 9177 de 81920 B, CSS 12781 de 61440 B |
| e2e documentos | 1 aprovado; capturas 360 e 1280 px conferidas visualmente (recusa por senha; aviso de cópia segura no aceite, no formulário e em cada versão; hashes do original e da cópia) |
| e2e cadastros, histórico, empresas e acesso | 1 aprovado em cada |
| `cargo deny check` | `bans`, `licenses` e `sources` aprovados; `advisories` falha com os mesmos achados no commit base (chrono e chrono-tz sem manutenção, avisos em serde_json e url), nenhum ligado ao `lopdf` |

A primeira execução de HTTP e e2e deste registro falhou por falta da variável `CANTEIRO_PARTY_DATA_KEY` no roteiro local (exigida desde a issue 11); com ela, todos passaram. O registro da falha não foi incluído porque não envolve o código testado.

### Limites que permanecem

- Os arquivos de gerador são imitações fictícias montadas em memória no estilo de cada programa, não arquivos produzidos por eles. Nenhuma cópia foi aberta em Acrobat, pdf.js ou PDFium nesta etapa; a fidelidade visual e a taxa de recusa com PDFs reais (inclusive linearizados e digitalizados) precisam ser medidas no piloto, como registra a decisão 0007.
- A leitura do original pelo `lopdf` não é interrompível no meio; o prazo libera a pessoa e o limite de inspeções simultâneas impede acúmulo, mas uma leitura lenta ocupa um processador até terminar.
- A cópia ainda contém programas de fonte e imagens, que o leitor interpreta; não é antivírus (issue 72).
- A lista de documentos mostra o tamanho do original enviado; a lista de versões mostra o tamanho da cópia entregue. A diferença é pequena e está nos dois hashes exibidos, mas pode confundir; ajuste de texto fica para revisão de interface.
- O WASM está a 9 KiB do orçamento; esta rodada acrescentou cerca de 2 KiB de texto e marcação.
- Execução em CI (PostgreSQL 17.7) não foi feita nesta etapa.

## Correções pós-revisão, rodada 4

Objeto testado: commit `461fc589c03eab39db8b91675858e7db8d721c59` (`fix: isolar leitura de PDF em processo limitado (issue 10, rodada 4)`), sobre `0ff2e01` (registro intermediário do trabalho, sem testes) e `2b77c44` (issues 1 a 11 e correções) no ramo `claude/charming-curie-n1nhbt`. Migração nova 0014. Evidências das rodadas anteriores preservadas; as novas estão em [pos-revisao-4](issue-010/local/pos-revisao-4/). Decisão 0007 atualizada, **ainda pendente de confirmação do responsável pelo produto**, agora com a proposta de download controlado do original (I4).

| Achado | Estado em 2b77c44 (teste novo contra o código anterior) | Correção | Teste |
|---|---|---|---|
| B1. Leitura do `lopdf` sem limite de memória e não interrompível, no processo do servidor | Bomba de fluxo de objetos (lista de 30 milhões de inteiros, 59 KB) com o processo limitado a 3 GiB: o processo inteiro aborta (`memory allocation of 4026531840 bytes failed`, SIGABRT) | Programa `canteiro-pdf-sandbox` (crate `crates/pdf`): ambiente vazio, diretório `/`, sem descritores herdados, `RLIMIT_AS` 1,5 GiB, CPU 20 s, sem arquivos nem processos, `PR_SET_NO_NEW_PRIVS`, morte com o pai, alocador que encerra acima de 768 MiB; o pai encerra no prazo de 25 s, lê no máximo o tamanho máximo da cópia e verifica a cópia de novo | `memory_bombs_are_refused_quickly_without_touching_the_parent` (as duas bombas recusadas em cerca de 9 s cada, pico de memória do pai sem crescimento), `slow_files_are_killed_at_the_deadline_and_cancellation_kills_too`, `missing_program_and_foreign_answers_are_failures`, `child_has_empty_environment_and_system_limits` |
| B2. Ampliação por referências sem limite de bytes na cópia | Cadeia de 11 MiB referida como texto por 10 mil fontes, processo limitado a 6 GiB: aborta por falta de memória | Bytes da cópia contados na montagem (inclusive repetições por referência) e na gravação, limite de 50 MiB, passos proporcionais ao tamanho, limite de fluxos | `amplification_by_references_is_refused_by_the_copy_size_limit` (recusa em 4,9 s e 2,7 s; tipo errado vira cópia de 638 bytes) |
| I1. Conexão e transação presas durante a inspeção | Com uma conexão no conjunto, aos 0,7 s da inspeção: 1 transação aberta e outra tela sem resposta (`(1, false)`) | Leitura e reserva em transação curta, inspeção sem conexão, nova transação com trava e nova conferência de situação e reserva; espera por vaga limitada a 5 s; o mesmo no serviço de tarefas e no registro de conflito | `review4_no_connection_is_held_while_inspecting` (0 transações e leitura respondendo, na conclusão do envio e no serviço de tarefas) |
| I2. Valores copiados sem tipo | Carga do CVE-2024-4367 copiada: `/FontMatrix [1 2 3 4 5 <30293B20616C657274...>]` | Tipo esperado por chave (`/FontMatrix` só em Type 3 e só com 6 números, `/Widths` só números, retângulos com 4 números etc.); documentado o que passa com os mesmos bytes e por quê | `typed_values_drop_the_font_matrix_payload_and_wrong_types` |
| I3. Palavras de estrutura procuradas no texto decodificado da página | "trailer de obra", "xref", "endobj endstream" e "stream" recusados | A verificação não procura estrutura em dados decodificados que não são de fluxo de objetos; dados gravados que formariam palavra de estrutura ou nome ativo vão em hexadecimal | `page_text_with_structure_words_is_accepted`, `image_bytes_that_look_like_structure_are_shielded`, `structure_words_inside_decoded_streams_are_not_structure` |
| I4. Assinatura externa não verificável e marcações perdidas sem aviso | Mensagem de aceite genérica, sem contagem de marcações | Mensagem de aceite conta marcações de revisão e assinaturas embutidas do arquivo enviado; contagem no histórico; decisão 0007 registra que a assinatura externa sobre o original não é verificável por quem usa só o sistema e propõe download do original com permissão específica, aviso e registro (pendente) | `review4_markups_removed_from_this_file_are_announced`, `removed_notice_names_what_this_file_lost` |
| m1. Registro do `lopdf` | `EnvFilter` só com `info` | Diretiva `lopdf=off` na API e no serviço de tarefas; a biblioteca só roda no processo isolado, sem registro | Conferência do código em `mutacoes.log` |
| m2. Resultado do `cargo deny` | Ver abaixo | Saída real em `deny.log` | Não se aplica |
| m3. Limite de fluxos menor que o de páginas | `MAX_PDF_STREAMS = 20000` para 10.000 páginas | 40.000 (quatro por página), conferido também na cópia | `stream_limit_matches_the_page_limit` (conferência em compilação) |
| m4. PDF antigo sem cópia sem teste com banco e HTTP | Comportamento já correto (teste adaptado aprovado em 2b77c44); faltava o teste | Testes com banco e HTTP: endereço emitido antes e endereço novo recusados com `document_copy_missing`, versão sem download, restrição mantida | `review4_legacy_pdf_without_copy_is_never_delivered`; HTTP em `document_http_serves_files_without_execution_and_never_exposes_rejected_ones` (exige `CANTEIRO_MIGRATION_DATABASE_URL`) |
| m5. Aviso de aceite com texto de PDF para imagem | Texto único com a frase de PDF | Assunto próprio `document_pdf_accepted` | `every_notice_topic_has_text_and_unknown_topics_are_rejected` |
| m6. Falha do leitor recusava na primeira vez | Prazo vencido: `Err(Uninspectable)` definitivo | Prazo, encerramento ou resposta fora do formato deixam o envio em quarentena com motivo e contador (migração 0014); recusa só na terceira inspeção sem conclusão; servidor ocupado não conta tentativa; memória excedida é recusa imediata | `review4_failed_inspection_is_retried_then_refused`, `inspection_deadline_and_busy_queue_postpone_and_copy_is_produced_in_time`, `postponed_inspection_keeps_the_upload_quarantined_with_its_attempts` |

Prova de que os testes novos falham no código anterior: worktree destacada em `2b77c44` com os testes novos adaptados à API de então (cópias em [antes](issue-010/local/pos-revisao-4/antes/)), e os testes novos no código corrigido. Saídas reais em [mutacoes.log](issue-010/local/pos-revisao-4/mutacoes.log): B1, B2, I1, I2, I3, I4 e m3 falham em 2b77c44 e passam no código corrigido; m4 passa nos dois (só faltava o teste); m5, m6 e m1 aparecem pelo código e pelo teste de então.

Código inseguro: limitado a `crates/pdf/src/sandbox.rs` (`setrlimit`, `prctl`, `close_range` e `pre_exec`) e ao alocador de `crates/pdf/src/bin/canteiro-pdf-sandbox.rs`, com justificativa em cada bloco; o crate declara `unsafe_code = "deny"` e o resto do workspace continua com `forbid`.

### Resultados locais

Objeto testado: commit `461fc589c03eab39db8b91675858e7db8d721c59`. Registros em `issue-010/local/pos-revisao-4/`, resumo em `gates.txt`, hashes em `manifest.json`. PostgreSQL 16.15 local (CI usa 17.7), reiniciado antes desta execução; Chrome for Testing 156.0.8078.80.

| Verificação | Resultado |
|---|---|
| `cargo fmt --all --check` | aprovado |
| `cargo xtask check` | aprovado |
| clippy SSR, todos os alvos, `-D warnings` | aprovado |
| clippy WASM (hydrate), `-D warnings` | aprovado |
| Suíte nativa | 252 aprovados, 0 falhas, 138 ignorados (dependem de banco ou navegador); inclui cópia segura (19) e processo isolado (5, mais 1 demonstração manual ignorada) |
| Persistência | 51 aprovados, 0 falhas |
| Aplicação | 60 aprovados, 0 falhas |
| Migração da base de desenvolvimento | aprovada (0014 aplicada) |
| HTTP | 12 aprovados, 0 falhas (ver nota) |
| `cargo xtask build` e orçamento | aprovado: WASM 1039428 de 1048576 B (sem aumento), JS 9177 de 81920 B, CSS 12781 de 61440 B |
| e2e documentos, cadastros, acesso, histórico e empresas | 1 aprovado em cada; capturas de documentos em 360 e 1280 px (interface sem mudança nesta rodada) |
| `cargo deny --locked check` | `bans`, `licenses` e `sources` aprovados; `advisories` falha com chrono e chrono-tz sem manutenção, três avisos em serde_json e um em url, os mesmos de 2b77c44 (conferido); nenhum em `lopdf`, `libc` ou `miniz_oxide` |

Nota sobre HTTP: a primeira execução teve 11 falhas por limite de tentativas (`429 rate_limited`) acumulado na base de desenvolvimento pelas execuções anteriores (`http-429.log`). A limpeza de `canteiro_auth.rate_limits` não foi feita (a tentativa pelo papel `postgres` falhou porque esse papel não existe nesta instância); a repetição, cerca de 25 minutos depois, com a janela vencida e sem mudança de código, aprovou os 12 testes (`http.log`). Na primeira execução da suíte nativa, um teste de unidade falhou por disputa de vagas de inspeção com outros testes paralelos (o teste ocupava só as vagas livres); o teste passou a ocupar todas, antes do commit testado.

### Limites que permanecem

- O processo isolado usa limites do sistema, não namespaces nem seccomp: um programa de leitura comprometido ainda pode fazer chamadas de sistema de leitura (por exemplo, abrir arquivos legíveis pelo usuário do serviço). Usuário de serviço próprio e filtro de chamadas ficam para a infraestrutura de homologação (issue 72).
- Os limites usam chamadas específicas de Linux; outro sistema não é suportado para o servidor.
- A cópia ainda contém programas de fonte, imagens, perfis ICC, funções e CMaps com os mesmos bytes, interpretados pelo leitor de quem baixa; não substitui antivírus nem leitor atualizado.
- O original de PDF continua sem rota; a assinatura externa sobre ele só é verificável por quem guardou o original. A proposta de download controlado aguarda decisão.
- Fidelidade visual e taxa de recusa com PDFs reais seguem pendentes para o piloto; execução em CI não feita nesta etapa.

## Correções pós-revisão, rodada 5

Objeto testado: commit `759ebefe8b3cb84badf648ed197f60e462789db9` (`fix: isolar e limitar a inspeção de PDF (issue 10, rodada 5)`), sobre `60662af` no ramo `claude/charming-curie-n1nhbt`. Migração nova 0015 (`document_inspection_slots`). Origem: revisão 010-fix4 (I1 a I4, m1 a m9) e diretriz da rodada 5 do responsável pelo produto. Evidências das rodadas anteriores preservadas; as novas estão em [pos-revisao-5](issue-010/local/pos-revisao-5/). Decisão 0007 atualizada (item 8 e pendência 4), **ainda pendente de confirmação do responsável pelo produto**.

| Achado | Estado em 60662af (teste novo contra o código anterior) | Correção | Teste |
|---|---|---|---|
| I1. Uma pessoa ocupava todas as vagas de inspeção; sem cota | Durante a inspeção do primeiro PDF da empresa Alfa, um segundo PDF da mesma empresa foi inspecionado e aceito junto (`Accepted`); 40 envios de PDF na mesma hora sem nenhuma recusa | No máximo 1 inspeção de PDF por empresa em todos os processos (vaga com prazo no banco, migração 0015, sem conexão presa); espera de 5 s na conclusão do envio e 1 s no serviço de tarefas, adiamento sem contar tentativa; fila do serviço de tarefas alternando empresas; cota ao abrir envio de PDF: 30 por pessoa na empresa e 120 por empresa na última hora, com trava da empresa; vagas do processo limitadas também pela memória (1 por 2 GiB) | `r5_one_inspection_per_company_and_other_companies_proceed` (segundo da Alfa em quarentena depois de 5,2 s com motivo "servidor ocupado" e 0 tentativas; Beta aceito; vaga devolvida; vaga vencida tomada; fila alternada), `r5_pdf_upload_quota_per_person_and_company`, `inspection_slots_are_one_per_company_and_expire`, `inspection_slots_follow_memory` |
| I2. Filho limitado em recursos, não em privilégios; documentação dizia "sem acesso" | Como root, o filho leu `/proc/<pai>/environ`, abriu soquete e leu arquivo do armazenamento (`environ=aberto rede=aberta arquivo=aberto`) | Com o servidor como root: `setgroups`, `setresgid` e `setresuid` para `CANTEIRO_PDF_SANDBOX_USER` (padrão 65534:65534) e `unshare(CLONE_NEWNET)`; em qualquer caso `PR_SET_NO_NEW_PRIVS` e filtro `seccomp` por lista de permissão (`seccompiler` 0.5.0 fixada); conferência na inicialização com sonda; com `CANTEIRO_ENV` diferente de `development`, API e serviço de tarefas não iniciam sem filtro, como root sem troca de usuário, ou com programa gravável por outros; documentação corrigida | `child_cannot_read_parent_environment_network_or_storage` (usuário 65534, rede própria, as três leituras negadas), `system_call_filter_blocks_environment_network_and_files` (programa de sonda: sem filtro consegue, com filtro termina por SIGSYS), `startup_check_reports_effective_isolation` |
| I3. Falha do servidor contava contra o arquivo; motivo errado; `close_range` escondia erro de `exec` | Programa apagado depois da configuração: `Failed(Crashed)` (contaria tentativa); teste da rodada 4 confirma recusa do arquivo depois de 2 falhas do leitor quebrado | Só prazo vencido (e cancelamento por prazo) conta; memória excedida continua recusa imediata; programa ausente, de outra versão, encerrado pelo sistema ou com resposta fora do formato não contam, registram o motivo próprio na auditoria, geram `tracing::error` com alvo `canteiro::alerta` e voltam em 5 minutos; descritores fechados no próprio filho, depois do `exec`, mantendo o canal de erro do `exec` | `program_removed_after_configuration_is_unavailable`, `only_deadline_counts_against_the_file`, `review4_failed_inspection_is_retried_then_refused` (reescrito: leitor que cai deixa 0 tentativas em 4 rodadas e o envio é aceito quando o leitor volta; leitor lento é recusado na terceira com motivo "inspeção não terminou no prazo") |
| I4. Pai não reconferia lista de permissão nem tipagem; versão do filho não conferida | Filho forjado devolveu cópia com cadeia em `/FontMatrix` de Type 1: aceita (`formato Ok(Pdf), entregue true`); resposta com cabeçalho de outra versão aceita | `canteiro_pdf::copy::conforms`: leitor estrito da forma canônica (`crates/pdf/src/canonical.rs`, sem o `lopdf`) e nova cópia pela mesma lista e tipagem, com bytes iguais; cabeçalho `canteiro-pdf-sandbox 2 <pacote> <compilação>` com resumo do código, das regras e do `Cargo.lock`; outra versão é falha do servidor | `r5_parent_rechecks_copy_typing`, `forged_copies_do_not_conform`, `every_copy_conforms_when_read_strictly`, `truncated_or_foreign_answers_are_failures` |
| m1. `PR_SET_PDEATHSIG` com corrida | Sem conferência do pai | PID do pai guardado antes do `fork`; depois do `prctl`, o filho sai se `getppid()` mudou; aplicado depois da troca de usuário, que o desfaria | Conferência do código; testes do processo isolado |
| m2. Neto segurando a saída prendia a vaga | Neto com a saída aberta: o pai esperou 6 s (o neto) | Leitura da resposta com prazo de 2 s depois do fim do filho; com o usuário de serviço, `RLIMIT_NPROC` 0 passa a valer como root, e o filtro impede criar processos | `grandchild_holding_output_does_not_hold_the_parent` (`Failed(Deadline)` em 3,0 s com prazo de 3 s) |
| m3. Memória sem relação com a máquina | Sem `oom_score_adj` | `oom_score_adj` 1000 no filho antes de ler a entrada; vagas por processo limitadas a 1 por 2 GiB de memória; memória documentada | `inspection_slots_follow_memory` |
| m4 e item 5 da diretriz. Nomes e textos sem conjunto fechado | Subtipo de fonte fora da norma copiado | Nomes até 127 bytes, textos até 32.767 bytes, `/Registry` e `/Ordering` imprimíveis; conjuntos fechados para subtipos de fonte e de programa, codificação base, `/BM`, intenções, espaços de cor por nome, `/SMask` por nome e funções por nome | `names_and_texts_outside_closed_sets_are_dropped` |
| m5. Soma de prazos | Prazo externo de 30 s e filho com 25 s | Prazo externo de 60 s | Conferência do código |
| m6. Mudanças durante a inspeção sem teste | Faltava o teste | Três cenários com a inspeção parada: descarte do envio em conflito, reserva vencida e retomada por outra transferência, outra versão registrada | `r5_changes_during_inspection_win` (registro recusado com "envio não aguarda mais arquivo", versão inalterada, envio parado vira conflito) |
| m7. Conflito com PDF lento nunca registrável | Sempre "servidor ocupado", sem contar | Versão do documento conferida antes de inspecionar; prazo vencido conta tentativa em transação própria; na terceira, `document_inspection_exhausted` com orientação para descartar e reenviar; mensagens próprias para servidor ocupado, prazo e leitor indisponível | `r5_conflict_registration_counts_attempts_and_checks_version_first` |
| m8. Documentação mais forte que o código | `documentos.md` linhas 28, 73, 90 e 106 e decisão 0007 item 8 | Textos corrigidos; `#![forbid(unsafe_code)]` em `copy.rs` e `canonical.rs`; `allow` só em `sandbox::limits` e no alocador do programa | Conferência dos textos |
| m9. Validação | `cargo deny` de 2b77c44 não registrado | Saídas reais de 2b77c44 e 60662af em `deny-anteriores.log` e do estado atual em `deny.log`; cada construção do teste de ampliação diz o que prova | Não se aplica |

Prova de que os testes novos falham no código anterior: worktree destacada em `60662af` com os testes novos adaptados à API de então (cópias em [antes](issue-010/local/pos-revisao-5/antes/)). Saídas reais em [mutacoes.log](issue-010/local/pos-revisao-5/mutacoes.log): os 5 testes do leitor isolado e os 3 da aplicação falham em 60662af; o teste da rodada 4 aprova em 60662af, o que confirma I3 (o leitor quebrado levava à recusa do arquivo); todos os testes novos e reescritos aprovam no código corrigido.

Código inseguro: `crates/pdf/src/sandbox.rs` (`setrlimit`, `prctl`, `getppid`, `geteuid`, `setgroups`, `setresgid`, `setresuid`, `unshare` e `pre_exec`) e o alocador de `crates/pdf/src/bin/canteiro-pdf-sandbox.rs`, com justificativa em cada bloco. O filtro de chamadas é montado e instalado pela `seccompiler`. O resto do workspace continua com `forbid`.

### Resultados locais

Objeto testado: commit `759ebefe8b3cb84badf648ed197f60e462789db9`. Registros em `issue-010/local/pos-revisao-5/`, resumo em `gates.txt`, hashes em `manifest.json`. Execução como `root` (uid 0) num contêiner com 4 processadores e núcleo Linux 6.18.44-fc-v5705, PostgreSQL 16.15 local (CI usa 17.7), Chrome for Testing 156.0.8078.80.

| Verificação | Resultado |
|---|---|
| `cargo fmt --all --check` | aprovado |
| `cargo xtask check` | aprovado |
| clippy SSR, todos os alvos, `-D warnings` | aprovado |
| clippy WASM (hydrate), `-D warnings` | aprovado |
| Suíte nativa | 264 aprovados, 0 falhas, 145 ignorados (dependem de banco ou navegador); inclui cópia segura (24) e processo isolado (10, mais 1 demonstração manual ignorada) |
| Persistência | 52 aprovados, 0 falhas |
| Aplicação | 66 aprovados, 0 falhas (suíte completa) |
| Migração da base de desenvolvimento | aprovada (0015 aplicada) |
| HTTP | 12 aprovados, 0 falhas |
| `cargo xtask build` e orçamento | aprovado: WASM 607884 de 1048576 B, JS 9190 de 81920 B, CSS 12781 de 61440 B |
| e2e documentos, cadastros, acesso, histórico e empresas | 1 aprovado em cada; interface sem mudança de tela nesta rodada (só textos de erro novos no servidor), sem novas capturas |
| `cargo deny --locked check` | `bans`, `licenses` e `sources` aprovados; `advisories` falha com 6 erros: chrono e chrono-tz sem manutenção (RUSTSEC-2026-0543 e 0555), três em serde_json (RUSTSEC-2026-0649, 0650 e 0659) e um em url (RUSTSEC-2026-0592), os mesmos de 2b77c44 e de 60662af (saídas em `deny-anteriores.log`); nenhum em `seccompiler`, `lopdf`, `libc` ou `miniz_oxide` |

### Limites que permanecem

- Troca de usuário e rede própria só acontecem com o servidor como `root`. Sem `root` (desenvolvimento comum), o filho roda com o usuário do servidor, contido pelo filtro de chamadas de sistema e pelos limites; em homologação sem `root` a conferência aceita esse estado. O filtro existe só em Linux x86_64 e aarch64.
- Esta execução foi como `root` num contêiner; não foi possível verificar aqui o servidor sem `root` com outro usuário dono do programa, nem núcleo sem `seccomp`. Fica para a homologação (issue 72).
- O usuário de serviço padrão é o `nobody` da máquina; outro serviço que também rode como `nobody` compartilharia o usuário. A orientação é um usuário dedicado.
- Encerramento pelo limitador de memória do núcleo aparece como prazo e conta tentativa contra o arquivo. Falha do servidor (inclusive filho encerrado pelo filtro) não conta e volta a cada 5 minutos sem limite de tentativas, com alerta a cada vez.
- A conferência estrita olha só o programa, não os diretórios acima dele.
- Cota (30 por pessoa e 120 por empresa por hora) e uma inspeção por empresa são valores iniciais, pendentes de confirmação do responsável pelo produto. O projeto não tem valor `production` para `CANTEIRO_ENV`; qualquer valor definido diferente de `development` é estrito.
- Continuam os limites da rodada 4 sobre o conteúdo da cópia (programas de fonte, imagens, perfis ICC com os mesmos bytes), o original sem rota e a fidelidade com PDFs reais, pendente para o piloto; execução em CI não feita nesta etapa.

## Correções pós-revisão, rodada 6

Objeto testado: árvore de trabalho sobre `f30bdb2`, registrada no commit `fix: limitar falhas e memória da inspeção de PDF (issue 10, rodada 6)` no ramo `claude/charming-curie-n1nhbt` (o identificador do commit está na mensagem de entrega e no histórico do ramo; os registros foram gerados com as mesmas fontes, antes do commit). Migração nova 0017 (`document_inspection_limits`). Origem: revisão 010-fix5 (I1 a I4, m1 a m7) e diretriz da rodada 6 do responsável pelo produto. Evidências das rodadas anteriores preservadas; as novas estão em [pos-revisao-6](issue-010/local/pos-revisao-6/). Decisão 0007 atualizada (item 8 e pendência 5), **ainda pendente de confirmação do responsável pelo produto**.

| Achado | Estado em f30bdb2 (teste novo contra o código anterior) | Correção | Teste |
|---|---|---|---|
| I1. Falha do servidor voltava sem limite, com auditoria e alerta a cada volta; filtro e `abort` indistintos | Leitor com término anormal: 8 voltas, 8 linhas de auditoria, espera fixa de 300 s em todas; `abort` e pilha esgotada terminavam com `SIGSYS` (31), como o filtro | Espera crescente (5, 15 e 45 minutos) e, depois de 3 voltas, suspensão para a operação: o envio continua em quarentena, sai da fila (`scan_available_at` infinito, `inspection_held_at`), não conta nos envios em andamento da pessoa e mostra que a falha é do servidor; o `canteiro-jobs` devolve os suspensos à fila ao iniciar com o leitor conferido. Auditoria só na primeira volta, na suspensão e na retomada; alerta agregado por motivo (primeira ocorrência e depois uma vez a cada 10 minutos, com a contagem). O filtro libera `tgkill` só com `SIGABRT` para o próprio processo, e o pai distingue filtro (`SIGSYS`), `abort` (`SIGABRT`), `SIGKILL` e outros términos | `r6_server_failures_are_limited_then_held_and_resumed` (falhas 1 a 4, esperas de 300, 900 e 2700 s, suspenso depois de 3 voltas, 2 linhas de auditoria, retomado e aceito), `abort_and_stack_overflow_are_told_apart_from_the_filter`, `exit_statuses_are_attributed_to_the_right_cause`, `repeated_alerts_are_aggregated_per_reason`, `held_uploads_leave_the_queue_and_the_person_limit` |
| I2. `SIGKILL` e memória negada pelo sistema contavam contra o arquivo | Leitor encerrado com `SIGKILL`: `Failed(Deadline)`, contado; na aplicação o arquivo foi recusado como impossível de verificar depois de 3 voltas. Com espaço de endereçamento de 160 MiB, um PDF que cabe no teto próprio virou `MemoryExceeded` (recusa) | `SIGKILL` é `Killed` (falha do servidor). O alocador do filho distingue o próprio teto (768 MiB vivos, código 86, recusa) de memória negada pelo sistema abaixo do teto (código 88, `SystemMemory`, falha do servidor). `SIGXCPU` continua prazo. `oom_score_adj` 1000 mantido e documentado: como o encerramento pelo sistema não conta mais contra o arquivo, a preferência protege banco e servidor ao custo de adiar a inspeção | `memory_denied_by_the_system_is_not_a_refusal` (`Failed(SystemMemory)`; com os limites normais o mesmo PDF é aceito), `missing_program_and_foreign_answers_are_failures` (casos `SIGKILL`, 86 e 88), `only_deadline_counts_against_the_file`, `r6_server_failures_are_limited_then_held_and_resumed` (leitor que se mata com `SIGKILL`, nunca recusado) |
| I3. Justiça só entre empresas | Durante a inspeção de um PDF da pessoa A na empresa Alfa, outro PDF dela na Beta foi inspecionado e aceito junto; 60 envios de PDF na última hora em 3 empresas e o 61º foi aceito | Vaga de inspeção por pessoa somando todas as empresas (`document_inspection_person_slots`, migração 0017), pega junto com a da empresa ou nenhuma; cota de 60 envios de PDF por pessoa por hora somando todas as empresas (além de 30 por pessoa na empresa e 120 por empresa), contada pela pessoa da sessão com trava consultiva da pessoa e depois da empresa | `r6_one_inspection_per_person_across_companies` (o da Beta em quarentena depois de 5,19 s com "servidor ocupado"; outra pessoa aceita; depois da inspeção a mesma pessoa volta a ter vaga), `r6_pdf_quota_per_person_everywhere_with_race_and_real_deadline`, `inspection_slots_are_one_per_company_and_person_and_expire`, `pdf_quota_counts_the_person_in_every_company_and_tells_when` |
| I4. Conferência no servidor sem teto de memória | Cópia de 2.000.669 bytes com 1 milhão de larguras: o pico de memória do servidor cresceu 355.988 KiB (cópia e conferência no servidor), e 352.228 KiB só na conferência | A conferência roda num segundo processo isolado, novo, com os mesmos limites (argumento `conferir`), que recebe só a cópia e responde `conforme <tamanho>` ou `recusa`; o primeiro filho deixou de conferir (fazia a cópia duas vezes no mesmo orçamento de CPU). Protocolo 3. Sonda de inicialização nos dois modos | `server_peak_does_not_grow_with_the_values_of_the_copy` (pico do servidor cresceu cerca de 4.956 KiB em 3,4 s, contra 352.216 KiB da conferência no próprio processo), `conformance_answer_and_parse_agree`, testes do filho forjado da aplicação (agora executam o leitor real no modo de conferência) |
| m1. Filho inspecionável por outros processos do mesmo usuário | Sem `PR_SET_DUMPABLE` | `PR_SET_DUMPABLE` 0 no filho, conferido por leitura, depois de `oom_score_adj` e antes do filtro; relatado na linha de isolamento; o servidor não inicia, em nenhum modo, se o filho continuar inspecionável | `startup_check_reports_effective_isolation` (`dumpable` falso), `inspectable_child_is_refused_in_every_mode` (filho que se declara inspecionável: recusado em desenvolvimento e no modo estrito), `truncated_or_foreign_answers_are_failures` (linha de isolamento sem o campo ou com valor fora de 0 e 1). Sem teste contra o código anterior: o campo não existia e o filtro impede o filho de ler o próprio estado |
| m2. Descritores herdados acima de 63 | Descritores herdados sem `O_CLOEXEC`: 40 fechado, 300 e 1000 mapeados pelo filho (`conseguiu`) | `close_range(3, u32::MAX)` depois do `exec`, ou a lista de `/proc/self/fd` em núcleo antigo; conferência da lista antes do filtro, e o filho não continua (código 87) se sobrar descritor | `inherited_descriptors_of_any_number_are_closed` (40, 300 e 1000: `falhou`) |
| m3. Rede própria e modo da conferência | Conferência estrita como root aceitou filho na rede do servidor (`own_network: false`) | Na conferência estrita com o servidor como root, sem rede própria o servidor não inicia; tabela de `documentos.md` com a ressalva; o registro de inicialização diz o modo (desenvolvimento, estrita ou `CANTEIRO_ENV` ausente) e avisa quando a API assume desenvolvimento | `strict_check_requires_own_network_as_root` |
| m4 (diretriz: renovar a vaga). Vaga de 90 s sem renovação; pedido abandonado prendia a vaga | Pedido abandonado logo depois de o banco conceder a vaga (ponto de teste acrescentado ao código anterior só para o ensaio): vaga presa com 89,5 s restantes | Vaga renovada a cada 30 s enquanto a inspeção corre, inclusive na linha bloqueante que segue depois do prazo externo; vaga marcada como pendente antes do pedido ao banco e devolvida se o pedido for abandonado | `r6_abandoned_slot_request_is_released_and_held_slot_is_renewed` (0 vagas 0,5 s depois do abandono; vaga em uso com 89,5 s restantes depois de 2,5 s) |
| m5. Funções de vaga aceitavam qualquer empresa e até 600 s | Sessão da empresa A pegou a vaga da empresa B por 600 s | Funções novas sem parâmetro de empresa nem de prazo: usam a empresa da sessão, tomam a pessoa do próprio envio da empresa da sessão e têm prazo fixo de 90 s; as antigas foram removidas | `inspection_slots_are_one_per_company_and_person_and_expire` (envio de outra empresa não pega vaga; só quem pegou renova e devolve; prazo entre 80 e 90 s; função antiga inexistente) |
| m6. Cota sem teste de corrida, sem índice, mensagem sem prazo | Mensagem "aguarde alguns minutos" | Índices `(tenant_id, created_at)` e `(created_by, created_at)`; mensagem com o momento real: "Um novo envio de PDF será aceito a partir de DD/MM/AAAA HH:MM (horário de Brasília)", calculado do envio que sai da janela | `r6_pdf_quota_per_person_everywhere_with_race_and_real_deadline` (dois envios simultâneos com uma vaga na cota: 1 aceito, 1 recusado com `document_pdf_quota`; mensagem com o horário 30 minutos à frente), `pdf_quota_counts_the_person_in_every_company_and_tells_when` (abertura em 19 a 20 minutos). A corrida na mesma empresa não falha no código anterior (a trava da empresa já existia); não foi ensaiada contra ele |
| m7. Documentação e registros | `documentos.md` 33, 99 e 101, decisão 0007 item 8 e a tabela da rodada 5 contraditórios com o código; linhas de clippy da rodada 5 vindas do cache sem aviso | Textos corrigidos em `documentos.md`, decisão 0007, `persistencia.md` e `desenvolvimento.md`. A linha I3 da rodada 5 ("encerrado pelo sistema ... não contam") fica preservada como registro daquela rodada; ela não correspondia ao código, que contava `SIGKILL` como prazo, e a correção está nesta tabela (I2). Nesta rodada a tabela de resultados diz quando um resultado veio do cache | Conferência dos textos |

Achado m4 da revisão (prazo externo de 60 s atribui ao arquivo tempo do servidor) não está na diretriz desta rodada e continua aberto: o prazo externo vencido ainda conta tentativa contra o arquivo. O custo da cópia em dobro no primeiro filho foi removido junto com I4.

Prova de que os testes novos falham no código anterior: worktree destacada em `f30bdb2` com os testes novos adaptados à API de então (cópias e diferença em [antes](issue-010/local/pos-revisao-6/antes/)). Saídas reais em [mutacoes.log](issue-010/local/pos-revisao-6/mutacoes.log): no código anterior falham os 4 testes do leitor isolado (`SIGKILL`, memória do sistema, `abort` e rede no modo estrito), o de descritores, o de pico de memória, os 4 da aplicação (falhas do servidor, vaga por pessoa, cota somada e vaga abandonada) e o da função de vaga; no código corrigido aprovam os equivalentes.

Código inseguro novo: `close_range`, `prctl(PR_SET_DUMPABLE)` e `PR_GET_DUMPABLE` em `crates/pdf/src/sandbox.rs`, com justificativa em cada bloco; o alocador do programa ganhou o código 88. O resto do workspace continua com `forbid`.

Revisão adversarial própria desta rodada: concorrência entre processos na vaga (empresa e pessoa pegas na mesma instrução, ordem fixa empresa e depois pessoa, sem ciclo de travas; a vaga da empresa é desfeita quando a da pessoa está ocupada, conferido no teste de persistência), empresa errada (funções usam só a empresa da sessão; envio de outra empresa não pega vaga; sessão de outra pessoa não vê a contagem da cota), corrida na cota (trava consultiva da pessoa e depois da empresa; teste com dois envios simultâneos), repetição (retomada do envio suspenso só uma vez; segunda chamada não acha nada), comunicação de erro (mensagens da cota e do envio suspenso em português, com motivo, consequência e o que fazer, sem nomes internos). Encontrado e corrigido durante a revisão: o teste de migração da base vazia ainda esperava 16 migrações; faltava teste para a recusa do filho inspecionável em desenvolvimento (acrescentado `inspectable_child_is_refused_in_every_mode`).

### Resultados locais

Registros em `issue-010/local/pos-revisao-6/`, resumo em `gates.txt`, hashes em `manifest.json`. Execução como `root` (uid 0) num contêiner com 4 processadores e núcleo Linux 6.18.44-fc-v5705, PostgreSQL 16.15 local (CI usa 17.7), Chrome for Testing 156.0.8078.80. Os registros foram gerados com as fontes do commit desta rodada, antes do commit.

| Verificação | Resultado |
|---|---|
| `cargo fmt --all --check` | aprovado |
| `cargo xtask check` | aprovado |
| clippy SSR, todos os alvos, `-D warnings` | aprovado, executado de novo depois da última mudança de fonte (19 s, pacotes alterados reconferidos) |
| clippy WASM (hydrate), `-D warnings` | aprovado; o registro final veio do cache (0 s): a execução anterior desta rodada conferiu `canteiro-web` em 11 s, e nada em `crates/web`, `contracts` ou `domain` mudou depois |
| Suíte nativa | 285 aprovados, 0 falhas, 160 ignorados (dependem de banco ou navegador); inclui cópia segura (26), processo isolado (14, mais 1 demonstração manual ignorada), descritores (1) e pico de memória (1) |
| Persistência | 56 aprovados, 0 falhas |
| Aplicação | 75 aprovados, 0 falhas (suíte completa) |
| Migração da base de desenvolvimento | aprovada (0017 aplicada) |
| HTTP | 13 aprovados, 0 falhas; nenhuma resposta 429, sem limpeza de limites |
| `cargo xtask build` e orçamento | aprovado: WASM 668074 de 1048576 B, JS 9177 de 81920 B, CSS 13324 de 61440 B (o aumento sobre a rodada 5 vem das telas da issue 12; esta rodada não muda `crates/web`) |
| e2e documentos, cadastros, acesso, histórico, empresas e carteira | 1 aprovado em cada; a tela não mudou de layout nesta rodada (só a explicação nova do envio suspenso, montada no servidor), sem novas capturas |
| `cargo deny --locked check` | `bans`, `licenses` e `sources` aprovados; `advisories` falha com os mesmos 6 erros da rodada 5 (chrono e chrono-tz sem manutenção, RUSTSEC-2026-0543 e 0555; serde_json RUSTSEC-2026-0649, 0650 e 0659; url RUSTSEC-2026-0592); `Cargo.lock` não mudou nesta rodada |

### Limites que permanecem

- Suspensão por falha do servidor não tem saída automática além do reinício do `canteiro-jobs` com o leitor conferido: se a causa persistir, o envio volta, falha 4 vezes de novo e é suspenso de novo. Não há recusa automática por falha do servidor; a pessoa pode reenviar o arquivo em outro envio.
- Pedido de vaga abandonado no instante em que o banco confirma a vaga, depois de a devolução já ter sido disparada, pode deixar a vaga presa até o prazo fixo de 90 s. A janela é a da confirmação da transação curta; o teste cobre o abandono depois da confirmação.
- O alerta agregado vive na memória de cada processo: cada processo do servidor e do `canteiro-jobs` alerta por conta própria, e o reinício zera a contagem.
- O prazo externo de 60 s (achado m4 da revisão) ainda conta contra o arquivo mesmo quando a demora é do servidor.
- Valores novos (60 por pessoa por hora em todas as empresas, uma inspeção por pessoa, 3 voltas) são iniciais, pendentes de confirmação do responsável pelo produto. Não há limite de criação de empresas por pessoa: a vaga e a cota por pessoa cobrem o abuso descrito na revisão sem ele.
- `PR_SET_DUMPABLE` não tem teste contra o código anterior. Troca de usuário e rede própria continuam dependentes de `root`; esta execução foi como `root` num contêiner, sem verificar servidor sem `root` com outro usuário dono do programa nem núcleo sem `seccomp`.
- Os limites das rodadas anteriores sobre o conteúdo da cópia, o original sem rota e a fidelidade com PDFs reais continuam; execução em CI não feita nesta etapa.

## Correções pós-revisão, rodada 7

Objeto testado: árvore de trabalho sobre `7c3024d`, registrada no commit `fix: tornar a suspensão da inspeção de PDF definitiva até ação do operador (issue 10, rodada 7)` no ramo `claude/charming-curie-n1nhbt` (o identificador do commit está na mensagem de entrega e no histórico do ramo; os registros foram gerados com as mesmas fontes, antes do commit). Migração nova 0020 (`document_inspection_hold`; a 0019 é da issue 13). Origem: revisão 010-fix6 (I1, I2 e m1 a m8) e a diretriz da rodada 7 do responsável pelo produto. Evidências das rodadas anteriores preservadas; as novas estão em [pos-revisao-7](issue-010/local/pos-revisao-7/). A decisão 0007 foi atualizada (item 8 e pendência 6) e **continua pendente de confirmação do responsável pelo produto**.

| Achado | Correção | Teste |
|---|---|---|
| I1. Envio suspenso voltava sozinho na inicialização do `canteiro-jobs` e em `--once`, ficava fora do limite de envios e não tinha saída | O suspenso só volta pelo comando do operador `canteiro-jobs --retomar-suspensos "<motivo>"`. O comando confere o leitor, usa a credencial de operação e grava uma linha de auditoria por envio, com o motivo e a origem, na mesma transação. A inicialização e `--once` não retomam nada. A pessoa pode descartar o suspenso (`discard_upload`, botão "Descartar este envio", só o autor, só com a inspeção suspensa, repetição segura pela chave). O suspenso conta nos 20 envios em andamento. Prazo fixo de 7 dias desde a primeira suspensão (`inspection_hold_deadline`), que a retomada não recomeça. No fim do prazo o `canteiro-jobs` encerra o envio sem inspecionar: situação "prazo encerrado", texto "não foi possível inspecionar, envie de novo", sem recusa por defeito, com aviso à pessoa, auditoria `document_inspection_expired` e arquivo apagado da quarentena. O gatilho de transições só aceita quarentena para descartado ou encerrado com o envio suspenso | `r6_server_failures_are_limited_then_held_and_resumed` (fora da fila por cerca de 604.800 s; conta 1 envio em andamento; duas rodadas de um serviço novo com leitor bom não retomam; o operador retoma 1, depois 0; aceito), `r7_held_uploads_are_discarded_by_the_person_or_expire` (pessoa de outra empresa recebe `document_unavailable`; envio aceito e quarentena sem suspensão recebem `upload_not_waiting`; descarte com repetição pela chave; encerramento no prazo com `held_expired` 1, nenhuma recusa, aviso e quarentena limpa), `held_uploads_count_wait_for_the_operator_and_expire` (persistência: contagem, descarte, motivo obrigatório, retomada auditada, prazo mantido, vencido não retomado, encerrado com hash e sem recusa), `postponed_inspection_keeps_the_upload_quarantined_with_its_attempts` (quarentena comum não vai para descartado nem encerrado: 42501), e2e de documentos com o suspenso, capturas 360 e 1280 e descarte, teste dos modos do `canteiro-jobs` |
| I2. O teste de 160 MiB não era memória negada pelo sistema; esgotar o espaço imposto virava falha do servidor | O filho registra o `RLIMIT_AS` e o que já estava mapeado antes do filtro (`VmSize`). Com memória negada, soma o mapeado pelo alocador (`mallinfo2`) ao pedido: perto do limite (passa de três quartos) sai com código 86, que conta contra o arquivo; bem abaixo, sai com código 88, falha do servidor (`memory_exit_code`) | `address_space_imposed_by_the_parent_counts_against_the_file` (espaço de 160 MiB: `MemoryExceeded`; `RLIMIT_DATA` de 160 MiB, só para teste, com espaço normal: `Failed(SystemMemory)`; limites normais: copiado), `memory_denial_is_attributed_by_what_the_allocator_mapped` |
| m1. Programa legível e usuário `nobody` | No modo estrito o programa precisa estar em 0711 (sem leitura para grupo e outros) e, como `root`, o usuário `nobody` (65534) é recusado. A janela entre o `exec` e o `PR_SET_DUMPABLE` está documentada em `documentos.md` | `startup_check_reports_effective_isolation` (binário do build recusado; cópia 0711 com usuário 65533 aceita; `nobody` recusado; 0755 recusado com "0711") |
| m2. Renovação dizia verdadeiro com uma vaga só | `document_inspection_renew` só devolve verdadeiro com as duas vagas renovadas; a aplicação registra a perda da vaga | `inspection_slots_are_one_per_company_and_person_and_expire` (vaga da pessoa tomada: renovação falsa) |
| m3. Horário da cota arredondado para baixo e da primeira cota cheia | Minuto arredondado para cima; com várias cotas cheias vale a que libera por último | `pdf_quota_shows_the_latest_reopening_rounded_up` (12:20:10 vira 12:21; empresa às 12:40:01 vira 12:41, mesmo com a da pessoa cheia antes) |
| m4. Texto do suspenso prometia retomada sozinha e dizia que não contava no limite | O texto diz que o leitor falhou repetidamente, que o envio continua em quarentena, que só a operação retoma, a data de encerramento, que o envio conta no limite e que a pessoa pode descartá-lo | `every_upload_status_explains_what_to_do`, e2e (texto conferido no navegador) |
| m5. Espera pela vaga da própria pessoa tratada como servidor ocupado, com auditoria a cada adiamento | `document_inspection_acquire` devolve o motivo; a espera da pessoa vira `Postponed::Queued`: não conta tentativa, só é registrada na chegada à quarentena, e a mensagem diz que outro PDF dela está em inspeção e que este entrou na fila | `r6_one_inspection_per_person_across_companies` (mensagem "entrou na fila"; nova rodada do serviço durante a espera; uma linha de auditoria; 0 tentativas), `inspection_slots_are_one_per_company_and_person_and_expire` (`PersonBusy` e `CompanyBusy`) |
| m6. Rede própria conferida só na inicialização | No modo estrito, como `root`, cada execução sem rede própria é `Failed(Unavailable)`, sem resposta usada | `strict_check_requires_own_network_as_root` |
| m7. Documentação e lista de suspensos para o papel de execução | `document_inspections_held` foi removida: o papel de execução, comum à API e ao `canteiro-jobs`, não lista nem retoma suspensos. Não existe papel de banco separado para o serviço de tarefas, então a restrição foi feita pela credencial de operação. Documentação corrigida em `documentos.md`, `persistencia.md`, `desenvolvimento.md` e na decisão 0007 | `held_uploads_count_wait_for_the_operator_and_expire` (chamada à função removida falha), conferência dos textos |
| m8, com o m4 da rodada 6. Prazo de dois filhos e prazo externo contado contra o arquivo | Os dois filhos dividem 25 s de relógio e 20 s de CPU: a conferência recebe o que sobrou da cópia, e sem 1 s de cada o prazo vence contra o arquivo. O prazo externo de 60 s vencido é tempo do servidor: `Server(Cancelled)`, que entra no limite de voltas do servidor e não conta contra o arquivo | `both_children_share_one_budget` (2 s + 1,5 s com 3 s de prazo: `Failed(Deadline)` em 2,007 s; com 6 s: copiado), `second_child_gets_what_the_first_left`, `inspection_deadline_and_busy_queue_postpone_and_copy_is_produced_in_time`, `only_deadline_counts_against_the_file` |

Correções de registro da rodada 6, sem apagar o texto dela:
- A linha I2 citava `memory_denied_by_the_system_is_not_a_refusal` como prova de memória negada pelo sistema. Aquele teste esgotava o espaço de endereçamento imposto pelo próprio servidor, e com isso o comportamento registrado estava errado: esgotar o limite imposto passa a contar contra o arquivo.
- A mensagem do envio suspenso não era "a mesma instrução" que a de outras falhas. Ela prometia uma retomada sozinha, que agora não existe mais.
- O alerta agregado sai na primeira ocorrência de cada motivo e, depois, na primeira ocorrência passados 10 minutos do alerta anterior. Ele não sai "uma vez a cada 10 minutos" por relógio.

Como os testes novos foram provados contra o código anterior: nesta rodada não foi usada a worktree com testes adaptados. Cada correção foi revertida isoladamente na árvore corrigida para o comportamento de `7c3024d` ou para a ausência da conferência nova. Em seguida o teste que cobre o ponto foi executado e o arquivo foi restaurado (script de mutação). As saídas reais estão em [mutacoes.log](issue-010/local/pos-revisao-7/mutacoes.log). As 12 mutações falharam (I1a a I1c, I2, m1, m2, m3, m4, m5, m6, m8a e m8b). Na primeira passagem, a mutação I1c (descarte de envio não suspenso) não falhou, porque o teste só tentava descartar um envio aceito. O teste foi corrigido para tentar também uma quarentena sem suspensão. Retirada só a conferência da aplicação, a função do banco ainda recusa (defesa dupla, o teste passa); retiradas as duas, o gatilho da 0020 recusa e o teste falha. A mutação reverte o ponto corrigido, não o commit inteiro: ela prova que o teste detecta cada comportamento antigo, não que o conjunto de `7c3024d` falharia da mesma forma.

Código inseguro novo: `mallinfo2` e `getrlimit` em `crates/pdf/src/sandbox.rs`, com justificativa no bloco. A leitura de `VmSize` é feita antes do filtro. O resto do workspace continua com `forbid`.

Revisão adversarial própria desta rodada:
- Concorrência: o operador retoma um envio por transação com `FOR UPDATE SKIP LOCKED`, e o encerramento no prazo confere situação, reserva e suspensão com a linha travada. A retomada e o encerramento simultâneos não pegam o mesmo envio, porque o operador só retoma suspenso com prazo aberto e o encerramento só age no vencido.
- Empresa errada: o descarte por outra pessoa de outra empresa recebe a mesma resposta de envio inexistente.
- Versão antiga e estado: o descarte só vale para quarentena suspensa, conferido em três camadas (aplicação, função e gatilho).
- Duplicidade: o descarte é idempotente pela chave, e a segunda retomada devolve 0.
- Comunicação de erro: os textos estão em português, com causa, consequência e o que fazer, sem nomes internos.
- Encontrado e corrigido durante a rodada: o gatilho de transições da 0009 impedia descartar e encerrar o suspenso (apareceu no teste de persistência); o teste de descarte não exercitava a quarentena sem suspensão (apareceu na mutação I1c); e o clippy apontou `map_or` identidade. A suíte completa da aplicação também apontou `r5_one_inspection_per_company_and_other_companies_proceed`, que esperava "servidor ocupado" para o segundo PDF da mesma pessoa na mesma empresa. Pela regra m5, essa espera agora é a fila da pessoa. A expectativa foi atualizada, com comentário no teste, e a vaga da empresa com outra pessoa continua conferida pelo teste de persistência (`CompanyBusy`).

### Resultados locais

Os registros estão em `issue-010/local/pos-revisao-7/`, com o resumo em `gates.txt` e os hashes em `manifest.json`. Ambiente: execução como `root` (uid 0) num contêiner com 4 processadores e núcleo Linux 6.18.44-fc-v5705, PostgreSQL 16.15 local (a CI usa 17.7) e Chrome for Testing 156.0.8078.80 completo. Os registros foram gerados com as fontes do commit desta rodada, antes do commit.

| Verificação | Resultado |
|---|---|
| `cargo fmt --all --check` | aprovado, também depois da última mudança de teste (`fmt-2.log`) |
| `cargo xtask check` | aprovado |
| clippy SSR, todos os alvos, `-D warnings` | aprovado (18 s) e de novo depois da última mudança de teste (`clippy-2.log`). Antes, uma execução tinha falhado por `map_or` identidade, já corrigido |
| clippy WASM (hydrate), `-D warnings` | aprovado. O registro final veio do cache (0 s): a execução anterior desta rodada conferiu `canteiro-web` em 6 s, e nada em `crates/web`, `contracts` ou `domain` mudou depois |
| Suíte nativa | 293 aprovados, 0 falhas, 171 ignorados (dependem de banco ou navegador). Inclui o leitor isolado (28 unitários), o processo isolado (15, mais 1 demonstração manual ignorada), os descritores (1) e o pico de memória (1) |
| Persistência | 58 aprovados, 0 falhas |
| Aplicação | 81 aprovados, 0 falhas (suíte completa, repetida). A primeira execução completa teve 80 aprovados e 1 falha (`r5_one_inspection_per_company_and_other_companies_proceed`, com a expectativa anterior a m5); o registro está em `application-primeira-execucao.log` |
| Migração da base de desenvolvimento | aprovada (0020 aplicada) |
| HTTP | 15 aprovados, 0 falhas; nenhuma resposta 429, sem limpeza de limites |
| `cargo xtask build` e orçamento | aprovados: WASM 719683 de 1048576 B (719750 na issue 13), JS 9184 de 81920 B, CSS 13730 de 61440 B |
| e2e de documentos | 1 aprovado, com o envio suspenso no navegador: texto conferido, botão com nome acessível "Descartar o envio de memorial-suspenso.pdf", descarte com "Envio descartado", sem rolagem horizontal em 360 e 1280. Capturas: `documents-held-360.png` e `documents-held-1280.png`, conferidas visualmente |
| e2e de cadastros, acesso, histórico, empresas, carteira e projetos | 1 aprovado em cada |
| Mutações (`mutacoes.log`) | 12 de 12 detectadas (I1c na repetição, com o teste corrigido) |
| `cargo deny --locked check` | `bans`, `licenses` e `sources` aprovados. `advisories` falha com os mesmos 6 erros das rodadas 5 e 6: RUSTSEC-2026-0543 e 0555 (chrono e chrono-tz sem manutenção), 0649, 0650 e 0659 (serde_json) e 0592 (url). `Cargo.lock` só ganhou `sha2` e `uuid` como dependências de teste do `canteiro-e2e`, ambas já fixadas no workspace |

### Limites que permanecem

- O prazo de 7 dias, a contagem do suspenso no limite de envios e a exigência de usuário dedicado e programa 0711 no modo estrito são valores iniciais, pendentes de confirmação do responsável pelo produto (decisão 0007, pendência 6).
- Não existe papel de banco próprio para o serviço de tarefas. A restrição "só o operador retoma" foi feita retirando a função do papel de execução e usando a credencial de operação, a mesma das migrações. Quem tiver essa credencial pode retomar sem o comando, por SQL direto. O comando é o caminho auditado.
- O descarte pela pessoa e o encerramento no prazo só valem para o suspenso. A quarentena comum continua sem descarte pela pessoa, como antes.
- O código 88 depende de `mallinfo2` (glibc). Com outro alocador de sistema, ou com memória mapeada fora do alocador depois do filtro, a atribuição pode errar para o lado da recusa do arquivo (código 86). Esse é o lado conservador para a segurança, mas pode recusar um arquivo por falta de memória da máquina.
- A janela entre o `exec` e o `PR_SET_DUMPABLE` foi documentada, não medida. Como o programa 0711 faz o núcleo tratar o processo como não inspecionável desde o início, esse comportamento também foi documentado, não testado com outro processo do mesmo usuário tentando se anexar.
- As mutações revertem cada ponto corrigido, não o commit inteiro. Elas não substituem a execução dos testes no código de `7c3024d`, que exigiria adaptar à API de então testes que dependem de funções novas.
- O alerta agregado continua na memória de cada processo. A execução foi como `root` num contêiner. Os limites das rodadas anteriores sobre o conteúdo da cópia e a fidelidade com PDFs reais continuam. A execução em CI não foi feita nesta etapa.

## Correções pós-revisão, rodada 8

Objeto testado: árvore de trabalho sobre `1c513a8`, registrada no commit `fix: corrigir a migração 0020 e os menores da revisão da rodada 7 do PDF (issue 10, rodada 8)` no ramo `claude/charming-curie-n1nhbt` (os registros foram gerados com as fontes desse commit, antes dele). Origem: revisão 010-fix7 (I1 e m1 a m6) e a diretriz da rodada 8. A própria `0020` foi corrigida por exceção registrada na [decisão 0012](../decisoes/0012-correcao-migracao-0020.md); a migração nova é a `0023_document_inspection_hold_guard.sql` (0021 e 0022, das issues 13 e 14, não foram alteradas). Evidências anteriores preservadas; as novas estão em [pos-revisao-8](issue-010/local/pos-revisao-8/).

| Achado | Correção | Teste |
|---|---|---|
| I1. A 0020 falhava em base com envio suspenso: a restrição do prazo era criada antes do `UPDATE` que preenche o prazo | A 0020 cria a coluna, preenche o prazo dos suspensos e só então cria a restrição (validada). Exceção à regra de não editar migração aplicada, com motivo, condição (nenhum ambiente além das bases locais aplicou a 0020) e procedimento na decisão 0012. O resumo da versão 20 na base de desenvolvimento foi atualizado do SHA-384 antigo para o novo, conferindo o valor antigo na mesma instrução (`checksum-desenvolvimento.log`); a base não tinha suspensos e o esquema já era o da versão corrigida. As bases de teste são criadas por teste | `hold_migration_applies_over_uploads_already_held` (aplica 0001 a 0019, grava suspensos de 8 dias e de 1 dia como a 0017 os deixava, aplica a 0020 e as seguintes; prazo igual à suspensão mais 7 dias, `scan_available_at` igual ao prazo, restrição validada, o vencido entra na fila e é encerrado, o recente não). **Com a 0020 antiga o teste falhou** (`migracao-0020-antes.log`: `PersistenceError Internal` na migração; a mesma 0020 aplicada à mão na base que ficou na versão 19 dá "check constraint document_uploads_inspection_hold_deadline ... is violated by some row") |
| m1. Com o programa 0711 o filho não conseguia gravar `oom_score_adj` | O valor 1000 é gravado pelo pai no `pre_exec`, antes da troca de usuário e da execução (herdado pelo programa), com `open`/`write`/`close` diretos. O filho lê e informa o valor na linha de isolamento (protocolo 4: `isolamento <usuário> <rede> <inspecionável> <oom_score_adj>`); no modo estrito o servidor recusa o filho sem 1000 na inicialização e em cada execução | `startup_check_reports_effective_isolation` (como root: cópia 0711 com usuário dedicado 65533 aceita com `memory_preferred: true`). Com a gravação antiga (só no filho) a mesma conferência recusou "não ficou como primeiro alvo do limitador de memória do núcleo" e o teste falhou (`mutacoes.log`). Linhas de isolamento sem o campo ou com valor fora de -1000 a 1000 são erro de protocolo (teste de análise) |
| m2. O papel de execução alterava as colunas da suspensão sem a regra | Gatilho redefinido na 0023 (o privilégio por coluna continua, porque o papel grava suspensão, descarte e encerramento). Fora da credencial de operação, recusa: retomar (tirar a marca sem descartar nem encerrar); descartar fora da sessão da pessoa autora; encerrar antes do prazo; mudar o prazo depois de definido; definir prazo sem a marca, a menos de 1 minuto ou a mais de 30 dias; marcar suspensão com 3 falhas ou menos | `held_uploads_count_wait_for_the_operator_and_expire`: nove instruções diretas com o papel de execução (retomada, prazo estendido, encerramento antes do prazo, descarte por outra pessoa, suspensão de quarentena comum sem falhas, com 31 dias, com prazo no passado, prazo sem marca) recebem 42501, e o descarte pela autora passa; o serviço de tarefas, sem pessoa na sessão, também não descarta. Nota da revisão 010-fix8: a contagem correta é de oito instruções recusadas no laço, o descarte pela autora aceito e a recusa do serviço de tarefas à parte (nove recusas no total); o texto anterior foi mantido |
| m3. Retomada sem autor, para todas as empresas e sem aviso | `--retomar-suspensos --operador "<quem>" --motivo "<motivo>" [--empresa <id>] [--envio <id>]`. Auditoria com origem `migration`, o operador e o motivo; aviso `document_inspection_resumed` à pessoa autora na saída transacional da empresa, na mesma transação; a retomada confere de novo o prazo aberto no `UPDATE` | Persistência: operador ou motivo vazios recusados; outra empresa retoma 0; envio não suspenso retoma 0; empresa e envio certos retomam 1; repetição 0; auditoria `migration` com "Operação Fictícia"; aviso com o destinatário certo; cadeia da auditoria íntegra. Aplicação: `r6_server_failures_are_limited_then_held_and_resumed` (aviso na saída transacional). `canteiro-jobs`: `only_known_modes_are_accepted` (7 combinações inválidas recusadas) |
| m4. A espera pela vaga da empresa gravava auditoria a cada adiamento | `Postponed::Busy` grava só na chegada do arquivo, como a fila da pessoa | `r5_one_inspection_per_company_and_other_companies_proceed`: vaga da empresa presa, duas rodadas do serviço de tarefas, uma linha de auditoria, 0 tentativas. Com o código antigo: 3 linhas, teste falhou (`mutacoes.log`) |
| m5. Descarte sem confirmação e sem saída para quem perdeu o ato | O botão abre uma confirmação ("O descarte é definitivo...", "Confirmar o descarte", "Manter o envio"), com foco no botão de confirmar; só a confirmação envia o comando. O descarte do próprio envio não exige Anexar documentos: empresa da sessão e vínculo vigente continuam conferidos no servidor, o envio é travado e o banco só aceita a autora. O suspenso da própria pessoa aparece na lista mesmo sem consulta à referência. Mensagem própria quando o envio deixou de estar suspenso | `r7_held_uploads_are_discarded_by_the_person_or_expire`: outra pessoa da mesma empresa com todos os atos recebe `document_unavailable` no envio da colega; depois da retirada do acesso, a editora não vê referência nenhuma, vê o próprio suspenso com descarte e o descarta. e2e de documentos: confirmação com foco, "Manter o envio" desiste sem mudar nada, "Confirmar o descarte" descarta; capturas `documents-held-confirm-360.png` e `documents-held-confirm-1280.png`, conferidas visualmente, sem rolagem horizontal |
| m6. Documentação | `documentos.md` (tabela de memória e conferência de inicialização, descarte, retomada), cabeçalho de `sandbox.rs`, `persistencia.md` (0020 corrigida, 0023, exceção), `desenvolvimento.md` (comando novo e o que o banco recusa). O texto do suspenso diz que o encerramento acontece "a partir de" a data, na próxima verificação automática | `every_upload_status_explains_what_to_do` ("a partir de"), conferência dos textos |

Correções de registro da rodada 7, sem apagar o texto dela: a revisão própria dizia que o descarte era "conferido em três camadas" e que o papel de execução "não lista nem retoma suspensos". Até a 0023, o papel de execução retomava por SQL direto; a garantia do banco passou a existir só nesta rodada. "Quem tiver essa credencial pode retomar" continua valendo para a credencial de operação.

Revisão adversarial própria desta rodada:
- Concorrência: descarte, retomada e encerramento travam a mesma linha. A retomada usa `SKIP LOCKED` e confere de novo suspensão e prazo no `UPDATE`; o descarte trava a linha antes de conferir e, se a retomada venceu, recebe a mensagem de envio que deixou de estar suspenso; o encerramento exige prazo vencido com a linha travada, e a retomada exige prazo aberto, então os dois não pegam o mesmo envio.
- Empresa errada: a retomada com `--empresa` de outra empresa devolve 0; o descarte de envio de outra empresa ou de outra pessoa tem a mesma resposta de envio inexistente; o aviso entra na saída da empresa do envio.
- Versão antiga e repetição: descarte idempotente pela chave; segunda retomada devolve 0; aviso deduplicado pela sequência da auditoria.
- Encontrado e corrigido durante a rodada: a primeira redação do gatilho comparava `canteiro.actor_id = created_by`, que dá nulo sem pessoa na sessão e deixava o serviço de tarefas descartar (o teste negativo pegou; trocado por `IS NOT DISTINCT FROM`); a retomada não conferia o prazo no `UPDATE`; o descarte de envio que deixou de estar suspenso dizia "não aguarda mais arquivo" (mensagem própria agora).
- Comunicação: textos em português, sem travessões, com consequência e o que fazer, sem nomes internos.

### Resultados locais

Registros em `issue-010/local/pos-revisao-8/`, resumo em `gates.txt` e hashes em `manifest.json`. Ambiente: root (uid 0) em contêiner, PostgreSQL 16.15 local (a CI usa 17.7), Chrome for Testing 156.0.8078.80 completo.

| Verificação | Resultado |
|---|---|
| `cargo fmt --all --check` | aprovado |
| `cargo xtask check` | aprovado |
| clippy SSR, todos os alvos, `-D warnings` | aprovado |
| clippy WASM (hydrate), `-D warnings` | aprovado |
| Suíte nativa | 304 aprovados, 0 falhas, 182 ignorados (dependem de banco ou navegador) |
| Persistência | 63 aprovados, 0 falhas |
| Aplicação | 85 aprovados, 0 falhas (suíte completa, no código final) |
| Migração da base de desenvolvimento | aprovada (resumo da 0020 atualizado; 0023 aplicada) |
| HTTP | 16 aprovados, 0 falhas; nenhuma resposta 429, sem limpeza de limites |
| `cargo xtask build` e orçamento | aprovados: WASM 753586 de 1048576 B, JS 9181 de 81920 B, CSS 14026 de 61440 B |
| e2e de documentos | 1 aprovado, com a confirmação do descarte |
| Prova contra o código anterior | migração 0020 antiga: teste falhou; m1 e m4 revertidos isoladamente: testes falharam |

### Limites que permanecem

- Com SQL direto, o papel de execução ainda pode simular as falhas do servidor e suspender uma quarentena comum, que termina descartada pela autora ou encerrada sem registro, nunca aceita sem inspeção. O operador, com a credencial de operação, continua podendo tudo.
- O nome de quem retoma é informado no comando e não é conferido contra contas do sistema; a autoridade é a credencial de operação.
- Quem perdeu o vínculo com a empresa não descarta: o suspenso termina no prazo de 7 dias.
- A preferência do limitador de memória foi conferida pelo valor lido no filho, não por um teste de falta de memória real na máquina.
- Os e2e de outras telas não foram repetidos nesta rodada (só documentos mudou na interface). A execução em CI não foi feita nesta etapa. Os demais limites da rodada 7 continuam.
- O descarte pela autora é conferido contra a pessoa definida na sessão (`canteiro.actor_id`) pela aplicação; quem controla a conexão do papel de execução consegue definir esse parâmetro por SQL direto. A conferência protege contra erro da aplicação, não contra uso indevido da credencial (acrescentado pelos achados da revisão 010-fix8).

### Achados da revisão 010-fix8

Revisão leve da rodada 8: 0 bloqueantes, 0 importantes, 2 menores. Corrigidos só em documentação e comentário, no commit da correção da revisão da issue 14:

| Achado | Correção |
|---|---|
| m1. `desenvolvimento.md` afirmava que o banco recusa, mesmo por SQL direto, o descarte por outra pessoa | O texto passa a limitar a garantia à retomada, à mudança do prazo e ao encerramento antes do prazo, e diz que o descarte é conferido contra `canteiro.actor_id`, que o papel de execução consegue definir. Limite acrescentado acima. `documentos.md` e `persistencia.md` já descreviam a regra pela sessão; `persistencia.md` ganhou a mesma ressalva |
| m2. Comentário de `keep_upload` dizia que o foco volta ao botão; a contagem "nove instruções" misturava recusas e aceite | Comentário alinhado ao código (o foco vai ao título da seção de envios). Contagem corrigida com nota na tabela da rodada 8, preservando o texto anterior |

