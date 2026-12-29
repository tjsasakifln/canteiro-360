# Orçamentos, variações e estrutura de serviços

A página `/orcamentos` (issue 18) monta o orçamento de um contrato da empresa ativa: variações por obra, revisão em conferência, planilha com grupo, etapa e subetapa, serviços com quantidade e preço, e o cronograma orçamentário por período. Decisões pendentes de confirmação em [0016](decisoes/0016-orcamentos.md); política de cálculo `C360-ORCAMENTO-1` em [calculos.md](regras/calculos.md), §3.2.

Origem das regras: contexto de trabalho (ORC02), variação por obra (ORC06), consulta antes da edição (ORC11), grupo, etapa e subetapa (ORC12), inclusão por código e cópia (ORC13), operações sobre a planilha alocada (ORC15) e cronograma com períodos de 30 dias (ORC19) vêm dos guias do SICOP (SIC-001, SIC-012 e SIC-027), conforme a matriz. Papéis, prazos, limites e desempates são decisões do produto. Nada aqui impõe obrigação de contratação pública a contrato privado.

A conferência e a aprovação chegaram na issue 21 (seção abaixo). Vínculo com contrato e medição chegam nas issues seguintes.

## Quem faz o quê

| Pessoa | No orçamento |
|---|---|
| Administrador com verificação em duas etapas | Cadastrar grupos de serviço, criar o orçamento sobre uma referência de orçamento, indicar e inativar gestores |
| Gestor com vínculo Editar orçamento na referência do orçamento | Editar o cabeçalho, criar variações, abrir a edição e alterar planilha e cronograma da revisão em conferência |
| Vínculo Conferir orçamento na referência do orçamento | Ver a conferência, finalizar a revisão em conferência e devolver a finalizada com motivo |
| Vínculo Aprovar orçamento, com alçada e verificação em duas etapas | Aprovar a revisão finalizada, devolver com motivo e desaprovar a aprovada sem contrato |
| Vínculo Consultar ou Editar orçamento na referência do orçamento | Ver orçamento, variações, revisões, planilha, cronograma, gestores e quem está editando |
| Vínculo só na obra ou no contrato | Não vê o orçamento |

## Fluxo

1. **Criar:** o administrador escolhe a referência de orçamento, a natureza, o título, a obra e o nome da primeira variação. A revisão 1 nasce em conferência.
2. **Variações:** cada variação é uma obra do contrato (a obra do contrato ou uma obra vinculada). Para separar etapas, disciplinas ou fases da mesma obra, use grupos na planilha. Uma segunda variação para a mesma obra é recusada com essa orientação.
3. **Consulta:** a planilha abre em modo de consulta. O topo mostra empresa, orçamento, variação, revisão, total, pendências do cronograma e quem está editando.
4. **Editar:** o gestor pressiona Editar. A reserva vale 5 minutos e é renovada enquanto a tela está aberta. Se outra pessoa estiver editando, a tela avisa que outro gestor do orçamento está editando e até quando; o e-mail aparece só para o administrador com verificação em duas etapas ([decisão 0018](decisoes/0018-revisoes-precos.md), R12). Só a revisão em conferência e sem contrato pode ser editada. Depois do vencimento, a edição pode ser retomada, e a retomada fica no histórico. Liberar encerra a reserva.
5. **Estrutura:** incluir grupo (com grupo de serviço), etapa dentro de grupo e subetapa dentro de etapa. Renomear e mover mantêm a identidade e os serviços; a numeração acompanha a posição. Mover um nível para dentro de si mesmo é recusado. Remover só nível vazio.
6. **Serviços:** incluir manualmente; pelo código de uma edição de catálogo disponibilizada (preço, edição e competência ficam registrados; mudanças posteriores do catálogo não alteram o preço); colando linhas copiadas de uma planilha (código, descrição, unidade, quantidade e preço, separados por tabulação, até 500 linhas); ou copiando de outra revisão que você consulta, com a origem registrada. Quantidade e preço aceitam até 6 casas. Use vírgula decimal; `1.234` sem vírgula é ambíguo e é recusado.
7. **Selecionar, recortar, copiar, colar e excluir:** marque os serviços. Recortar e colar move dentro da mesma revisão, sem duplicar quantidades. Copiar e colar em outra revisão cria cópias com origem. Excluir mostra antes quantos serviços, quanto o total diminui e as cópias em outros orçamentos, e só grava depois de confirmar. As linhas excluídas ficam no histórico.
8. **Desfazer:** desfaz a sua última operação na planilha ou nos percentuais do cronograma, se nada mudou depois. Definir início, prazo e calendário não é desfeito: defina de novo.
9. **Localizar:** filtra por código ou descrição sem mudar a planilha.
10. **Cronograma:** informar início, prazo em dias e calendário. O padrão são períodos de 30 dias; meses do calendário civil exigem justificativa e ficam registrados como adaptação. Mudar início, prazo ou calendário zera a distribuição e pede confirmação. Informar o percentual por grupo e período (até 2 casas), linearizar (distribui 100% pelos dias de cada período) ou zerar. Cada grupo mostra se fecha 100%, quanto falta ou quanto passa, e o valor de cada período.

## Exportar e importar planilha (issue 19)

Decisões pendentes de confirmação em [0017](decisoes/0017-planilhas-orcamentarias.md). ORC27 vem do manual do SICOP (SIC-016, p. 5) só como a existência de "Importar do Excel"; formato, campos, validações e fila são decisões do produto.

- **Exportar:** quem lê a revisão baixa XLSX, CSV brasileiro (`1234,56`) ou CSV com ponto (`1234.56`). O arquivo traz a hierarquia, códigos, unidades, quantidades, preços, totais, origem e o ID de cada linha, e os metadados: formato `C360-ORCAMENTO-1`, revisão e versão, filtro, número de serviços, total, data de emissão e o resumo SHA-256 dos dados. Quem emitiu fica no histórico, não no arquivo.
- **Enviar:** com a edição aberta, escolha um XLSX ou CSV de até 10 MiB e 13.000 linhas e a convenção dos números escritos como texto (a brasileira vem escolhida). Células numéricas do XLSX valem pelo valor exato. XLS, XLSM, arquivos com macro e com senha são recusados com o motivo. O arquivo entra na fila; você pode sair da tela e voltar depois pelo endereço ou por "Seus lotes recentes".
- **Prévia:** mostra linhas lidas, inclusões, alterações (campo, antes e depois), sem mudança, rejeições com a célula e o motivo, linhas excluídas por você, linhas da revisão fora do arquivo (ficam como estão) e o total antes e depois. Fórmulas não são executadas: a fórmula interna usa o valor guardado no arquivo, com aviso; vínculo com outro arquivo é rejeitado, e num arquivo que tem vínculos com outros arquivos toda fórmula é rejeitada (cole somente os valores). A coluna Total só é comparada com o total calculado; diferença vira aviso. A prévia avisa linhas e colunas ocultas e formatos que podem mostrar na planilha um número diferente do guardado. A tela mostra até 800 linhas de cada lista; "Baixar o relatório completo da prévia (CSV)" traz todas. Se as colunas não forem reconhecidas, escolha a coluna de cada campo e refaça a prévia.
- **Importar:** uma linha rejeitada impede importar o lote inteiro. Corrija o arquivo e envie de novo, ou exclua a linha da importação (ou todas as rejeitadas). Importar grava o lote de uma vez, numa nova versão da revisão. Se a planilha mudou depois da prévia, a importação é recusada e a prévia é refeita. Importação não é desfeita pelo Desfazer: corrija na planilha ou importe um arquivo corrigido.
- **Reenviar:** o mesmo arquivo com o lote ainda aberto abre o mesmo lote. Reenviar o arquivo corrigido depois de importar não duplica: as linhas já gravadas aparecem como sem mudança. A importação nunca exclui serviços.
- **Guarda:** as linhas lidas do arquivo ficam só enquanto o lote está aberto; ao importar, descartar ou recusar, são apagadas e ficam o resumo e o histórico. Lote aberto há mais de 30 dias é encerrado: envie o arquivo de novo. O nome do arquivo de lote decidido some da lista depois de 30 dias.

## Novas revisões e atualização de preços (issue 20)

Decisões pendentes de confirmação em [0018](decisoes/0018-revisoes-precos.md); contas em [calculos.md](regras/calculos.md) §3.3. ORC07, ORC21 e ORC22 vêm do SICOP (SIC-001, pp. 17 a 22, 52 a 54; SIC-027, pp. 3 a 5) só como a existência das operações.

- **Nova revisão ou nova variação:** nova revisão é a próxima versão da mesma obra; para outra obra do contrato, use Criar variação. Só há uma revisão em conferência por variação: enquanto ela existe, altere-a diretamente.
- **Duplicar mantendo preços:** a nova revisão recebe todos os níveis, serviços e o cronograma com os mesmos preços.
- **Criar revisão com preços atualizados:** escolha uma edição de catálogo disponibilizada. Cada serviço com o mesmo código na mesma unidade recebe o preço da edição; os demais ficam como estavam, com o motivo na prévia.
- **Prévia:** antes de gravar, a tela mostra cada linha antes e depois, o total antes e depois e a diferença. Nada é gravado até confirmar; se algo mudou depois da prévia, a confirmação é recusada, a tela refaz a prévia com a versão atual e pede as confirmações de novo. A revisão de origem não muda, e a nova nasce em conferência, sem aprovação. Quem consulta vê de qual revisão ela partiu e o modo; o motivo só aparece para quem edita o orçamento e para o administrador, e o e-mail de quem criou só para a própria pessoa e para o administrador (R12 e R13).
- **Atualizar preços por fator ou índice:** com a edição aberta, informe o fator (até 10) ou o índice (nome, base, mês-base, valor e mês da competência), a competência dos preços novos e o motivo, e escolha os serviços marcados ou todos os serviços da revisão. Todos exige marcar a confirmação na prévia; aplicar de novo a serviço já atualizado acumula os reajustes e exige outra confirmação. A atualização pode ser desfeita pelo Desfazer enquanto nada mudou depois. O histórico de atualizações fica abaixo da planilha.
- **Revisão aprovada:** fica só para consulta; para mudar preço ou escopo, crie uma nova revisão. Revisão que é base de valor de contrato formalizado também não é desaprovada (veja Desaprovar). Revisão finalizada que é origem da cotação da escolha ligada a contrato formalizado não volta para conferência; para mudar o orçamento, ela precisa antes ser aprovada por quem tem a alçada, e depois se cria a nova revisão a partir dela (sem aprovador possível, fale com o administrador; decisão 0021, K21). Revisão que é origem de cotação em andamento ou de escolha pendente ou aprovada pode ser devolvida ou desaprovada, mas a conferência avisa antes: a escolha dessa cotação não vira mais contrato e será preciso nova cotação.

## Conferência e aprovação (issue 21)

Decisões pendentes de confirmação em [0019](decisoes/0019-conferencia-aprovacao-orcamentos.md). ORC08, ORC09 e ORC20 vêm do guia de orçamento do SICOP (SIC-001, pp. 18 e 19, 53 a 55) e ORC25 do pacote de 2016 (SIC-048, p. 4); papéis, segregação, quantidade de aprovações, textos e o resumo aprovado são decisões do produto.

- **Conferência:** abaixo da planilha, a seção "Conferência e aprovação" mostra o resumo (revisão, situação, total, responsável técnico, prazo, serviços), a comparação com a última revisão aprovada da variação ou com a revisão de origem, e a lista de pendências em três pesos: impede finalizar, impede aprovar e aviso. Cada pendência diz o motivo e tem o atalho que leva à linha do serviço, ao grupo no cronograma, ao cabeçalho, aos gestores ou às obrigações técnicas. Corrigida a causa, a lista se atualiza.
- **Finalizar:** quem tem Conferir orçamento pressiona "Finalizar conferência da revisão N". Quando a regra de aprovação exige segregação, ou ainda não existe, quem alterou a revisão (planilha, cronograma, cabeçalho ou responsabilidade técnica) não finaliza: outra pessoa com Conferir orçamento confere. Sem pendência que impeça finalizar, a revisão fica Finalizada e só para consulta; a reserva de edição de quem finaliza é encerrada. Se outra pessoa está editando, finalize depois. A ART ou RRT exigida para aprovar não impede finalizar: o aviso diz que a aprovação fica bloqueada até haver o registro válido.
- **Devolver:** com a revisão finalizada, quem confere ou aprova escreve o motivo (10 a 500 caracteres) e devolve; a revisão volta para conferência e os gestores podem editar de novo.
- **Aprovar:** o botão diz o ato, por exemplo "Aprovar revisão 1 de R$ 352,00". Exige vínculo Aprovar orçamento com alçada que cubra o total, verificação em duas etapas e a regra de aprovação da referência do orçamento (Permissões). Pela regra, quem alterou ou finalizou a revisão e quem está ligado a essas pessoas por delegação não aprovam. Acima do valor da regra são exigidas duas aprovações independentes; a primeira fica registrada e a tela mostra quantas faltam. Se algo mudou entre a conferência que você viu e o clique, nada é gravado e a mensagem diz o que mudou; confira de novo. Se algo mudou depois da finalização, devolva e finalize de novo.
- **Resumo aprovado:** a aprovação grava o resumo do que foi conferido (serviços, totais, cronograma, responsável técnico e obrigações técnicas) e mostra o código SHA-256. "Baixar resumo aprovado" entrega o mesmo texto; o código confere com o mostrado.
- **Desaprovar:** só a revisão aprovada mais recente da variação, sem contrato e sem outra revisão em preparação. Exige Aprovar orçamento, verificação em duas etapas, alçada para o total aprovado, a mesma segregação da aprovação e o mesmo número de pessoas: se a aprovação exigiu duas, a primeira pessoa registra o pedido com motivo, a revisão continua aprovada e quem pode confirmar recebe o pedido em Pendências; a segunda confirma e a revisão volta para conferência. Quem assinou a aprovação desfeita recebe aviso. A aprovação anterior continua no histórico. Revisão que é base de valor de contrato formalizado não é desaprovada: a tela explica e a mudança do contrato segue por aditivo, em etapa própria. Enquanto o contrato está em rascunho ou enviado, a revisão pode ser desaprovada, e a formalização passa a recusar a base que deixou de valer. A marcação própria de revisão vinculada a contrato (`contract_linked`) ainda não é gravada; fica para a issue 24.
- **Quem vê o quê:** o e-mail de quem conferiu ou aprovou aparece só para o administrador com verificação em duas etapas e para a própria pessoa; os demais leem o papel. Os motivos aparecem para quem edita, confere ou aprova e para o administrador.

## Erros e trabalho preservado

Todo erro aparece no topo da área de trabalho, diz o motivo e como resolver, e nada é gravado. Os campos preenchidos continuam na tela, também quando a reserva venceu ou outra pessoa gravou antes (versão antiga). Nesse caso, atualize a planilha e repita.

## Histórico

Cada operação fica no histórico da empresa com quem fez, quando, o total antes e depois e os rótulos legíveis (natureza, política, calendário, modo de colagem), sem identificadores internos.

Cotações privadas a partir de uma revisão finalizada ou aprovada (issue 22, ORC23): ver [cotações](cotacoes.md).
