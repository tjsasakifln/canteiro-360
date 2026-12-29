# Cotações privadas e seleção de fornecedores

Issue 22. Regras: ORC23 (relatório para propostas a partir dos serviços da versão do orçamento) e as decisões do produto da [decisão 0020](decisoes/0020-cotacoes-privadas.md). Vale para contratos privados: não há número mínimo de propostas, publicação nem outra obrigação de contratação pública.

## Quem faz o quê

| Pessoa | Precisa de | Faz |
|---|---|---|
| Quem conduz | Vínculo de orçamentista com **Conduzir cotação** no orçamento; para convidar, consultar os cadastros da empresa | Cria a cotação, convida, abre, prorroga, encerra, registra proposta recebida com documento, equaliza, confirma a comparação, propõe a escolha, abre nova rodada, cancela, baixa a planilha para proposta |
| Quem aprova | Vínculo de aprovador com **Aprovar escolha de fornecedor**, alçada para o total e verificação em duas etapas | Aprova ou recusa a escolha; não pode ter criado a cotação, equalizado, confirmado a comparação nem proposto a escolha, nem estar ligado a essas pessoas por delegação |
| Quem responde por fornecedor | Ser pessoa ativa da empresa, com papel de membro, sem administração, sem vínculo nem gestão no orçamento e sem permissão de cadastros, indicada no convite (modelo provisório até a issue 58) | Vê só o próprio convite, envia, substitui ou retira a proposta antes do prazo, declina, baixa a planilha. Se perder uma das condições, deixa de ver o convite. Enquanto responde, não pode ser promovida a administradora, incluída como gestora do orçamento nem receber permissão de cadastros. A promoção a administradora continua recusada depois do encerramento do recebimento, enquanto a cotação vale (até ser cancelada ou substituída, ou o convite ser retirado antes do encerramento), porque a administradora leria os preços internos do orçamento (revisão 023-fix, I-B; decisão 0020, C21) |

O administrador da empresa não conduz nem aprova sem vínculo.

## Telas

- `/cotacoes`: escolha do orçamento, lista de cotações, criação a partir de revisão finalizada ou aprovada, convites, prazo, quadro comparativo, escolhas e nova rodada.
- `/fornecedor/cotacoes`: convites da pessoa que responde por fornecedor, com o formulário de proposta e o histórico das próprias versões.

## Fluxo

1. **Criar**: escolha a revisão finalizada ou aprovada, os serviços (nenhum marcado: todos), título, condições, prazo pedido e se o preço de referência fica visível aos fornecedores (oculto por padrão).
2. **Convidar**: fornecedor ativo do cadastro e o e-mail de quem responde por ele.
3. **Abrir** com prazo de envio (horário de Brasília). Prorrogar só aumenta o prazo, para todos.
4. **Propostas**: cada linha é cotada (com preço unitário), não cotada ou excluída. O servidor calcula o total da linha (quantidade × preço, truncado em duas casas) e o total da proposta. Nova versão substitui a anterior, que fica guardada. Até o encerramento do recebimento, quem conduz e quem aprova não veem o conteúdo das propostas nem os documentos de proposta; só quem enviou e a versão. Cotação cancelada ou substituída por nova rodada antes de encerrar fica lacrada para sempre. O fornecedor não anexa documentos à proposta nesta etapa (lacuna registrada na decisão 0020, C19). Quem conduz registra proposta recebida fora do sistema só antes do prazo e não substitui a que o fornecedor enviou.
5. **Encerrar**: no prazo, ou antes quando todos enviaram ou declinaram. Convite retirado depois da abertura e proposta registrada por quem conduz (recebida fora do sistema) não contam como resposta: antes do prazo, só encerra quando cada convidado enviou pelo sistema ou declinou. As datas de abertura e de encerramento são as do relógio do banco. Proposta de quem declinou ou teve o convite retirado não entra no quadro.
6. **Quadro**: escopo, preço e prazo por fornecedor. Proposta com item não cotado ou excluído fica **fora da classificação**, com alerta, até a equalização (maior preço cotado, preço de referência ou valor manual com motivo). Validade vencida também tira da classificação.
7. **Confirmar a comparação**: grava o resumo do quadro visto. Se algo mudar, a tela pede para atualizar.
8. **Propor a escolha** com critérios e motivos; quem não é o menor e escolha com uma só proposta pedem motivo próprio.
9. **Aprovar ou recusar** por outra pessoa com alçada, que não criou a cotação, não equalizou, não confirmou a comparação, não propôs a escolha nem registrou proposta recebida. A escolha aprovada fica **pronta para formalizar o contrato**, que exige ato próprio e não é criado aqui.

Se a revisão base for devolvida, substituída ou alterada, a cotação mostra "O escopo mudou": a comparação não vale para escolher e a escolha aprovada deixa de estar pronta. A saída é a nova rodada, que guarda a anterior e copia os convites ativos. Com escolha aprovada e o escopo igual, a nova rodada é recusada. Revisão nova copiada sem mudança não conta como escopo revisto: a escolha aprovada só é anulada quando os serviços da cotação mudaram (código, unidade, quantidade ou descrição). Escolha aprovada que sustenta contrato formalizado não é anulada por nova rodada.

A lista de cotações mostra a situação da escolha quando há uma: "Escolha aguardando aprovação", "Escolha aprovada, pronta para contrato" ou "Escolha aprovada; o escopo mudou".

## Planilha para proposta

`GET /api/cotacoes/planilha?cotacao=<cotação>` (quem conduz) e `GET /api/fornecedor/cotacoes/planilha?cotacao=<convite>` (quem responde pelo fornecedor) devolvem um XLSX com os serviços da cotação, colunas para preço e situação, e o preço de referência só quando visível aos fornecedores.

## API

| Rota | Uso |
|---|---|
| `GET /api/cotacoes/contexto?orcamento=&cotacao=&revisao=` | Estado da tela de quem conduz ou aprova |
| `POST /api/cotacoes/comando` | Atos de quem conduz ou aprova; exige origem, `X-CSRF-Token` e `Idempotency-Key` |
| `GET /api/fornecedor/cotacoes/contexto` | Convites da pessoa |
| `POST /api/fornecedor/cotacoes/comando` | Enviar, retirar, declinar; mesmas exigências |

Orçamento ou cotação fora do acesso, de outra empresa ou inexistente recebe a mesma resposta 404. Na tela do fornecedor, todo pedido fora do próprio convite recebe a mesma resposta 404.

## Dados

Tabelas `quotation_requests`, `quotation_items`, `quotation_item_prices`, `quotation_invitations`, `quotation_proposals`, `quotation_proposal_lines`, `quotation_proposal_documents`, `quotation_equalizations` e `quotation_decisions` (migrações `0040_quotations.sql` e `0041_quotation_seal_review.sql`), com isolamento por empresa, leitura restrita por linha e gatilhos que guardam as transições. Ver [modelo de dados](modelo-dados.md) e [persistência](persistencia.md).
