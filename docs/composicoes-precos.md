# Composições, insumos, BDI e incidências

A página `/composicoes` (issue 17) monta o preço de serviços da empresa ativa a partir dos catálogos da issue 16. Cada preço mostra a edição de onde vêm os valores, a memória por categoria e o conjunto de parâmetros usado. Decisões pendentes de confirmação em [0015](decisoes/0015-composicoes-precos.md); política de cálculo `C360-PRECO-1` em [calculos.md](regras/calculos.md), §3.1.

Origem das regras: custo informado que dispensa a fórmula (ORC14), transporte por fórmula ou por serviço (ORC16), categorias de componentes (ORC17) e campos do formulário de parâmetros (ORC18) vêm do guia do SICOP (SIC-001), conforme a matriz. Fórmulas, faixas, versões e papéis são decisões do produto. Nada aqui impõe obrigação de contratação pública a contrato privado.

Esta etapa não cria orçamento nem altera contrato: o orçamento (issue 18) vai referenciar a composição e o conjunto pela revisão; o efeito em contrato e medição é testado nas issues 24, 32 e 70.

## Quem faz o quê

| Permissão de catálogo | Em composições |
|---|---|
| Consultar catálogos | Ver composições, revisões, memória, preços, dependentes e usos de um código. Não vê quem preparou nem quem publicou |
| Preparar edições de catálogo | Cadastrar conjuntos e composições, alterar rascunhos, criar nova revisão, arquivar |
| Revisar e disponibilizar edições | Publicar rascunho de conjunto ou de composição que não editou |

## Fluxo

1. **Conjunto de parâmetros:** data-base, tabela de referência, salário e horas por mês (só exibidos), encargos e se são aplicados ou já incorporados, BDI e modo, desconto e juros de equipamento (só registrados). Nada vem preenchido. Outra pessoa publica; nova revisão parte da publicada e não muda o que já foi calculado. Enquanto a nova revisão está em rascunho, o conjunto mostra o efeito no PU de cada composição publicada (PU publicado, PU com o rascunho e diferença), sem registrar nada.
2. **Composição:** código, descrição, unidade, tipo (serviço ou transporte) e edição do catálogo. Nasce em rascunho.
3. **Componentes do rascunho:**
   - insumo do catálogo: código, coeficiente, unidade da linha (diferente da do item só com conversão registrada), categoria (combustível ou material para itens de material) e uso do equipamento;
   - integrante de equipe: item por hora e quantidade, dividido pela produtividade da equipe;
   - outra composição: fica fixada na revisão publicada vigente e entra na categoria do seu tipo (Serviço ou Transporte);
   - transporte por fórmula: massa × distância × preço por t·km; metros só com confirmação;
   - incidência: taxa sobre componentes ou categorias marcadas, nunca sobre ela mesma.
4. **Custo informado:** marcar a opção, informar valor, se é custo direto ou preço de venda e a origem. A fórmula não roda; os componentes ficam como apoio. A faixa azul mostra valor, base e origem em toda revisão. Preço de venda não recebe BDI, mas recebe o desconto do conjunto; com desconto de 100%, o item é gratuito.
5. **Salvar:** o servidor confere unidades, conversões, preços, incidências e referências circulares. Erro aparece no topo, nada é gravado e o que foi digitado continua na tela. A prévia por conjunto publicado aparece abaixo, marcada como não registrada.
6. **Publicar:** outra pessoa com a permissão de revisão publica. A publicação não muda o conteúdo do rascunho. O cálculo com cada conjunto publicado fica registrado, por quem publicou, e não muda. Publicar um conjunto novo registra o cálculo de todas as composições publicadas com ele. Cada revisão mostra todos os cálculos registrados, com a revisão do conjunto e a data; a prévia só aparece para conjunto ainda sem cálculo registrado para aquela revisão.
7. **Comparar e acompanhar:** a composição mostra a diferença de preço entre os dois primeiros conjuntos publicados e, quando um conjunto tem rascunho, a diferença entre a revisão publicada e o rascunho (prévia), as composições que a usam e, na lista, os usos de um código de item.
8. **Arquivar:** com motivo; recusado enquanto outra composição ativa a usa, com a lista dos usos.

## Mensagens principais

| Situação | O que a pessoa vê |
|---|---|
| Ciclo | "A composição cria uma referência circular: A → B → A. Remova um dos vínculos desse caminho." |
| Unidade sem conversão | O componente, as duas unidades e o pedido para registrar a conversão no catálogo |
| Item sem preço | "Preço ausente não é zero: escolha outra edição ou outro item." |
| Desconto acima de 100% | "O desconto deve ficar entre 0% e 100%." |
| Quem editou tenta publicar | "Outra pessoa com a permissão de revisão precisa publicar esta revisão." |
| Versão antiga | "Outra pessoa alterou esta revisão depois que você abriu a tela. O que você digitou continua na tela." |
