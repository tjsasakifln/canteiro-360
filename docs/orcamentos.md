# Orçamentos, variações e estrutura de serviços

A página `/orcamentos` (issue 18) monta o orçamento de um contrato da empresa ativa: variações por obra, revisão em conferência, planilha com grupo, etapa e subetapa, serviços com quantidade e preço, e o cronograma orçamentário por período. Decisões pendentes de confirmação em [0016](decisoes/0016-orcamentos.md); política de cálculo `C360-ORCAMENTO-1` em [calculos.md](regras/calculos.md), §3.2.

Origem das regras: contexto de trabalho (ORC02), variação por obra (ORC06), consulta antes da edição (ORC11), grupo, etapa e subetapa (ORC12), inclusão por código e cópia (ORC13), operações sobre a planilha alocada (ORC15) e cronograma com períodos de 30 dias (ORC19) vêm dos guias do SICOP (SIC-001, SIC-012 e SIC-027), conforme a matriz. Papéis, prazos, limites e desempates são decisões do produto. Nada aqui impõe obrigação de contratação pública a contrato privado.

Esta etapa não aprova orçamento nem cria contrato a partir dele. Nova revisão, aprovação com bloqueio por cronograma que não fecha 100%, vínculo com contrato e medição chegam nas issues seguintes.

## Quem faz o quê

| Pessoa | No orçamento |
|---|---|
| Administrador com verificação em duas etapas | Cadastrar grupos de serviço, criar o orçamento sobre uma referência de orçamento, indicar e inativar gestores |
| Gestor com vínculo Editar orçamento na referência do orçamento | Editar o cabeçalho, criar variações, abrir a edição e alterar planilha e cronograma da revisão em conferência |
| Vínculo Consultar ou Editar orçamento na referência do orçamento | Ver orçamento, variações, revisões, planilha, cronograma, gestores e quem está editando |
| Vínculo só na obra ou no contrato | Não vê o orçamento |

## Fluxo

1. **Criar:** o administrador escolhe a referência de orçamento, a natureza, o título, a obra e o nome da primeira variação. A revisão 1 nasce em conferência.
2. **Variações:** cada variação é uma obra do contrato (a obra do contrato ou uma obra vinculada). Para separar etapas, disciplinas ou fases da mesma obra, use grupos na planilha. Uma segunda variação para a mesma obra é recusada com essa orientação.
3. **Consulta:** a planilha abre em modo de consulta. O topo mostra empresa, orçamento, variação, revisão, total, pendências do cronograma e quem está editando.
4. **Editar:** o gestor pressiona Editar. A reserva vale 5 minutos e é renovada enquanto a tela está aberta. Se outra pessoa estiver editando, a tela mostra o nome e o e-mail dela. Depois do vencimento, a edição pode ser retomada, e a retomada fica no histórico. Liberar encerra a reserva.
5. **Estrutura:** incluir grupo (com grupo de serviço), etapa dentro de grupo e subetapa dentro de etapa. Renomear e mover mantêm a identidade e os serviços; a numeração acompanha a posição. Mover um nível para dentro de si mesmo é recusado. Remover só nível vazio.
6. **Serviços:** incluir manualmente; pelo código de uma edição de catálogo disponibilizada (preço, edição e competência ficam registrados; mudanças posteriores do catálogo não alteram o preço); colando linhas copiadas de uma planilha (código, descrição, unidade, quantidade e preço, separados por tabulação, até 500 linhas); ou copiando de outra revisão que você consulta, com a origem registrada. Quantidade e preço aceitam até 6 casas. Use vírgula decimal; `1.234` sem vírgula é ambíguo e é recusado.
7. **Selecionar, recortar, copiar, colar e excluir:** marque os serviços. Recortar e colar move dentro da mesma revisão, sem duplicar quantidades. Copiar e colar em outra revisão cria cópias com origem. Excluir mostra antes quantos serviços, quanto o total diminui e as cópias em outros orçamentos, e só grava depois de confirmar. As linhas excluídas ficam no histórico.
8. **Desfazer:** desfaz a sua última operação na planilha ou nos percentuais do cronograma, se nada mudou depois. Definir início, prazo e calendário não é desfeito: defina de novo.
9. **Localizar:** filtra por código ou descrição sem mudar a planilha.
10. **Cronograma:** informar início, prazo em dias e calendário. O padrão são períodos de 30 dias; meses do calendário civil exigem justificativa e ficam registrados como adaptação. Mudar início, prazo ou calendário zera a distribuição e pede confirmação. Informar o percentual por grupo e período (até 2 casas), linearizar (distribui 100% pelos dias de cada período) ou zerar. Cada grupo mostra se fecha 100%, quanto falta ou quanto passa, e o valor de cada período.

## Erros e trabalho preservado

Todo erro aparece no topo da área de trabalho, diz o motivo e como resolver, e nada é gravado. Os campos preenchidos continuam na tela, também quando a reserva venceu ou outra pessoa gravou antes (versão antiga). Nesse caso, atualize a planilha e repita.

## Histórico

Cada operação fica no histórico da empresa com quem fez, quando, o total antes e depois e os rótulos legíveis (natureza, política, calendário, modo de colagem), sem identificadores internos.
