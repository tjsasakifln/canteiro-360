# Decisão 0015: composições, insumos, BDI e incidências

Data: 24/12/2026. Escopo: issue 17. Situação: padrão conservador adotado na implementação, **aguardando confirmação do responsável pelo produto**. Qualquer mudança gera nova decisão e atualização dos testes.

As regras ORC14, ORC16, ORC17 e ORC18 têm origem no guia do SICOP (SIC-001, pp. 20, 32-33, 38-39 e 40-49), conforme a [matriz](../MATRIZ-RASTREABILIDADE.md). Dele vêm apenas: a existência de custo informado que dispensa a fórmula (ORC14), o transporte por fórmula ou por serviço (ORC16), as categorias de componentes (ORC17) e os campos do formulário de parâmetros (ORC18). Fórmulas, escalas, faixas, papéis, versões e a ordem de cálculo abaixo são **decisões do produto**, não do SICOP, e valem para contratos privados sem nenhuma obrigação de contratação pública. A migração é a `0028_compositions.sql`; a política de cálculo é a `C360-PRECO-1` ([calculos.md](../regras/calculos.md), §3.1).

| ID | Decisão | Motivo |
|---|---|---|
| P1 | Composições e conjuntos de parâmetros pertencem à empresa e usam as permissões de catálogo da issue 16: Consultar catálogos lê; Preparar edições de catálogo cria e altera rascunhos; Revisar e disponibilizar edições publica. Não há permissão nova nem delegação. | Reaproveitar a segregação já aprovada; associação à empresa não dá acesso |
| P2 | Quem editou um rascunho (lista acumulada de autores) não o publica, mesmo tendo as duas permissões. O banco recusa a publicação por um autor e a mudança da lista na publicação. Sem verificação em duas etapas na publicação, como na 16. | Segregação contra a mesma pessoa em dois papéis, também por SQL direto |
| P3 | Cada revisão de composição lê preços de **uma** edição disponibilizada e não retirada do catálogo. Trocar de edição é salvar o rascunho com outra edição. | Origem do preço sempre identificável |
| P4 | Unidade da linha diferente da unidade do item só com conversão registrada no catálogo para aquele código e par de unidades (nos dois sentidos). A memória mostra o fator. | Critério 4 |
| P5 | Composição filha fica fixada na revisão publicada vigente ao salvar ou ao criar nova revisão. Publicar a filha não muda a mãe; a mãe mostra a lista e recebe a revisão nova da filha ao criar nova revisão. Publicar com filha que não é mais a vigente é recusado. | Histórico preservado; recálculo só de dependentes, visível pelo grafo reverso |
| P6 | O custo direto da filha é recalculado com o conjunto de parâmetros da mãe (os encargos alteram a mão de obra da filha). | Um só conjunto por preço, sem mistura |
| P7 | Ciclo direto ou indireto é recusado com o caminho (`A → B → A`), na aplicação e no banco. O grafo considera rascunhos e revisões publicadas de composições ativas e é travado por empresa durante a gravação, para que dois rascunhos simultâneos não formem ciclo. Profundidade máxima 32; até 200 componentes. | Critério 2 e concorrência |
| P8 | Incidência é componente percentual com base explícita: posições de outros componentes e/ou categorias inteiras. A própria linha e a categoria Incidência não entram na base. Incidência sobre outra incidência só por posição explícita, sem ciclo, avaliada em ordem topológica. | Critério 3; ORC14 |
| P9 | Custo informado substitui a fórmula: a fórmula não é executada, os componentes ficam como apoio ("não somado") e a tela mostra valor, base (custo direto ou preço de venda) e origem. Preço de venda não recebe BDI e não pode compor outra composição. | ORC14; sem dupla aplicação |
| P10 | Transporte por fórmula: massa (t) × distância (km) × preço do item por t·km, rotulado "fórmula do Canteiro 360". Distância em metros só com confirmação explícita da conversão. Transporte por serviço é uma composição filha. | ORC16 adaptada |
| P11 | Equipe: soma de quantidade × preço por hora dos integrantes, dividida pela produtividade da equipe (unidades por hora, obrigatória quando há equipe). Uso produtivo ou improdutivo de equipamento é só registrado. | Memória de equipe e equipamento |
| P12 | Conjunto de parâmetros versionado: data-base, tabela de referência, salário e horas (só exibidos), encargos e modo, BDI e modo, desconto, juros de equipamento (só registrado, sem fórmula). Nenhum campo vem preenchido. Um rascunho e uma revisão publicada por conjunto. Publicar nova revisão marca a anterior como substituída e não altera cálculos registrados. | ORC18 adaptada |
| P13 | Encargos aplicados multiplicam a mão de obra por (1 + encargos/100); incorporados não somam nada. BDI aplicado entra no PU; incorporado não é reaplicado. | Sem dupla aplicação |
| P14 | O cálculo é registrado no banco para cada par (revisão publicada vigente da composição, revisão publicada vigente do conjunto): ao publicar a composição (todos os conjuntos publicados) e ao publicar um conjunto (todas as composições publicadas, até 500 por vez). A publicação da composição é desfeita se algum conjunto publicado não consegue calculá-la. A publicação de um conjunto informa as composições sem cálculo e o motivo. O registro guarda memória, custo, PU, indicador de gratuito e hash das entradas, e não muda. | Histórico de preço congelado (H1); dois conjuntos não se afetam |
| P15 | O rascunho só é salvo consistente: itens com preço na edição, unidades, conversões, incidências e ciclo conferidos. A prévia por conjunto é calculada pelo servidor a cada leitura e marcada como não registrada. | Erro mostrado ao salvar, sem gravar |
| P16 | Arquivar composição usada diretamente por outra composição ativa (rascunho ou publicada vigente) é recusado com a lista de usos. Arquivada, não muda e não entra em nova composição; revisões e cálculos continuam consultáveis. | ORC17: uso visível, histórico preservado |
| P17 | Quem só consulta vê composições, revisões, memória e preços, mas não os e-mails de quem preparou e publicou. | Dados pessoais só para quem prepara, revisa ou administra |

Regras que só a aplicação confere (o banco não repete): existência de preço do item na edição; base de incidência apontando para componente existente e ordem das incidências; produtividade obrigatória com equipe; conteúdo da memória e do custo direto (o banco confere o PU a partir do custo direto, do BDI, do desconto e do modo do BDI, mas não refaz a soma dos componentes); filha fixada na revisão vigente ao publicar (o banco exige filha com revisão publicada, que só existe para a vigente); limite de 500 composições por publicação de conjunto; recusa de arquivamento com uso em revisão publicada substituída.

## Pendências para o responsável pelo produto

- Confirmar a ordem PU = arredondar6(custo × (1 + BDI) × (1 − desconto)) e a aplicação dos encargos só sobre mão de obra (P13).
- Confirmar o recálculo da filha com o conjunto da mãe (P6) e a fixação da revisão da filha (P5).
- Confirmar a fórmula de transporte e a exigência de confirmação para metros (P10).
- Decidir se juros de equipamento devem ter fórmula (hoje só registrados).
- Decidir se a publicação de um conjunto deve recusar quando alguma composição não puder ser calculada (hoje informa e segue) e se o limite de 500 é adequado.
- Confirmar que publicar não exige verificação em duas etapas (P2).
