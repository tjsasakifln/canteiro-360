# Documentos, anexos e versões

Guia da issue 10. As decisões de produto estão em [0003](decisoes/0003-documentos.md) e, após a revisão adversarial, em [0005](decisoes/0005-correcoes-revisao-issue-010.md) e [0007](decisoes/0007-copia-segura-pdf.md) (cópia segura de PDF); a validação, em [ISSUE-010](validacao/ISSUE-010.md).

## 1. O que a pessoa vê

A tela `/documentos` lista as obras, contratos e orçamentos que a pessoa pode consultar na empresa selecionada. Para cada referência:

- **Documentos da referência:** título, categoria, formato, tamanho, versão ativa e situação (ativo ou retirado).
- **Anexar novo documento:** título, categoria, descrição desta versão e arquivo. Aparece somente para quem tem o ato "Anexar documentos" na referência. O limite e os formatos aceitos ficam escritos acima do formulário.
- **Transferência:** barra de progresso com percentual. Se a conexão cair, a tela mantém os campos e oferece enviar o arquivo de novo pelo mesmo envio, sem duplicar.
- **Recusa:** a mensagem explica o motivo (extensão que não corresponde ao conteúdo, PDF que não pode ser lido ou copiado com segurança, proteção por senha, arquivo danificado, tipo não permitido, arquivo idêntico à versão ativa) e o que fazer. Título, categoria e descrição continuam preenchidos.
- **Seus envios em andamento ou não aceitos:** envios recusados, em verificação ou em conflito, com a explicação de cada um.
- **Versões:** todas as versões, com autor, datas, descrição, tamanho e hash SHA-256. A versão ativa é marcada. Baixar entrega o arquivo como anexo; imagens têm "Ver prévia".
- **Cópia segura de PDF:** todo PDF aceito vira uma cópia regravada só com as páginas (seção 7). A mensagem de aceite, o texto acima do formulário e cada versão em PDF avisam que scripts, anexos, formulários, ligações, comentários e marcadores ficam de fora e que assinaturas digitais embutidas no PDF não valem na cópia. Quando o arquivo enviado tinha marcações de revisão (comentários, nuvens, carimbos, destaques, desenhos à mão) ou assinaturas embutidas, a mensagem de aceite diz quantas eram e que não aparecem nem valem na cópia; a contagem fica no histórico da versão. O aviso por e-mail de aceite menciona a cópia segura só quando o arquivo é PDF. A versão mostra o SHA-256 do original enviado e o da cópia, que é o arquivo baixado. PDF registrado antes da cópia segura aparece sem o botão Baixar, com orientação para enviar de novo como nova versão.
- **Nova versão:** mantém a anterior. Se outra pessoa registrar uma versão enquanto o arquivo era enviado, o envio fica em conflito: a pessoa compara com a versão ativa e escolhe registrar como versão seguinte ou descartar.
- **Assinaturas externas:** registro de quem assinou, função, data, versão e hash. A tela informa que a assinatura não é aprovação interna, não foi verificada pelo sistema e, quando for de versão anterior, que não se aplica à versão ativa.
- **Retirar documento:** definitivo, com motivo. As versões continuam disponíveis para consulta.

## 2. Ciclo do envio

```
aberto -> recebendo -> (recusado | em quarentena | conflito | aceito)
aberto/recebendo -> expirado (30 min) ; conflito -> aceito | descartado
```

1. `start_upload` registra o envio com título, categoria, descrição, nome e tamanho declarado, conferindo sessão, empresa, versão do contexto, ato de anexar e, para nova versão, a versão esperada do documento. Aceita `Idempotency-Key`: a mesma chave com os mesmos dados devolve o mesmo envio; com dados diferentes, recusa.
2. O arquivo vai por `PUT` no endereço devolvido, com origem, CSRF e `Content-Length` igual ao declarado. O servidor reserva o envio para esta transferência (10 minutos), grava em área temporária privada com nome próprio da transferência, calcula SHA-256 enquanto recebe e para ao passar do limite. Transferência interrompida apaga o temporário e reabre o envio. Terminada a transferência, o envio é travado e a reserva conferida; só então o arquivo entra na quarentena, em `quarantine/{empresa}/{envio}.{transferência}`. Transferência com reserva vencida apaga o próprio arquivo e recebe "envio não aguarda mais arquivo", sem tocar o arquivo de outra transferência. Repetir a transferência de envio já decidido exige o mesmo tamanho recebido e devolve a situação quando o conteúdo é o mesmo.
3. Com o arquivo completo, o servidor identifica o formato pelos bytes e confere a extensão. Para PDF, confere cabeçalho e final, gera a cópia segura num processo isolado e limitado (seção 7) e passa a cópia pela verificação estrutural, no processo isolado e de novo no servidor; se a cópia for recusada, o arquivo é recusado. O verificador de segurança examina o original e a cópia. Toda a inspeção tem prazo de 30 segundos e orçamento de passos; no máximo de 1 a 4 inspeções correm ao mesmo tempo, e a espera por vaga dura no máximo 5 segundos. A inspeção roda sem transação aberta e sem conexão do banco emprestada: o servidor lê e reserva o envio, devolve a conexão, inspeciona, e só então abre nova transação, trava o envio e confere de novo situação e reserva antes de gravar. Recusa apaga o arquivo; o banco guarda nome, tamanho, hash e motivo.
   Servidor ocupado (sem vaga em 5 segundos), processo isolado que não termina no prazo, que é encerrado pelo sistema ou que responde fora do formato não recusam o arquivo: ele fica em quarentena com o motivo no histórico e volta a ser inspecionado pelo `canteiro-jobs` com espera crescente. Depois de 3 inspeções sem conclusão, o arquivo é recusado como impossível de verificar com segurança. Memória acima do limite no processo isolado é recusa imediata, porque depende só do arquivo.
4. Aprovado, o direito de anexar do autor é conferido de novo. Para nova versão, a versão do documento precisa continuar a esperada; senão, conflito. Arquivo idêntico à versão ativa é recusado.
5. Os bytes inspecionados são gravados em `objects/{empresa}/{hash}`, com o hash conferido de novo; para PDF, a cópia segura também é gravada em `objects/{empresa}/{hash da cópia}`. Documento, versão (com os dois hashes) e auditoria são gravados na mesma transação. A cópia da quarentena só é apagada depois da transação confirmada. Se algo falhar antes, nada é registrado, a reserva é liberada e o mesmo envio aceita nova transferência na hora; o objeto já gravado é reaproveitado. Sem conteúdo verificado não existe documento nem versão.

Verificador indisponível mantém o arquivo em quarentena. O processo `canteiro-jobs` reexamina com espera crescente e recusa depois de 20 tentativas; quando decide, avisa o autor pela saída transacional da issue 9. Arquivo da quarentena que não pode ser lido conta como verificação não concluída, nunca como defeito do arquivo. A falha de um envio não interrompe os demais da rodada; o envio volta à fila quando vence a reserva do verificador.

Registrar um envio em conflito inspeciona e verifica de novo os bytes com o verificador configurado naquele momento. Com o verificador indisponível, nada é gravado e o envio continua em conflito.

## 3. Entrega de arquivos

`issue_link` gera um endereço `/api/documentos/arquivo/{versão}.{modo}.{expira}.{assinatura}` válido por 120 segundos. A assinatura HMAC inclui versão, empresa, sessão, modo e prazo; empresa e sessão não aparecem no endereço. Em cada acesso o servidor confere de novo sessão, empresa selecionada, direito de consulta na referência exata, versão disponível e hash do arquivo entregue. O arquivo entregue é a cópia segura, no caso de PDF, ou a própria imagem enviada; o original de um PDF não tem rota de entrega. Versão em PDF sem cópia (registrada antes da migração 0012) não recebe endereço: o servidor responde que o arquivo precisa ser enviado de novo. Qualquer falha responde 404 com a mesma mensagem, inclusive para identificador de outra empresa; endereço vencido responde 410.

Cabeçalhos de toda resposta de arquivo:

| Cabeçalho | Valor |
|---|---|
| `Content-Type` | Decidido pelo servidor a partir do formato verificado: `application/pdf`, `image/png` ou `image/jpeg` |
| `Content-Disposition` | `attachment` para download e para qualquer PDF (a cópia segura não tem prévia na página); `inline` somente na prévia de imagem. Nome em ASCII e em `filename*` UTF-8 |
| `X-Content-Type-Options` | `nosniff` |
| `Content-Security-Policy` | `sandbox; default-src 'none'` |
| `Cross-Origin-Resource-Policy` | `same-origin` |
| `Cache-Control` | `no-store` (definido para todas as respostas do servidor) |

Envios recusados, em quarentena, em conflito ou abandonados não têm versão; nenhum endereço os entrega. O identificador de envio só serve para transferir o conteúdo, nunca para ler.

## 4. Armazenamento e configuração

| Variável | Uso |
|---|---|
| `CANTEIRO_OBJECT_ROOT` | Caminho absoluto de diretório privado (0700) para arquivos. Subpastas `tmp`, `quarantine` e `objects` são criadas com 0700 e os arquivos com 0600. Sem a variável, a tela informa que envios e downloads estão suspensos |
| `CANTEIRO_DOCUMENT_SCAN` | `structural` (padrão) ou `unavailable`, que mantém tudo em quarentena para ensaio da falha do verificador |

API e `canteiro-jobs` precisam da mesma raiz. Cada leitura confere o SHA-256 do arquivo guardado; divergência é auditada e o arquivo não é entregue.

No banco (migrações 0007, 0009 e 0012): versões e assinaturas são permanentes; a versão ativa pertence ao próprio documento e tem o número registrado nele; envio aceito aponta para a versão criada a partir dele; envio de criação só produz a versão 1; título e categoria não mudam; a transferência dona do conteúdo, registrada no envio, não muda. Envios anteriores à migração 0009 usam o caminho antigo da quarentena, `quarantine/{empresa}/{envio}`. A migração 0012 acrescenta à versão o hash, o tamanho e a chave da cópia segura: os três juntos, só para PDF, com a chave derivada do hash e da empresa. Toda versão nova em PDF precisa ter cópia; a regra não é aplicada às versões já registradas (restrição `NOT VALID`).

## 5. Auditoria

Eventos gravados na cadeia da issue 9: envio iniciado, quarentena, conflito, recusa (com motivo), envio descartado, versão aceita (com o hash da cópia segura, quando houver), assinatura registrada, documento retirado, download e prévia (com o hash do arquivo entregue e o do original) e falha de integridade. Decisões tomadas pelo trabalho em segundo plano têm origem automática. O relatório `/historico` mostra esses eventos com rótulos em português.

## 6. Limites conhecidos

- O verificador estrutural e a cópia segura não substituem antivírus. A cópia ainda contém programas de fonte e imagens, que o leitor de PDF interpreta.
- A leitura do PDF original pela biblioteca não tem limite próprio de memória nem pode ser interrompida no meio; por isso ela roda só no processo isolado, que o servidor encerra no prazo e que o sistema limita em memória e processador. Um arquivo que esgota esses limites não afeta o servidor nem outros envios.
- Assinaturas digitais embutidas, anotações (inclusive aparência de campos preenchidos e carimbos), ligações, marcadores e conteúdo opcional não existem na cópia. Conteúdo opcional oculto no original passa a aparecer.
- Se a gravação no banco falhar depois da gravação do objeto e o envio for abandonado, o objeto fica sem referência; não é alcançável por endereço, mas ocupa espaço até uma limpeza futura. Se o banco ficar inacessível no momento de desfazer uma tentativa, o arquivo dela fica na quarentena sem referência pelo mesmo motivo.
- Não há correção de título ou categoria (decisão D5); o banco impede a alteração.
- A cópia recusa alguns PDFs legítimos por cautela (seção 7). A fidelidade visual da cópia com PDFs reais de cada gerador ainda precisa ser medida no piloto.
- Vínculo direto ao orçamento, à revisão e à aprovação chega com essas entidades nas próximas issues.

## 7. Cópia segura de PDF

Decisão [0007](decisoes/0007-copia-segura-pdf.md) (D9, pendente de confirmação do responsável pelo produto). O arquivo baixado nunca é o PDF enviado. O original é lido com um leitor completo (biblioteca `lopdf`, em Rust, versão fixada), que entende `/Length` indireto, fluxos de objetos, tabelas em fluxo e tabelas danificadas, e um PDF novo é escrito só com o que é preciso para exibir as páginas. Nada é procurado para ser retirado: o que não está na lista abaixo simplesmente não é copiado, e o que está só é copiado com o tipo de valor que a norma prevê para a chave.

### Processo isolado

A leitura, a cópia e a primeira verificação rodam no programa `canteiro-pdf-sandbox` (crate `crates/pdf`, em Rust), iniciado pelo servidor e pelo `canteiro-jobs` a cada PDF. O original entra pela entrada padrão; a resposta sai pela saída padrão num formato próprio com versão (`canteiro-pdf-sandbox 1`, seguido de `copia <tamanho> <marcações> <assinaturas>` e dos bytes, ou de `recusa <motivo>`). O servidor confere tamanho e formato da resposta, lê no máximo 50 MiB mais o cabeçalho e verifica a cópia de novo antes de usá-la.

| Limite do processo isolado | Valor |
|---|---|
| Ambiente | Vazio (`env_clear`), diretório `/`, sem descritores herdados além de entrada, saída e erro (erro descartado), sem acesso ao banco, às chaves ou ao armazenamento |
| Memória | Espaço de endereçamento de 1,5 GiB pelo sistema (`RLIMIT_AS`); o próprio programa encerra com código 86 ao passar de 768 MiB em uso, o que vira recusa do arquivo |
| Processador | 20 segundos de CPU (`RLIMIT_CPU`) e 25 segundos de relógio; no prazo, o servidor encerra o processo e espera o fim dele |
| Arquivos e processos | Não cria arquivos (`RLIMIT_FSIZE` 0), não gera despejo de memória, não cria processos (`RLIMIT_NPROC` 0), no máximo 16 descritores, morre junto com o processo pai e não ganha privilégios (`PR_SET_NO_NEW_PRIVS`) |

O programa fica ao lado do executável do servidor (gerado por `cargo xtask build`) ou no caminho absoluto de `CANTEIRO_PDF_SANDBOX`; sem ele, o servidor não inicia. O código inseguro necessário para aplicar os limites está em `crates/pdf/src/sandbox.rs` e no alocador do programa, com a justificativa de cada bloco; o resto do projeto continua proibindo código inseguro.

| Copiado | Por quê |
|---|---|
| Catálogo com `/Type` e `/Pages`; árvore de páginas achatada num nó | Único caminho até as páginas. Nada mais do catálogo é necessário para exibi-las |
| Página: `/MediaBox`, `/CropBox`, `/Rotate`, `/Resources`, `/Contents`, `/Group` | Tamanho, recorte, rotação, recursos e desenho da página; `/Group` muda as cores com transparência. Atributos herdados da árvore são copiados para cada página |
| Recursos: `/Font`, `/XObject`, `/ExtGState`, `/ColorSpace`, `/Pattern`, `/Shading`, `/ProcSet` | Tudo o que os operadores de desenho referenciam por nome |
| Fontes (simples, Type 3, compostas e CID), descritores, programas de fonte, codificações, `/ToUnicode` | Desenho e cópia do texto |
| Imagens e formulários XObject, máscaras, grupos de transparência | Conteúdo visual. Sem `/OC` (conteúdo opcional), `/Ref` (outro arquivo), `/Metadata` e `/OPI` |
| Estados gráficos, espaços de cor, perfis ICC, padrões, sombreamentos e funções | Cores, transparência e preenchimentos, só com as chaves que a norma usa para desenhar |

Valores tipados: cada chave copiada tem um tipo esperado, e valor de outro tipo é descartado (com a chave). Exemplos: `/FontMatrix` só é copiada em fonte Type 3 e só como matriz de 6 números; `/Widths` só com números; `/BBox`, `/FontBBox` e `/MediaBox` só como retângulo de 4 números; `/Differences` só com inteiros e nomes; `/W` de fonte CID só com inteiros e matrizes de inteiros; nomes como `/BaseFont`, `/Subtype` e `/Filter` só como nomes; textos como `/FontFamily` e `/Registry` só como cadeias. Assim, uma cadeia colocada em `/FontMatrix` (falha do pdf.js CVE-2024-4367, que executava código a partir desse valor) não chega à cópia.

Não copiado: anotações (ligações, comentários, carimbos e aparência de campos), `/AA`, `/OpenAction`, `/Names` (inclusive JavaScript e arquivos incorporados), `/AcroForm`, `/XFA`, `/Outlines`, `/Metadata` (XMP), `/Info`, `/StructTreeRoot`, `/OCProperties`, `/Properties`, XObject PostScript, mídia, 3D e assinaturas digitais.

Forma da cópia: cabeçalho `%PDF-1.7`, objetos numerados de 1 em diante, uma única tabela de referências clássica, `/Length` inteiro e direto, cadeias em hexadecimal, nenhum comentário além do cabeçalho e de `%%EOF`, nenhum fluxo de objetos nem tabela em fluxo. Copiar a cópia dá exatamente a mesma cópia.

Dados de fluxo:

| Situação | Resultado |
|---|---|
| Fluxo que não é imagem (conteúdo, fonte, função, perfil, CMap) | Decodificado (Flate, LZW, ASCIIHex, ASCII85, RunLength, com preditor), com limite total de 64 MiB expandidos, e gravado de novo com Flate |
| Imagem sem filtro, só com Flate ou com um único filtro de imagem (DCT, JPX, CCITTFax, JBIG2) | Copiada como está, com parâmetros de decodificação filtrados |
| Imagem só com outros filtros gerais | Decodificada e gravada de novo com Flate |
| Imagem com `ASCIIHexDecode` seguido de um filtro de imagem | Hexadecimal decodificado; filtro de imagem mantido com os mesmos bytes |
| Filtro geral junto com filtro de imagem, filtro de imagem em fluxo que não é imagem, dados externos (`/F`), filtro desconhecido ou dados que não decodificam | Recusado |
| Dados gravados que contêm por acaso uma palavra de estrutura (`obj`, `stream`, `trailer`...) ou um nome ativo | Gravados em hexadecimal (`/ASCIIHexDecode` antes dos demais filtros), para que nenhum leitor os confunda com estrutura |

O que passa para a cópia com os mesmos bytes (depois de decodificado e recompactado, sem interpretação do conteúdo):

| Conteúdo | Por que fica | Risco que permanece |
|---|---|---|
| Programas de fonte (TrueType, CFF, Type 1, OpenType) | O texto não se desenha sem eles; converter fontes exigiria reescrever o desenho | Falhas no interpretador de fontes do leitor |
| Imagens JPEG, JPEG 2000, CCITT e JBIG2 | São o próprio conteúdo da prancha ou foto; decodificar e regravar perderia qualidade e tamanho | Falhas nos decodificadores de imagem do leitor |
| Perfis de cor ICC | Mudam as cores impressas | Falhas no leitor de perfis |
| Funções (inclusive as de tipo 4, em linguagem PostScript restrita) | Sombreamentos e transferências de cor | Falhas no interpretador de funções |
| CMaps e `/ToUnicode` | Codificação e cópia do texto | Falhas no leitor de CMaps |
| Conteúdo das páginas | O desenho da página | Falhas no interpretador de operadores |

Esses dados são interpretados pelo leitor de quem baixa. A cópia elimina o conteúdo ativo previsto na norma (scripts, ações, anexos, formulários), não falhas de programa dos leitores; por isso a cópia não substitui antivírus nem atualização do leitor (seção 6).

Recusas próprias da cópia: proteção por senha (`/Encrypt`), arquivo que o leitor não abre, sem páginas, ciclo na árvore de páginas, mais de 10.000 páginas, mais de 40.000 fluxos copiados (4 por página no limite de páginas, o mesmo limite da verificação), mais de 400.000 objetos copiados, aninhamento acima de 32 níveis, orçamento de 40 milhões de passos esgotado e cópia maior que 50 MiB. O tamanho da cópia é contado enquanto ela é montada (inclusive o de valores repetidos por referência) e de novo durante a gravação, então uma cópia grande demais é recusada antes de ocupar memória; o custo em passos é proporcional ao tamanho dos valores copiados. O motivo mostrado é "estrutura ou compactação fora do padrão, danificada ou grande demais para ser verificada com segurança" (ou proteção por senha), com orientação de gerar o documento de novo pela opção de salvar como PDF do editor ou do navegador.

### Verificação estrutural da cópia

A cópia passa pela verificação estrutural das decisões D2 e 0005, como defesa em profundidade: se ela recusar a cópia, o arquivo é recusado. A verificação lê a sintaxe do PDF sem executar nada; comentários, cadeias e nomes são consumidos inteiros. Ela não prova que nenhum leitor enxergaria outra estrutura no arquivo (as rodadas 1 a 3 da revisão mostraram leitores com modos de recuperação que ela não acompanha); por isso a garantia principal é a cópia, e a verificação confere que a cópia tem a forma esperada. Do original, só cabeçalho e final (`%%EOF` sem dados depois) são conferidos por ela.

Estrutura exigida:

- Cada objeto `N G obj ... endobj` fica no nível superior do arquivo, fora de dicionário, matriz ou outro objeto.
- O dicionário de cada fluxo é o que fecha com `>>` logo antes de `stream`; o que ele declara decide a decodificação.
- `/Length` é inteiro direto. Os dados terminam exatamente nele; depois vem só um fim de linha e `endstream`.
- As palavras de estrutura (`N G obj`, `endobj`, `stream`, `endstream`, `xref` e `trailer`) só podem aparecer onde a leitura as reconheceu, nunca dentro de dados brutos de fluxo, de cadeia ou de comentário, nem nos dados decodificados de fluxo de objetos. Nos dados decodificados de outros fluxos (texto da página, fontes, imagens) elas não são procuradas: ali são texto ou binário, nunca estrutura, e uma página com o texto "trailer de obra" é aceita.
- Cada entrada de tabela de referências aponta exatamente para o início de um objeto reconhecido, com o mesmo número e geração. `startxref`, `/Prev` e `/XRefStm` apontam para uma tabela reconhecida. Mais de 256 tabelas são recusadas; a conferência usa conjuntos e tem custo linear.
- A leitura tem orçamento de 30 milhões de itens e consulta o pedido de cancelamento periodicamente.

Os nomes ativos da decisão D2 continuam procurados na cópia, nos objetos, nos fluxos decodificados e, os longos, nos bytes do arquivo inteiro. Na prática eles não aparecem, porque a lista de permissão não os copia; a busca fica como segunda barreira.

| Nomes | Motivo |
|---|---|
| `JavaScript`, `JS` | Código executável |
| `OpenAction`, `AA` | Ações automáticas ao abrir o arquivo, a página ou um campo |
| `Launch` | Abre programa ou arquivo externo |
| `EmbeddedFile`, `EmbeddedFiles`, `FileAttachment`, `EF` | Arquivo incorporado |
| `GoToE` | Salto para documento incorporado |
| `RichMedia`, `RichMediaExecute`, `Screen`, `Rendition`, `MediaClip`, `Movie`, `Sound` | Mídia incorporada e as ações que a reproduzem |
| `3D`, `3DD`, `U3D`, `PRC`, `OnInstantiate`, `GoTo3DView` | Modelo 3D, que pode trazer JavaScript próprio |
| `XFA`, `SubmitForm`, `ImportData` | Formulário XFA, envio e importação de dados de formulário |
| `Encrypt` | Proteção por senha (recusa própria) |

As chaves curtas (`JS`, `AA`, `EF`, `3D`, `3DD`, `U3D`, `PRC`) são procuradas só em texto de objetos e em fluxos de objetos decodificados; dados decodificados de outros fluxos (fontes, imagens, conteúdo) são tratados como binários e não disparam a busca por chaves curtas.

Consequência: PDFs com `/Length` indireto, fluxos de objetos e tabelas em fluxo (Apple, LibreOffice, cairo, Ghostscript) passam a ser aceitos, porque a cópia não os tem. Continuam recusados os arquivos que o leitor não abre, os protegidos por senha e os que excedem os limites. O impacto real e a fidelidade visual da cópia precisam ser medidos no piloto (pendência registrada na decisão 0007).
