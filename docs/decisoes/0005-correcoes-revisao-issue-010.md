# Decisão 0005: correções da revisão adversarial da issue 10

Data: 15/12/2026. Escopo: issue 10 (documentos), após a [revisão adversarial](../validacao/ISSUE-010.md#correções-pós-revisão). Complementa a decisão [0003](0003-documentos.md).

Estas decisões são do produto. Nenhuma é atribuída ao SICOP. Em cada ponto que pedia escolha, foi adotada a opção mais restritiva, sem afrouxar requisito.

## Leitura do PDF pela sintaxe, recusando o que for ambíguo

A inspeção percorre o arquivo pela sintaxe do PDF: comentários, cadeias literais e hexadecimais e nomes são consumidos inteiros e nunca confundidos com estrutura. O dicionário de cada fluxo é o que termina no `>>` imediatamente antes de `stream`, delimitado pelo `<<` correspondente. O PDF é recusado como impossível de conferir quando:

- o dicionário do fluxo passa de 64 KiB, tem chave repetida ou valores que não fecham;
- `stream` não vem logo depois do `>>` de um dicionário de primeiro nível;
- a palavra `stream` aparece fora dos dados de um fluxo sem ter sido reconhecida como início de fluxo (por exemplo, dentro de uma cadeia de texto ou de um comentário);
- o `/Length` direto não termina exatamente no primeiro `endstream`;
- o fluxo usa dados externos (`/F`), parâmetros de decodificação indiretos ou em quantidade diferente dos filtros, preditor desconhecido ou codificação de imagem sem ser imagem declarada;
- há cadeia, dicionário ou matriz sem fim, ou fechamento solto.

Fluxo com `/Type /ObjStm`, `/N` ou `/First` é sempre tratado como fluxo de objetos e decodificado por inteiro, com o preditor PNG (10 a 15) ou TIFF (2) aplicado. Só é pulada a decodificação de imagem declarada (`/Subtype /Image`, sem `/N` nem `/First`, com `/Type` ausente ou `/XObject`): um leitor não consegue usar esse fluxo como fluxo de objetos, e os nomes longos continuam procurados nos bytes do arquivo inteiro.

Consequência: alguns PDFs legítimos com a palavra `stream` em texto visível do dicionário de informações, com `/Length` errado ou com chaves repetidas passam a ser recusados. A mensagem pede gerar o documento de novo, por exemplo imprimindo em PDF.

Alternativa descartada: corrigir apenas a procura por `obj`. Continuaria dependente de palavras soltas e da janela de 64 KiB.

## Arquivo da quarentena preso à transferência e promovido a partir dos bytes verificados

Cada transferência grava em arquivo próprio, identificado pela reserva de recebimento. O arquivo só entra na quarentena depois de conferido, com o envio travado, que a reserva ainda é dessa transferência; uma transferência vencida apaga apenas o próprio temporário. O banco registra qual transferência é dona do conteúdo (migração 0009), e esse registro não muda depois de gravado.

O objeto definitivo é gravado a partir dos próprios bytes inspecionados, com o hash conferido de novo, e não por renomeação do arquivo da quarentena. A quarentena só é apagada depois da transação confirmada. Se a gravação no banco falhar, o envio continua na situação anterior com o arquivo disponível: a transferência libera a reserva e pode ser repetida na hora, o verificador tenta de novo na próxima rodada e o conflito pode ser registrado de novo. O objeto já gravado é reaproveitado depois de conferido.

Arquivo da quarentena que não pode ser lido (ausente, alterado ou armazenamento fora do ar) conta como verificação não concluída: nunca é liberado, é tentado de novo com espera crescente e, depois de 20 tentativas, o envio é recusado com a mensagem de verificação indisponível, que pede novo envio. Antes, o motivo informado era compactação desconhecida, que não correspondia ao arquivo.

## Integridade no banco

O banco garante, também diante de instruções diretas do usuário de execução:

- a versão ativa do documento pertence ao próprio documento e tem o número registrado nele;
- envio aceito aponta para a versão criada a partir dele;
- envio de criação só produz a versão 1, e envio de substituição só produz a versão seguinte do documento indicado nele;
- documento novo nasce ativo, na versão 1 do registro, com a versão 1 ativa.

## Título e categoria permanentes

O banco recusa mudar título e categoria do documento, inclusive para o proprietário do esquema, e o usuário de execução não tem mais esse privilégio (a verificação de inicialização confere). É a decisão D5 aplicada no banco. Uma futura correção de título exigirá decisão e migração próprias, com registro do valor anterior.

## Registro de conflito passa de novo pelo verificador

Registrar um envio em conflito inspeciona e verifica de novo os bytes com o verificador configurado naquele momento. Se o verificador estiver indisponível, nada é gravado, o envio continua em conflito e a pessoa recebe a orientação de tentar mais tarde. Se a nova verificação recusar, o envio é recusado com o motivo.

## Repetição da transferência limitada

Repetir a transferência de um envio já decidido exige `Content-Length` igual ao tamanho recebido; diferente, a recusa é imediata e o corpo não é lido. A leitura para ao passar do tamanho registrado e tem prazo de 10 minutos.

## Rodada do verificador

A falha ao decidir um envio não interrompe os demais da rodada. O envio que falhou fica em quarentena e volta à fila quando vence a reserva do verificador (2 minutos). O resumo da rodada informa a quantidade de falhas.
