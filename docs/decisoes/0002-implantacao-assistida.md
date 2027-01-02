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
- **Decomposição presa (pendente de confirmação).** Enquanto houver lote carregado, conferido ou aceito no contrato, a decomposição (etapas do preço global) não muda e não se aprova cronograma com outra decomposição. Os saldos do sistema anterior foram conferidos com essas etapas; mudá-las faria a primeira medição recusar o saldo. O congelamento da implantação continua valendo depois da primeira medição, somado ao congelamento próprio das medições: é a opção mais restritiva e está pendente de confirmação (migração 0067). A mensagem oferece só a saída que existe no estado de cada lote: descartar o lote em conferência; reverter a implantação aceita que ainda não foi usada; ou, quando a implantação aceita já foi usada por medição, título financeiro, pedido ou aditivo e não pode mais ser revertida, preservar a referência e usar um suplemento formal para futuras alterações, como já acontece quando a medição congela a decomposição. A mensagem não oferece aprovar um cronograma com a decomposição da implantação, porque um cronograma novo sempre usa a decomposição mais recente. A regra está na aplicação, com mensagem própria, e em gatilho do banco. Pode ser afrouxada por decisão rastreável.
- **Cronograma futuro com outra decomposição (pendente de confirmação).** A carga e o aceite são recusados quando o contrato tem cronograma aprovado, com vigência futura, que troca a decomposição usada na carga. Quando ele entrasse em vigor, o saldo conferido deixaria de servir e o pré-aditivo, a reprogramação e a primeira medição passariam a recusar. A regra está na aplicação e no gatilho da carga e do aceite (migração 0067; mensagem revista na 0069).
  - Saída que existe hoje: esperar a data. Até ela não há como carregar. Nenhum cronograma novo pode vigorar antes do já aprovado, e a aprovação exige a decomposição mais recente. A partir da data, a base do contrato passa a usar a decomposição nova, a recusa deixa de valer e o arquivo pode ser carregado, conferido com as etapas novas.
  - Consequência de medir antes da data: a implantação só vale antes da primeira medição da obra. Qualquer medição registrada na obra antes da carga, mesmo um rascunho depois descartado, torna a implantação impossível.
  - A mensagem diz as duas coisas: a data, o que fazer a partir dela (na carga, carregar o arquivo conferido com as etapas novas; no aceite, descartar o lote e carregar de novo a partir da data) e que não se deve registrar medição na obra até lá.
  - **Pendente de confirmação do responsável pelo produto:** se o bloqueio deve valer mesmo quando a obra precisa medir antes da data. Hoje vale a opção mais restritiva (a). Alternativas:
    - (a) manter a recusa até a data; a obra que precisar medir antes dela fica sem implantação;
    - (b) permitir a carga e o aceite antes da data com a decomposição atual, exigindo que a primeira medição definitiva seja anterior à data; se a data chegar sem medição definitiva, a implantação precisa ser revertida e carregada de novo com as etapas novas;
    - (c) permitir conferir e carregar antes da data com a decomposição que vai vigorar, usando esse saldo só a partir dela;
    - (d) permitir a implantação depois de uma medição já registrada, o que contraria a regra de que a implantação só vale antes da primeira medição e exigiria decisão própria sobre MED04.
- O resumo da página de medições, a memória de reprogramação do planejamento e o pré-aditivo usam o saldo aceito enquanto não houver medição definitiva. A situação da entrega da obra ainda não usa: mostra um aviso de que os valores do sistema anterior só aparecem ali depois da primeira medição.

## Reversão

Só antes do uso: a obra não pode ter medição registrada, ainda que em rascunho ou descartada, nem título financeiro, pedido de autorização ou aditivo do contrato depois do aceite. A aplicação diz qual desses atos impede a reversão; o gatilho do banco repete a regra. Aceite e reversão tomam a trava exclusiva do contrato, e títulos, pedidos, aditivos e planos tomam a trava compartilhada: um ato em curso faz a reversão esperar e, depois de confirmado, recusá-la. Nos caminhos conferidos, a ordem das travas é a mesma: primeiro a fila das medições da obra, depois a trava do contrato. O teste automatizado prova essa ordem em pedidos de medição e versões de medição; transferência de medição, aditivo, pré-aditivo, reprogramação, encerramento, títulos, pedidos de pagamento e manutenção foram conferidos por leitura do código, sem teste próprio de ordem. Pedidos de medição e versões de medição passaram a tomar a fila da obra antes de qualquer trava do contrato (migração 0067; na 0069 o gatilho passou a ler as colunas da linha, sem serializá-la inteira), o que evita o ciclo de espera com o aceite e a reversão. Reverter grava um evento, desativa os saldos e preserva lote, linhas, conferência, aprovações e histórico. Depois do uso, a correção é por lançamento próprio.

## Formato

Texto `canteiro-implantacao/1`, separado por ponto e vírgula, decimal com vírgula e datas AAAA-MM-DD, até 1 MiB e 5.000 linhas. O arquivo enviado é guardado byte a byte, como chegou. A leitura e a identificação (SHA-256) usam o texto com as quebras CRLF trocadas por LF, no texto colado e no arquivo enviado; por isso o código de conferência de um arquivo com CRLF não coincide com o `sha256sum` do arquivo original, e sim com o do mesmo texto com LF. O texto colado no campo da página é guardado com LF, porque o navegador troca as quebras desse campo por CRLF ao enviar e elas não vêm do arquivo do usuário. O mesmo conteúdo para a mesma obra devolve o lote vivo (carregado, conferido ou aceito) já registrado. Depois de descartado ou revertido, o mesmo arquivo pode ser carregado de novo e gera outro lote; os anteriores ficam no histórico. O banco não tem mais unicidade por SHA-256 (migração 0065); a guarda da carga, sob a trava da obra, impede dois lotes vivos. A primeira versão não importa serviço por incidência percentual: o lote é recusado com explicação.

## Exportação de controle

CSV com identificadores de lote, contrato, obra, número da linha de origem e código do serviço, valores informados, calculados, diferenças, recusas e aprovações, mais um dicionário das colunas. Permite reconstruir as relações sem a tela. Texto que começa por `=`, `+`, `-`, `@`, tabulação ou retorno de carro é neutralizado com apóstrofo, salvo número decimal simples. A tela mostra o código de conferência do arquivo abreviado; o SHA-256 completo fica na exportação.
