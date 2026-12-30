# Decisão 0027: qualidade, advertências e ações corretivas

Data: 30/12/2026. Escopo: issue 29. Situação: padrão conservador adotado na implementação, **aguardando confirmação do responsável pelo produto**. Onde havia mais de uma opção, foi escolhida a mais restritiva; cada item marcado "pendente de confirmação" depende dessa confirmação. Qualquer mudança gera nova decisão e atualização dos testes.

Origem (conforme a [matriz](../MATRIZ-RASTREABILIDADE.md) e as [regras de operação](../regras/operacao.md)):

- OP15 (Adaptada; fonte SIC-028, [Pacote de alteração SICOP 2020/03, histórico e fotos de advertência](https://www.sicop.sc.gov.br/download/sicop/PACOTE_DE_ALTERACAO_SICOP_2020_03_Historico_e_fotos_de_advertencia.pdf), pp.1-4): advertência possui dados, fotos, relatório e histórico de envios. Comportamento privado da matriz: ocorrência ou notificação contratual com versões e destinatário confirmado; reenviar informa a versão e não substitui a prova anterior. Aceite: modificar advertência após envio cria revisão; o comprovante anterior mantém hash, destinatário e data.

Tudo o mais abaixo é **decisão do produto**, sem obrigação de contratação pública. A migração é a `0055_quality.sql`; a política de regras é `C360-QUALIDADE-1`.

| ID | Decisão | Motivo |
|---|---|---|
| D1 | Abre a não conformidade (NC) quem tem **Conferir medição** vigente na própria obra. A NC registra requisito não atendido (10 a 1.000 caracteres), constatação (10 a 2.000), responsável, prazo e, opcionalmente, serviço, contrato, projeto e folha do diário da mesma obra. Número sequencial por obra (**pendente de confirmação**). | Entrega "requisito, evidência, responsável, prazo"; função de conferente |
| D2 | O responsável é uma pessoa com **Registrar execução** vigente na obra. Só ele informa a correção (10 a 2.000 caracteres), e só com ao menos uma evidência da correção do ciclo atual (**pendente de confirmação**). | Executor distinto do conferente |
| D3 | Encerra quem tem Conferir medição na obra e **não** é o responsável, nem quem informou a correção, nem autor de evidência da correção do ciclo. O encerramento exige a correção informada, evidência da correção do ciclo e o registro do aceite (10 a 2.000). A NC encerrada é definitiva (aplicação e banco). | Critério 2: encerra só com evidência e aceite competente |
| D4 | Quem confere pode devolver a correção com motivo e novo prazo; o ciclo avança. A evidência anterior continua na ficha, mas não conta para o novo ciclo. O histórico da NC (aberta, correção informada, devolvida, encerrada, com texto, prazo e autor) é escrito pelo banco e não muda. | Histórico sem perda |
| D5 | Prazo: de hoje até 730 dias. Vencido ou a 3 dias ou menos do fim é **apenas destacado** na lista (primeiro na ordem e com aviso), sem efeito financeiro, multa ou sanção. | Não decidir multa automaticamente |
| D6 | Advertência: só em contrato **formalizado** da obra em que a empresa é **contratante** (despesa). Prepara gestor ativo do contrato (Gerir contrato vigente e gestor ativo); **emite outro gestor ativo**, que não escreveu nenhuma parte da revisão (o banco mantém a lista de quem escreveu). | Comunicação formal com segregação |
| D7 | Destinatário: pessoa com vínculo vigente de papel **Fornecedor** e Consultar no contrato. O e-mail do destinatário e o resumo SHA-256 do conteúdo (assunto, fatos, referências, anexos e destinatário) são gravados pelo banco na emissão. | Destinatário confirmado; comprovante |
| D8 | Revisão emitida é **definitiva**. Para alterar, abre-se nova revisão com motivo; conteúdo e anexos são copiados para o rascunho novo; a revisão anterior, seus anexos, resumo e envios ficam como estavam e continuam na ficha. Até 99 revisões e 20 anexos por revisão (PNG, JPEG ou PDF ativo da obra ou do contrato, ou já anexado em revisão anterior). | Critério 1; OP15 |
| D9 | Envio: aviso na caixa de avisos do destinatário pela fila existente `canteiro.outbox`, tipo `quality_warning`, uma mensagem por tentativa com chave de deduplicação `quality_warning:<tentativa>`; a entrega é idempotente pela origem. Nova tentativa só depois de **falha de comunicação** da anterior (até 20). Destinatário que perdeu o vínculo antes da entrega gera falha visível, sem aviso. E-mail externo **não** é enviado nesta versão (limite). | Critério 3; falha visível |
| D10 | Resposta do destinatário: só texto (10 a 2.000), por quem é o destinatário de revisão emitida com vínculo vigente, até 50 por advertência; a resposta não muda a advertência. | Resposta fácil e sem efeito |
| D11 | Rascunho e seus anexos são vistos só por gestores ativos do contrato (banco e aplicação). Eventos de rascunho ficam no histórico sem escopo (só para o administrador completo); emissão, reenvio e resposta ficam com o escopo do contrato. Imagens de evidência e anexo são entregues sem metadados de localização; imagem que não puder ser limpa não é entregue. PDF é entregue pela cópia segura (decisão 0007). | Exposição mínima |
| D12 | Nenhuma multa, desconto ou sanção é calculada ou aplicada; a ficha diz isso. Não há obrigação de contratação pública. | Entrega "sem decidir multa automaticamente" |
| D13 | Vê a NC quem tem **Consultar** na própria obra; vê a advertência emitida quem tem Consultar no contrato; o fornecedor vê só as advertências dos contratos em que tem vínculo, sem as NCs de obras que não consulta. Obra, NC ou advertência de outra empresa, inexistente ou fora do acesso recebe a mesma resposta (**pendente de confirmação**). | Critério 4 |
| D14 | Evidência entra pelo fluxo de documentos já existente: a pessoa envia a foto ou o PDF em Documentos, na referência da obra, e escolhe o arquivo na ficha. Evidência é só inclusão (até 20 por NC), conferida pela versão vigente e pelo resumo SHA-256. | Reaproveitar documentos sem segundo fluxo de envio |

Limites desta etapa (registrados sem simulação):

- E-mail externo não é enviado; a comunicação é o aviso na caixa de avisos do destinatário, com entrega e falha visíveis na ficha.
- Não há arquivo de relatório da advertência para baixar; a ficha mostra revisões, anexos, resumo, envios e respostas.
- O destinatário e os gestores veem os e-mails uns dos outros na ficha da advertência.
- Não há aviso na caixa de pendências para o responsável quando a NC é aberta ou devolvida.
