# Decisão 0002: implantação assistida de obra existente

Data: 02/01/2027. Escopo: issue 60, regras MED04 e BR27.

Situação: **Pendente de confirmação do responsável pelo produto.** As escolhas abaixo são as mais restritivas compatíveis com as regras. Podem ser afrouxadas por decisão rastreável, nunca em silêncio.

## Quem pode fazer cada etapa

- Carregar, conferir, aceitar, reverter e descartar o lote exige as três condições: papel administrativo na empresa, permissão de editar o contrato (`EditContractRecord`) e segundo fator de autenticação.
- Aprovar a diferença entre o valor informado no sistema anterior e o cálculo atual exige alçada de aprovação de medição na obra (`ApproveMeasurement`), visão do contrato e segundo fator. Quem carregou o lote não aprova, nem mesmo se tiver as duas permissões. O banco repete a separação.
- A aprovação é por linha, com justificativa de no mínimo 10 caracteres. O valor informado é preservado; a aprovação não o substitui pelo cálculo atual.

## Lote inteiro ou nada

Qualquer linha recusada, na leitura ou na conferência, impede o aceite do lote inteiro. Nada do lote vale antes do aceite. A regra está no domínio, na aplicação e no gatilho de aceite do banco.

Enquanto houver lote carregado ou conferido, a obra não recebe medição, pedido de autorização, aditivo nem pré-aditivo. O bloqueio está nos dois lugares: a aplicação recusa antes de gravar, com mensagem que diz qual ato foi recusado e que o lote precisa ser aceito ou descartado; o gatilho do banco repete a regra para qualquer gravação que não passe pela aplicação.

## Efeitos do aceite

- Os saldos por serviço passam a ser o acumulado anterior da primeira medição nova, por quantidade e valor. O valor informado vale mesmo quando a regra de arredondamento do sistema anterior diferir (MED04).
- O período da primeira medição nova é o valor atual pela regra vigente menos o valor informado. A diferença aprovada na implantação entra nesse período: se o sistema anterior truncou para R$ 10,01 um valor que a regra atual calcula em R$ 10,00, e o atual é R$ 30,00, o período é R$ 19,99; se o informado foi R$ 9,99, o período é R$ 20,01. O acumulado fica sempre coerente com a regra vigente. A tela de cálculo da medição mostra que o acumulado anterior vem do valor informado no sistema anterior e explica que a diferença entra no período.
- O reajuste acumulado informado entra nos totais financeiros anteriores da primeira consolidação.
- A medição nova precisa começar depois da data de corte do lote.
- Medições, índices, títulos e documentos históricos ficam como registro consultável. Títulos em aberto não geram cobrança, título financeiro, baixa, aviso ou mensagem. Documentos citados por SHA-256 são conferidos contra os arquivos já guardados na obra ou no contrato; o arquivo não é importado pelo lote.
- O aceite confere de novo que a base do contrato é a mesma da carga. Se a base mudar depois do aceite, a primeira medição é recusada com orientação para reverter e carregar de novo, quando ainda não houver medição.
- **Decomposição presa (pendente de confirmação).** Enquanto houver lote carregado, conferido ou aceito no contrato, a decomposição (etapas do preço global) não muda e não se aprova cronograma com outra decomposição. Os saldos do sistema anterior foram conferidos com essas etapas; mudá-las faria a primeira medição recusar o saldo, e a reversão poderia já estar impedida. Para mudar as etapas, descarta-se ou reverte-se a implantação e carrega-se o arquivo de novo. Depois da primeira medição definitiva vale o congelamento próprio das medições. A regra está na aplicação, com mensagem própria, e em gatilho do banco. É a opção mais restritiva; pode ser afrouxada por decisão rastreável.
- O resumo da página de medições, a memória de reprogramação do planejamento e o pré-aditivo usam o saldo aceito enquanto não houver medição definitiva. A situação da entrega da obra ainda não usa: mostra um aviso de que os valores do sistema anterior só aparecem ali depois da primeira medição.

## Reversão

Só antes do uso: a obra não pode ter medição registrada, ainda que em rascunho ou descartada, nem título financeiro, pedido de autorização ou aditivo do contrato depois do aceite. A aplicação diz qual desses atos impede a reversão; o gatilho do banco repete a regra. Aceite e reversão tomam a trava exclusiva do contrato, e títulos, pedidos, aditivos e planos tomam a trava compartilhada: um ato em curso faz a reversão esperar e, depois de confirmado, recusá-la. Reverter grava um evento, desativa os saldos e preserva lote, linhas, conferência, aprovações e histórico. Depois do uso, a correção é por lançamento próprio.

## Formato

Texto `canteiro-implantacao/1`, separado por ponto e vírgula, decimal com vírgula e datas AAAA-MM-DD, até 1 MiB e 5.000 linhas. Quebras de linha CRLF viram LF antes da leitura e do SHA-256, no texto colado e no arquivo enviado. O mesmo conteúdo para a mesma obra devolve o lote vivo (carregado, conferido ou aceito) já registrado. Depois de descartado ou revertido, o mesmo arquivo pode ser carregado de novo e gera outro lote; os anteriores ficam no histórico. O banco não tem mais unicidade por SHA-256 (migração 0065); a guarda da carga, sob a trava da obra, impede dois lotes vivos. A primeira versão não importa serviço por incidência percentual: o lote é recusado com explicação.

## Exportação de controle

CSV com identificadores de lote, contrato, obra, número da linha de origem e código do serviço, valores informados, calculados, diferenças, recusas e aprovações, mais um dicionário das colunas. Permite reconstruir as relações sem a tela. Texto que começa por `=`, `+`, `-`, `@`, tabulação ou retorno de carro é neutralizado com apóstrofo, salvo número decimal simples. A tela mostra o código de conferência do arquivo abreviado; o SHA-256 completo fica na exportação.
