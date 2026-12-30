# Qualidade, advertências e ações corretivas

Issue 29. Regra: OP15 (fonte na [issue](issues/029.md) e na [matriz](MATRIZ-RASTREABILIDADE.md)) e as decisões do produto da [decisão 0027](decisoes/0027-qualidade-advertencias.md), pendentes de confirmação. Tela: `/qualidade`.

## Quem faz o quê

| Pessoa | Precisa de | Faz |
|---|---|---|
| Quem confere | **Conferir medição** na própria obra | Abre a não conformidade, anexa evidência da constatação, devolve a correção com motivo e novo prazo e encerra com aceite, se não participou da correção |
| Responsável pela correção | **Registrar execução** na própria obra, escolhido na abertura | Anexa a evidência da correção e informa a correção |
| Gestor do contrato | Gerir contrato e gestor ativo do contrato formalizado de despesa da obra | Prepara a advertência, escolhe destinatário, referências e anexos, abre nova revisão com motivo e reenvia depois de falha |
| Outro gestor do contrato | O mesmo, sem ter escrito a revisão | Emite a revisão |
| Fornecedor destinatário | Papel Fornecedor com Consultar no contrato | Vê as advertências emitidas recebidas e responde |
| Quem consulta | Consultar na obra (NC) ou no contrato (advertência emitida) | Vê lista e fichas, sem formulários |

O administrador da empresa sem vínculo na obra não vê as NCs da obra. Os arquivos de evidência e anexo entram pela tela Documentos, na referência da obra ou do contrato; a ficha diz isso quando não há arquivo para escolher.

## Não conformidade

Aberta → Correção informada → Encerrada (definitiva). Da correção informada, quem confere pode devolver: a NC volta a Aberta com motivo, novo prazo e ciclo seguinte; a evidência anterior fica na ficha, mas o novo ciclo precisa de evidência própria. O histórico da NC é gravado pelo banco. A lista mostra primeiro o que está vencido ou perto do prazo, com o aviso em texto; o prazo vencido não gera multa nem sanção.

## Advertência

Rascunho → Emitida (definitiva). A emissão grava o e-mail do destinatário e o resumo SHA-256 do conteúdo e coloca um aviso na fila de comunicações. A ficha mostra cada envio com data, destinatário, situação (aguardando, entregue ou Falha de comunicação) e o resumo; depois de falha, o gestor envia de novo e a tentativa anterior continua na ficha. Para alterar o que foi emitido, abre-se nova revisão com motivo; a revisão anterior, seus anexos e envios continuam consultáveis. Repetir o mesmo pedido (tempo esgotado) com a mesma chave não cria outra emissão nem outro envio, e a fila entrega cada tentativa uma vez.

## Erros e versão

Toda ação confere empresa, vínculo, ato, situação e a versão vista. Se outra pessoa alterou o registro, nada é gravado, a tela mantém o que foi digitado e mostra a ficha atual. As mensagens dizem o motivo e a saída real e terminam em "Nada foi gravado." quando nada mudou.

## Limites

Ver a decisão 0027: sem e-mail externo, sem arquivo de relatório da advertência, sem aviso de pendência ao responsável.
