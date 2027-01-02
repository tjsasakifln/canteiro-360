# Decisão 0002: implantação assistida de obra existente

Data: 02/01/2027. Escopo: issue 60, regras MED04 e BR27.

Situação: **Pendente de confirmação do responsável pelo produto.** As escolhas abaixo são as mais restritivas compatíveis com as regras. Podem ser afrouxadas por decisão rastreável, nunca em silêncio.

## Quem pode fazer cada etapa

- Carregar, conferir, aceitar, reverter e descartar o lote exige as três condições: papel administrativo na empresa, permissão de editar o contrato (`EditContractRecord`) e segundo fator de autenticação.
- Aprovar a diferença entre o valor informado no sistema anterior e o cálculo atual exige alçada de aprovação de medição na obra (`ApproveMeasurement`), visão do contrato e segundo fator. Quem carregou o lote não aprova, nem mesmo se tiver as duas permissões. O banco repete a separação.
- A aprovação é por linha, com justificativa de no mínimo 10 caracteres. O valor informado é preservado; a aprovação não o substitui pelo cálculo atual.

## Lote inteiro ou nada

Qualquer linha recusada, na leitura ou na conferência, impede o aceite do lote inteiro. Nada do lote vale antes do aceite. Enquanto houver lote carregado ou conferido, a obra não recebe medição, pedido de compromisso, aditivo nem pré-aditivo. A regra está no domínio, na aplicação e em gatilhos do banco.

## Efeitos do aceite

- Os saldos por serviço passam a ser o acumulado anterior da primeira medição nova, por quantidade e valor. O valor informado vale mesmo quando a regra de arredondamento do sistema anterior diferir (MED04). O período da nova medição é só o acréscimo.
- O reajuste acumulado informado entra nos totais financeiros anteriores da primeira consolidação.
- A medição nova precisa começar depois da data de corte do lote.
- Medições, índices, títulos e documentos históricos ficam como registro consultável. Títulos em aberto não geram cobrança, título financeiro, baixa, aviso ou mensagem. Documentos citados por SHA-256 são conferidos contra os arquivos já guardados na obra ou no contrato; o arquivo não é importado pelo lote.
- O aceite confere de novo que a base do contrato é a mesma da carga. Se a base mudar depois do aceite, a primeira medição é recusada com orientação para reverter e carregar de novo.

## Reversão

Só antes do uso: a obra não pode ter medição registrada, nem pedido, aditivo ou título financeiro do contrato depois do aceite. Reverter grava um evento, desativa os saldos e preserva lote, linhas, conferência, aprovações e histórico. Depois do uso, a correção é por lançamento próprio.

## Formato

Texto `canteiro-implantacao/1`, separado por ponto e vírgula, decimal com vírgula e datas AAAA-MM-DD, até 1 MiB e 5.000 linhas. O mesmo conteúdo para a mesma obra devolve o lote já registrado (SHA-256 único por obra). A primeira versão não importa serviço por incidência percentual: o lote é recusado com explicação.

## Exportação de controle

CSV com identificadores de lote, contrato, obra, número da linha de origem e código do serviço, valores informados, calculados, diferenças, recusas e aprovações, mais um dicionário das colunas. Permite reconstruir as relações sem a tela.
