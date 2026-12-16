# Decisão 0007: PDF entregue como cópia segura regravada por lista de permissão (D9)

Data: 16/12/2026. Situação: **adotada como padrão conservador, pendente de confirmação do responsável pelo produto.** Origem: revisão da rodada 2 da issue 10 (achados B1, I1, I2, m1 a m3), registrada em [ISSUE-010](../validacao/ISSUE-010.md#correções-pós-revisão-rodada-3). Substitui, como garantia contra conteúdo ativo, a abordagem de "detectar e recusar" das decisões [0003](0003-documentos.md) (D2) e [0005](0005-correcoes-revisao-issue-010.md); a verificação estrutural continua, agora aplicada à cópia.

## Contexto

Três rodadas seguidas de verificação estrutural do arquivo enviado foram contornadas. A última construção (B1 da revisão 010-fix2) usa a reconstrução da tabela de referências do pdf.js, que procura objetos por expressão regular e enxerga cabeçalhos escondidos em comentários e cadeias. Um verificador que tenta prever como cada leitor lê um arquivo ambíguo não tem fim: cada leitor tem modos de recuperação próprios, e alguns têm código fechado. Ao mesmo tempo, as regras para fechar essas brechas passaram a recusar PDFs comuns (I2): `/Length` indireto aparece nos arquivos gerados por Apple (macOS e iPhone), LibreOffice, cairo e Ghostscript, o que bloquearia a jornada de envio de documentos.

## Decisão

1. **O arquivo entregue nunca é o original.** Todo PDF aceito é lido por um leitor completo (biblioteca `lopdf` 0.48.0, Rust puro, licença MIT, versão fixada no workspace) e regravado do zero, só com o que é necessário para exibir as páginas. O original fica guardado no armazenamento, com hash registrado na versão, sem nenhuma rota de entrega.
2. **Lista de permissão.** A partir de `/Root` só a árvore `/Pages` é percorrida. São copiados: páginas (`/MediaBox`, `/CropBox`, `/Rotate`, `/Resources`, `/Contents`, `/Group`, com atributos herdados resolvidos e a árvore achatada), conteúdo, recursos (`/Font`, `/XObject`, `/ExtGState`, `/ColorSpace`, `/Pattern`, `/Shading`, `/ProcSet`), fontes e seus programas, imagens e formulários XObject, estados gráficos, espaços de cor, padrões, sombreamentos e funções, cada um só com as chaves que a norma usa para desenhar. A lista exata, com o motivo, está em `crates/application/src/pdf_copy.rs` e em [documentos.md](../documentos.md#7-cópia-segura-de-pdf).
3. **Tudo o mais é descartado**, sem precisar ser reconhecido: anotações (inclusive ligações, comentários e aparência de campos), `/AA`, `/OpenAction`, `/Names`, `/AcroForm`, `/XFA`, JavaScript, arquivos incorporados, mídia, 3D, `/Outlines`, metadados XMP, `/Info`, conteúdo opcional (`/OC`, `/Properties`), estrutura de acessibilidade, XObject PostScript e formulários de referência externa (`/Ref`).
4. **Saída canônica.** Cabeçalho `%PDF-1.7`, objetos numerados em sequência, uma única tabela de referências clássica, `/Length` direto, cadeias em hexadecimal, nenhum comentário além do cabeçalho e de `%%EOF`, nenhum fluxo de objetos nem tabela em fluxo. Fluxos que não são imagem são decodificados (limite total de 64 MiB) e compactados de novo; imagens sem filtro, só com Flate ou com um filtro de imagem são copiadas como estão.
5. **Defesa em profundidade.** A cópia passa pela verificação estrutural existente (decisão 0005). Se a cópia for recusada, o arquivo é recusado. O verificador de segurança (assinatura de teste) examina o original e a cópia.
6. **Recusas.** PDF protegido por senha (`/Encrypt`), arquivo que o leitor não consegue abrir, sem páginas, com ciclo na árvore de páginas, com mais de 10.000 páginas, com dados externos (`/F`) ou combinação de filtro geral com filtro de imagem, e cópia maior que 50 MiB.
7. **Recursos limitados.** Orçamento de passos na cópia (40 milhões) e na verificação (30 milhões de itens léxicos), cancelamento cooperativo consultado periodicamente, prazo de 30 segundos por inspeção (passado o prazo, o envio é recusado e o trabalho recebe pedido de cancelamento) e no máximo de 1 a 4 inspeções ao mesmo tempo no processo, conforme os processadores disponíveis. A permissão de inspeção só é devolvida quando o trabalho termina de fato, de modo que leituras presas não se acumulam. Os laços quadráticos apontados em I1 (apontadores contra tabelas e chaves repetidas) passaram a usar conjuntos, com limite de 256 tabelas.
8. **Versões anteriores.** PDF registrado antes desta decisão não tem cópia e não pode ser baixado; a tela pede novo envio como nova versão. Não há conversão automática retroativa.

## Consequências para a pessoa

- A mensagem de aceite, o texto acima do formulário e a lista de versões dizem que o PDF foi convertido para uma cópia segura, só com as páginas, e que **assinaturas digitais embutidas no PDF não valem na cópia**: os bytes são outros, e a assinatura criptográfica do original não confere. Quem precisa do arquivo assinado guarda o original consigo. O registro de assinatura externa (D7) continua referindo o hash do arquivo enviado (o original), e a tela mostra os dois hashes.
- Ligações clicáveis, comentários, carimbos e campos de formulário preenchidos (que são anotações) não aparecem na cópia. Para manter um formulário preenchido visível, a orientação é imprimir em PDF antes de enviar. Achatar aparências de anotações nas páginas fica como possível evolução, com decisão própria.
- PDF com conteúdo ativo deixa de ser recusado: é aceito sem esse conteúdo. Recusas por estrutura passam a ser raras (arquivo ilegível, senha, limites).

## Alternativas consideradas

- **Continuar detectando e recusando** (rodadas 1 a 3): descartada; a equivalência com todos os leitores não pode ser garantida, e o custo em recusas indevidas é alto (I2).
- **Escrever com o próprio `lopdf`:** descartada a escrita da biblioteca, que grava comentário de bytes altos no cabeçalho e não oferece saída sem comentários sem converter imagens para hexadecimal. A leitura usa `lopdf` (modo tolerante, que também reconstrói tabelas danificadas; isso é seguro porque só o grafo alcançável de páginas é copiado). A escrita é própria, curta e testada.
- **Converter para imagem ou PDF/A com programa externo (Ghostscript, qpdf, MuPDF):** descartada nesta etapa; a regra do projeto exige lógica em Rust, e programas externos trariam outra superfície de ataque e outra licença.
- **Achatar anotações nas páginas:** adiada (ver consequências).

## Pendências para o responsável pelo produto

1. Confirmar a perda das assinaturas digitais embutidas e das anotações na cópia.
2. Confirmar que PDFs registrados antes desta decisão ficam sem download até novo envio.
3. Medir no piloto, com PDFs reais autorizados, a taxa de recusa e a fidelidade visual da cópia por gerador (Word, LibreOffice, Chrome, Apple, Ghostscript, digitalizadores). Os testes desta rodada usam arquivos fictícios montados no estilo de cada gerador, não arquivos reais.
