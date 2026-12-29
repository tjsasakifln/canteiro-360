# Decisão 0020: cotações privadas e seleção de fornecedores

Data: 28/12/2026. Escopo: issue 22. Situação: padrão conservador adotado na implementação, **aguardando confirmação do responsável pelo produto**. Onde havia mais de uma opção, foi escolhida a mais restritiva; cada item marcado "pendente de confirmação" depende dessa confirmação. Qualquer mudança gera nova decisão e atualização dos testes.

Do legado vem só ORC23: o relatório para propostas deriva dos serviços da versão do orçamento (SIC-001, p. 20, conforme a [matriz](../MATRIZ-RASTREABILIDADE.md)). O quadro por escopo, preço e prazo sem peso subjetivo automático é decisão de experiência do produto ([experiência](../experiencia.md)). Tudo o mais abaixo é **decisão do produto** para contratos privados. Não há número mínimo de propostas, publicação, prazo legal, habilitação nem outra obrigação de contratação pública; a escolha com uma só proposta comparável é permitida com motivo próprio. A migração é a `0040_quotations.sql`.

| ID | Decisão | Motivo |
|---|---|---|
| C1 | A cotação pertence a um orçamento e parte de uma revisão **finalizada ou aprovada**. Guarda a fotografia dos serviços escolhidos (código, descrição, unidade, quantidade) e, em tabela separada, o preço de referência de cada um. | ORC23 |
| C2 | Situações: **Em preparação** → **Aberta** (com prazo de envio) → **Em análise** (recebimento encerrado) → escolha. **Cancelada** com motivo em qualquer situação viva, desde que não haja escolha pendente ou aprovada. **Substituída** quando nasce a rodada seguinte. Nada é apagado. | Registros definitivos |
| C3 | Atos novos de acesso (**pendente de confirmação**): **Conduzir cotação** (só para o orçamentista) e **Aprovar escolha de fornecedor** (só para o aprovador, ato de decisão com alçada), concedidos só na referência de um orçamento. O administrador não recebe esses atos sem vínculo. | Funções distintas |
| C4 | Quem responde por fornecedor (**pendente de confirmação**) é uma pessoa ativa da empresa, com papel de membro, que não é administradora, não tem vínculo no orçamento, não é gestora dele, não é quem convida e não responde por outro fornecedor na mesma cotação. Enquanto responde, não recebe vínculo no orçamento (o banco recusa). Fornecedor externo sem conta na empresa fica fora desta etapa. | Sigilo entre fornecedores |
| C5 | Convidar exige, além de Conduzir cotação, consultar os cadastros da empresa (capacidade de cadastros), e o fornecedor precisa estar ativo e marcado como fornecedor (**pendente de confirmação**). | Mínimo acesso |
| C6 | Proposta enviada não muda: a nova versão substitui a anterior, que fica guardada. O fornecedor envia, substitui e retira só antes do prazo; declina com motivo. Quem conduz pode registrar proposta recebida fora do sistema, com documento da categoria **Proposta de fornecedor** anexado, enquanto a cotação está aberta. | Registros definitivos |
| C7 | **Lacre (pendente de confirmação):** quem conduz ou aprova não vê valores, linhas nem documentos das propostas antes do encerramento; vê só quem enviou e a versão. | Igualdade entre convidados |
| C8 | Encerrar antes do prazo só quando todos os convidados ativos enviaram ou declinaram. A prorrogação só aumenta o prazo e vale para todos. Prazo digitado no horário de Brasília (UTC-3 fixo). | Igualdade entre convidados |
| C9 | Quadro: linha cotada = quantidade × preço unitário, truncado em duas casas. Item **não cotado** ou **excluído** deixa a proposta fora da classificação, com alerta, até ser equalizado. Equalização por maior preço cotado entre as demais, pelo preço de referência ou manual com motivo; cada uma fica registrada. Classificação só pelo total equalizado, com empate explícito. Validade vencida tira da classificação. Alertas: item não cotado, item excluído, prazo maior que o pedido, validade vencida e total declarado diferente do calculado. Nenhum peso automático. | Critério 1 da issue |
| C10 | **Confirmar comparação** grava o resumo SHA-256 do quadro visto (propostas vigentes, linhas, equalizações, validade, dia). Equalizar depois disso não é aceito. Propor exige a comparação confirmada igual à atual. | Prévia igual ao clique |
| C11 | Propor a escolha: critérios marcados (preço, prazo, escopo completo, qualificação, histórico, condições, outro) e motivos de 10 a 2.000 caracteres. Quem não é o menor comparável exige "por que não o menor"; uma só proposta comparável exige "por que seguir com uma só". Proposta fora da classificação não é escolhida. Uma escolha viva (pendente ou aprovada) por cotação. | Critério 4 |
| C12 | Decidir (aprovar ou recusar) exige Aprovar escolha de fornecedor, verificação em duas etapas, alçada que cubra o total equalizado, e não ter proposto, não responder por fornecedor nesta cotação e não estar ligado a quem propôs por delegação. **Uma aprovação basta** (**pendente de confirmação**: não há regra de quantidade de aprovações para este ato nesta etapa). Recusar exige motivo. | Segregação; alçada |
| C13 | **Pronta para contrato** é derivada: escolha aprovada e escopo da revisão ainda igual. A escolha não cria contrato; o contrato exige ato próprio (issue 24). | Critério 4 |
| C14 | **Escopo revisto:** a comparação deixa de valer quando a revisão base é devolvida, quando surge revisão mais nova na variação ou quando os serviços da revisão mudam em relação à fotografia. Nesse caso confirmar, propor e aprovar são recusados e a escolha aprovada deixa de estar pronta. A saída é a **nova rodada**: nova solicitação ligada à anterior, a partir de revisão igual ou mais nova da mesma variação, com os serviços de mesmo código e os convites ativos copiados; a anterior fica substituída e a escolha dela, anulada. Até 10 rodadas. | Critério 3 |
| C15 | **Sigilo:** quem responde por fornecedor vê só o próprio convite, as próprias propostas e os serviços (com preço de referência só se quem conduz decidir mostrar). Todo pedido fora do próprio convite (inexistente, de outra pessoa, retirado, de cotação em preparação, identificador inválido) recebe a mesma resposta. Não há caixa de pendências nem aviso de resultado ao fornecedor nesta etapa. | Critério 2 |
| C16 | Documentos da categoria Proposta de fornecedor (**pendente de confirmação**): só quem tem vínculo no orçamento lê e baixa; enviar ou criar versão exige Conduzir cotação. | Critério 2 |
| C17 | Planilha para proposta (XLSX): serviços da cotação, com o preço de referência só quando visível aos fornecedores; baixada por quem conduz ou por quem responde pelo convite. | ORC23 |
| C18 | A trilha registra os atos sem os preços das propostas enviadas pelos fornecedores; a proposta de escolha registra o total escolhido. | Minimização |

## Garantias do banco

A migração 0040 confere, contra instrução direta do papel de execução:

- atos de cotação só em referência de orçamento, Conduzir cotação só para orçamentista, Aprovar escolha só para aprovador, e nenhum vínculo novo para quem responde por fornecedor no orçamento;
- leitura por linhas: solicitações, itens, convites, propostas e linhas só para quem tem vínculo no orçamento ou para quem responde pelo próprio convite; preços de referência ocultos ao fornecedor quando assim decidido; documentos, equalizações e escolhas só para quem tem vínculo; documentos de proposta, trilha de cotação e chaves de operação de fornecedor fora do alcance de outros fornecedores;
- transições da solicitação, prazo, encerramento, fotografia dos serviços igual à revisão, proposta só com a cotação aberta e antes do prazo, total da linha calculado, proposta completa, proposta enviada imutável e uma vigente por convite;
- equalização com valor coerente com o método e motivo no manual; confirmação uma vez com o escopo atual;
- escolha: uma viva por cotação (índice único), proposta classificada, decisão por outra pessoa sem ligação por delegação, com Aprovar escolha de fornecedor, alçada para o total, escopo atual e proposta válida.

## Limites que ficam

- Sem fornecedor externo com acesso próprio, sem aviso ao fornecedor e sem caixa de pendências para quem responde por fornecedor.
- Os títulos dos documentos citados na trilha seguem legíveis a quem tem credencial do papel de execução por SQL direto; a aplicação não os mostra a fornecedores.
- Chave de operação repetida por outra pessoa num ato de fornecedor recebe erro genérico de indisponibilidade, diferente da recusa padrão; as chaves são geradas ao acaso pelo navegador.
- A conferência de autoria no banco segue o limite de `canteiro.actor_id` já registrado na decisão 0019.
- Quantidade de aprovações acima de um valor (C12) e fornecedor externo dependem de nova decisão.
