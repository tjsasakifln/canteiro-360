# Pendências e avisos

A página `/pendencias` (issue 15) reúne o que depende da pessoa na empresa ativa: aprovações, prazos, tarefas e avisos. Decisões pendentes de confirmação em [0013](decisoes/0013-pendencias-avisos.md). **Nenhuma regra desta página vem do SICOP nem de norma**: são decisões do produto, tomadas a partir do PRD, da arquitetura e dos critérios da issue.

A caixa não aprova, não decide e não paga. Cada item leva à tela do módulo onde o ato é feito, e essa tela confere permissão, empresa, versão e estado de novo.

## O que a página mostra

- **Contagem:** abertas, vencidas e com lembretes silenciados, com a data de hoje (São Paulo).
- **Grupos por prazo:** vencidas, vencem hoje, próximos 7 dias e sem prazo próximo. Dentro do grupo, o que bloqueia e o de impacto alto vêm antes.
- **Cada item:** título, categoria, impacto, marca de essencial, contexto (obra ou convite), prazo, **por que o item é seu**, situação, repetições, quem encaminhou e o recado, quando foi registrado e, em separado, a situação do aviso (na fila, nova tentativa, entregue, não entregue ou sem aviso).
- **Ações no próprio item:** abrir a tela de origem; link do item; encaminhar (só para quem a lista oferece); silenciar ou reativar lembretes (só não essenciais); marcar como lido (só avisos informativos).
- **Avisos não essenciais:** silenciar prazos, tarefas ou avisos. Aprovações não aparecem, porque são sempre essenciais.
- **Encerradas recentemente:** resolvidas, retiradas, encaminhadas e lidas, sem ações.

Estados da tela: carregando, sem sessão ("Confirme seu acesso"), sem empresa, caixa vazia, erro com papel de alerta, conflito de versão (a lista é recarregada e o recado do encaminhamento continua preenchido) e link indisponível.

## Eventos desta etapa

| Evento | Quem recebe | Categoria e impacto | Fim |
|---|---|---|---|
| Pedido de exceção técnica | Quem tem Aprovar exceção técnica na referência, sem quem pediu e sem quem é ligado a ele por delegação | Aprovação, alto, essencial | Decisão (resolvido) ou retirada da exigência (retirado) |
| Registro técnico com fim de vigência | Quem tem Gerir obrigações técnicas na referência | Prazo, alto, essencial, com lembretes | Encerramento, invalidação ou substituição |
| Convite criado | Quem convidou (administrador) | Prazo, informativo, com lembretes até o vencimento do convite | Aceite, revogação ou vencimento |
| Convite aceito | Quem convidou | Aviso informativo | Marcado como lido |
| Decisão da exceção | Quem pediu (aviso já existente da issue 14) | Aviso pela saída transacional | Entregue |

## Regras aplicadas

1. **Uma cobrança por dever.** Evento repetido soma a ocorrência no item aberto e não gera novo aviso. A chave do evento e o item aberto por pessoa e dever são únicos no banco.
2. **O link só lê.** `/pendencias/{empresa}/{item}` e `GET /api/pendencias/item` revalidam sessão, empresa ativa, destinatário e acesso atual a cada abertura. Inexistente, malformado, de outra pessoa ou de outra empresa recebem a mesma resposta (404). Só `POST /api/pendencias/comando`, com origem, CSRF e chave de operação, altera algo, e apenas a própria caixa.
3. **Acesso perdido.** O item some na hora da leitura; a varredura do `canteiro-jobs` (a cada 60 rodadas e em `--once`) o retira com auditoria e o aviso pendente é encerrado sem sair.
4. **Texto do aviso sem dados.** Título e corpo fixos, sem obra, pessoa, justificativa, número ou identificador.
5. **Registrado e comunicado.** O item é gravado na transação do evento; o aviso sai pela fila, com deduplicação por item e etapa. Falha do destino não apaga o item; o item mostra a situação do aviso.
6. **Lembretes.** 7 e 1 dia antes, no dia, e 1, 7, 14 e 21 dias depois; no máximo um por item por dia, só a etapa atual.
7. **Encaminhar** não transfere autoridade: só para quem já tem o mesmo ato e não está impedido. Quem já tinha o item recebe o registro de quem encaminhou e o recado.

## Auditoria

Encaminhar, silenciar, reativar, marcar como lido e mudar preferência são gravados na cadeia da issue 9 (`inbox_forwarded`, `inbox_muted`, `inbox_unmuted`, `inbox_dismissed`, `inbox_preference_changed`). A retirada por perda de acesso é gravada como ato do sistema (`inbox_withdrawn`). Aviso que ia sair para pendência já encerrada é cancelado sem envio e gravado como `communication_cancelled`, não como falha de comunicação; no histórico ele aparece como "Aviso da caixa de pendências", com o motivo, e não é oferecido para reenvio.

## Limites desta etapa

- Canal externo (e-mail) não ligado; o código do convite não é enviado por aviso.
- Fuso fixo de São Paulo; sem janela de silêncio por horário.
- O banco protege os atos da própria pessoa (silenciar, marcar como lido, encaminhar) pela autoria `canteiro.actor_id`, que a aplicação define. Quem controla a conexão do papel de execução pode definir esse parâmetro e incluir itens; a proteção é contra erro da aplicação, não contra uso indevido da credencial, como nas etapas anteriores.
