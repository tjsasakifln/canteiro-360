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
