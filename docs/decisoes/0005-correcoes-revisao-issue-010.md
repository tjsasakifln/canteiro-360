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

**Correção desta seção (rodada 2, 16/12/2026):** a leitura acima não fechou o ataque B1. A revisão da correção mostrou duas construções que continuavam aceitas com JavaScript em fluxo de objetos comprimido: o fluxo de objetos inteiro dentro dos dados brutos de outro fluxo (sem filtro ou imagem declarada), alcançado por deslocamento da tabela de referências; e `/Length` indireto cobrindo dados além do primeiro `endstream`, com o restante escondido em comentário ou cadeia. A justificativa sobre imagem declarada valia para o fluxo, não para bytes dentro dele alcançados por deslocamento. A regra que vale agora está em "Inspeção estrutural do PDF (rodada 2)" abaixo.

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

## Inspeção estrutural do PDF (rodada 2)

Data: 16/12/2026. Origem: [revisão da correção](../validacao/ISSUE-010.md#correções-pós-revisão-rodada-2), achados B1a, B1b e nomes de D2.

Em vez de acrescentar casos a uma lista de padrões proibidos, a inspeção passa a exigir uma estrutura sem as ambiguidades conhecidas. (Correção da rodada 3: a redação anterior dizia "a única que um leitor pode usar"; a inspeção não prova isso. Ver a decisão [0007](0007-copia-segura-pdf.md).) O PDF é recusado como impossível de conferir quando:

- `/Length` não é inteiro direto, ou os dados não terminam exatamente nele seguidos só de fim de linha e `endstream`;
- um objeto `N G obj` não está no nível superior, ou um fluxo não pertence a um objeto;
- aparece `N G obj`, `endobj`, `stream`, `endstream`, `xref` ou `trailer` onde a leitura não reconheceu essa estrutura: dentro de dados brutos de qualquer fluxo (inclusive imagem), de cadeia ou de comentário, ou dentro dos dados decodificados de fluxo que não seja de objetos (nesse caso `stream` só conta seguida de fim de linha);
- uma entrada da tabela de referências clássica ou em fluxo não aponta exatamente para o início de um objeto reconhecido, com o mesmo número e geração; um objeto comprimido aponta para fluxo que não é fluxo de objetos inspecionado, ou índice fora de `/N`; `startxref`, `/Prev` ou `/XRefStm` não aponta para tabela reconhecida; a tabela em fluxo tem tamanho diferente do declarado em `/W`, `/Size` e `/Index` ou tipo de entrada desconhecido.

As regras se sobrepõem de propósito: o fluxo de objetos escondido em dados de outro fluxo é recusado tanto pela palavra `obj` dentro dos dados quanto pelo deslocamento que não aponta para objeto reconhecido; o comprimento indireto é recusado pela própria regra e, se ela falhar, pelo `endstream` dentro do comentário.

Os nomes proibidos foram ampliados conforme D2 (arquivos e mídia incorporados, 3D e ações): `FileAttachment`, `EF`, `RichMediaExecute`, `Screen`, `Rendition`, `MediaClip`, `Movie`, `Sound`, `3D`, `3DD`, `U3D`, `PRC`, `OnInstantiate` e `GoTo3DView`, além dos já existentes. A lista completa com o motivo de cada nome está em [documentos.md](../documentos.md#7-inspeção-de-pdf). Não entram `Hide` (só mostra ou esconde anotações), `Named` (comando do leitor disparado por clique; as ações automáticas já são recusadas), `URI` e `GoToR` (ligações confirmadas pelo leitor) e assinatura.

Consequência: além dos casos já listados, PDFs legítimos com `/Length` indireto, tabela de referências deslocada, espaço extra antes de `endstream` ou as palavras `trailer`, `xref`, `endobj` e `N G obj` em texto passam a ser recusados. `/Length` indireto é usado por alguns geradores que gravam o comprimento depois dos dados (por exemplo, os baseados em Ghostscript). A mensagem passou a falar em estrutura ou compactação fora do padrão e orienta salvar como PDF pelo editor ou pelo navegador.

Pendência para o responsável pelo produto: medir no piloto quantos PDFs reais são recusados por `/Length` indireto. Se o impacto for relevante, a alternativa é resolver o comprimento indireto (exigir uma única definição `N G obj <inteiro> endobj` no nível superior) e aplicar a mesma regra de término exato; isso exige nova decisão e testes com as construções B1b.

Alternativas descartadas: (a) recusar só a palavra `stream` precedida de `>>` dentro de dados, que deixaria outras formas de esconder objetos; (b) aceitar `/Length` indireto cortando os dados no primeiro `endstream`, que é o comportamento que permitiu B1b.

## Revisão da rodada 3

A revisão da rodada 2 mostrou que a verificação estrutural ainda podia ser contornada (reconstrução da tabela de referências por leitores que procuram objetos em comentários e cadeias) e que ela recusava PDFs comuns com `/Length` indireto. A garantia contra conteúdo ativo passou a ser a cópia segura regravada por lista de permissão, na decisão [0007](0007-copia-segura-pdf.md). As regras desta decisão continuam valendo, agora aplicadas à cópia; do original só cabeçalho e final são conferidos pela verificação estrutural.
