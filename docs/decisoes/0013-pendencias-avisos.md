# Decisão 0013: caixa de pendências, lembretes e avisos

Data: 23/12/2026. Escopo: issue 15 (notificações, pendências e prazos). Situação: padrão conservador adotado na implementação, **aguardando confirmação do responsável pelo produto**. Qualquer mudança gera nova decisão e atualização dos testes.

Nenhuma regra desta etapa vem do SICOP nem de norma: a issue 15 se apoia em decisão técnica e comercial do PRD, da arquitetura e dos critérios de aceite. Nada aqui cria obrigação de contratação pública. A migração é a `0025_inbox.sql`. (O número 0012 já pertence à correção da migração 0020.)

| ID | Decisão | Motivo |
|---|---|---|
| N1 | Cada item da caixa pertence a uma pessoa e a um dever (`duty_key`). Há no máximo um item aberto por pessoa e dever, garantido por índice único parcial no banco. O evento do produtor tem chave própria (`inbox_events`), gravada uma vez; repetir o evento não cria item nem aviso novo, só soma a ocorrência no item aberto. | Critério 1: evento repetido não gera duas cobranças |
| N2 | Destinatários explícitos, calculados no servidor no momento do evento. Exceção técnica: quem tem Aprovar exceção técnica na referência, sem quem pediu e sem quem é ligado a quem pediu por delegação em qualquer direção (mesma regra de `conflict_of_interest` da issue 14). Fim de vigência de registro técnico: quem tem Gerir obrigações técnicas na referência. Convite: quem convidou. O administrador não recebe item técnico só por ser administrador. | Responsabilidade explícita; associação à empresa não dá acesso a todas as obras |
| N3 | Categorias: aprovação, prazo, tarefa e aviso. Impacto: bloqueia, alto, normal e informativo. **Essencial** é aprovação, item que bloqueia etapa e prazo de impacto alto. Essencial não é silenciado, nem pela preferência nem pelo item; pode ser encaminhado. | Opção de silenciar só o não essencial, como pede a experiência |
| N4 | Ordem da caixa: vencidas, vencem hoje, próximos 7 dias e sem prazo próximo; dentro do grupo, bloqueio e impacto antes, depois o prazo mais próximo e o mais antigo. | Prioridade pelo prazo e pelo impacto |
| N5 | Lembretes só para itens com prazo: 7 dias antes, 1 dia antes, no dia e 1, 7, 14 e 21 dias depois. No máximo um aviso por item por dia; se várias etapas se acumularam, só a atual é enviada. Data no fuso fixo de São Paulo (não há fuso por pessoa nesta etapa). | Evitar excesso de avisos |
| N6 | Preferência por categoria: "silenciar" interrompe avisos e lembretes dos itens não essenciais daquela categoria; o item continua na caixa. Silenciar um item interrompe só os lembretes dele. Aviso informativo não tem lembrete: é marcado como lido. A preferência de aprovações não aparece na tela, porque aprovações são sempre essenciais. | Silenciar não pode esconder obrigação |
| N7 | Encaminhar não transfere autoridade. Só aparecem e só são aceitas pessoas que já têm o mesmo ato na referência e não estão impedidas (N2); para convite, outro administrador. O item sai da caixa de quem encaminha. Se a pessoa já tinha o item aberto, o encaminhamento registra quem encaminhou e o recado, sem contar como nova ocorrência. | Segregação não contornada por encaminhamento |
| N8 | O link do item (`/pendencias/{empresa}/{item}`) só lê. Abrir o link revalida sessão, empresa ativa, destinatário e acesso atual; item inexistente, de outra pessoa ou sem acesso recebe a mesma resposta. O ato (decidir, renovar) é feito na tela do módulo, que confere tudo de novo. Nenhum GET altera dados. | Critério 2 |
| N9 | Perda de acesso: o item deixa de aparecer na hora da leitura; a varredura periódica o retira com auditoria (`inbox_withdrawn`, autor sistema) e o envio pendente é encerrado como "não pendente" sem sair. A revogação do vínculo não fecha os itens dentro da mesma transação (o GET segue só de leitura). | Critério 3 sem acoplar a revogação a todos os módulos |
| N10 | O texto do aviso é fixo e não traz obra, pessoa, justificativa, número de documento nem identificador: só a categoria e o convite a abrir a caixa. Os dados ficam na caixa, atrás da revalidação. | Critério 3: o texto não expõe dados |
| N11 | "Registrado" e "comunicado" são separados: o item nasce na transação do evento; o aviso vai pela saída transacional com chave de deduplicação (`inbox:{item}:{etapa}`). Falha do destino deixa o item intacto e o aviso em nova tentativa ou falha, visível no item. | Critério 4 |
| N12 | O canal desta etapa é a notificação interna da saída transacional (o mesmo destino da issue 9). E-mail externo com o código do convite **não** foi ligado: o código continua sendo mostrado só a quem convidou (docs/organizacoes.md §3). | Não enviar segredo por canal não aprovado |
| N13 | A decisão 0011, T6, previa alertas de vencimento só na tela. Esta etapa acrescenta o acompanhamento do fim de vigência na caixa de quem gere, com os lembretes de N5; os alertas da tela continuam. | Primeiro evento real do módulo técnico, como pede a issue |

## Pendências para o responsável pelo produto

- Confirmar a definição de essencial (N3) e as etapas de lembrete (N5).
- Decidir se haverá fuso por pessoa e janela de silêncio por horário.
- Decidir o canal externo (e-mail) e se o convite pode ser enviado por ele.
- Confirmar que o encaminhamento de acompanhamento de convite vai só para outro administrador.
