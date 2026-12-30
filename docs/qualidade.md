# Qualidade, advertências e ações corretivas

Issue 29. Regra: OP15 (fonte na [issue](issues/029.md) e na [matriz](MATRIZ-RASTREABILIDADE.md)) e as decisões do produto da [decisão 0027](decisoes/0027-qualidade-advertencias.md), pendentes de confirmação. Tela: `/qualidade`.

## Quem faz o quê

| Pessoa | Precisa de | Faz |
|---|---|---|
| Quem confere | **Conferir medição** na própria obra | Abre a não conformidade, anexa evidência da constatação, troca o responsável com motivo, devolve a correção com motivo e novo prazo e encerra com aceite, se não participou da correção nem enviou o arquivo dela |
| Responsável pela correção | **Registrar execução** na própria obra, escolhido na abertura ou na troca | Escolhe a evidência da correção entre os arquivos da obra (mesmo sem Anexar documentos) e informa a correção |
| Gestor do contrato | Gerir contrato e gestor ativo do contrato formalizado de despesa da obra | Prepara a advertência, escolhe destinatário, referências e anexos, abre nova revisão com motivo e reenvia depois de falha |
| Outro gestor do contrato | O mesmo, sem ter escrito a revisão | Emite a revisão |
| Fornecedor destinatário | Papel Fornecedor com Consultar no contrato | Vê as advertências emitidas recebidas e responde |
| Quem consulta | Consultar na obra (NC) ou no contrato (advertência emitida) | Vê lista e fichas, sem formulários. Quem consulta a obra só como Fornecedor vê só as NCs de que é responsável e as que citam contrato que consulta |

O administrador da empresa sem vínculo na obra não vê as NCs da obra. Os arquivos de evidência e anexo entram pela tela Documentos, na referência da obra; a ficha diz isso quando não há arquivo para escolher e, para quem não envia arquivos, a quem pedir (quem tem Anexar documentos na obra). Imagem de evidência, de anexo ou baixada em Documentos por quem não registra nem confere sai sem os dados de localização.

Nomes: o e-mail de uma pessoa aparece só para o administrador com verificação em duas etapas e para a própria pessoa ("você (e-mail)"); os demais leem a função, como "gestor do contrato", "quem confere" ou "equipe da obra". O e-mail do destinatário, parte do comprovante, aparece aos gestores do contrato e ao próprio destinatário.

## Não conformidade

Aberta → Correção informada → Encerrada (definitiva). Da correção informada, quem confere pode devolver: a NC volta a Aberta com motivo, novo prazo e ciclo seguinte; a evidência anterior fica na ficha, mas o novo ciclo precisa de evidência própria. O histórico da NC é gravado pelo banco. Com a NC aberta, quem confere troca o responsável por outra pessoa com Registrar execução na obra, com motivo; a ficha oferece a troca quando o responsável perdeu o vínculo. Cada arquivo entra uma vez como evidência da NC, e cada ciclo aceita até 20 evidências de cada tipo; acima disso, a mensagem diz que a devolução abre novo ciclo ou que se abra outra NC. A lista mostra primeiro o que está vencido ou perto do prazo, com o aviso em texto; o prazo vencido não gera multa nem sanção.

## Advertência

Rascunho → Emitida (definitiva). A emissão grava o e-mail do destinatário e o resumo SHA-256 do conteúdo e coloca um aviso na fila de comunicações e uma cópia por e-mail, guardada até a entrega do aviso. O e-mail diz só empresa, contrato, número da advertência e da revisão e onde entrar; não traz os fatos nem anexos. A ficha mostra cada envio com data, destinatário, situação (aguardando, falha temporária com o número de tentativas, entregue ou Falha de comunicação), o resumo e a situação da cópia por e-mail. O resultado de cada tentativa é gravado pelo banco e não muda. Depois de falha, o gestor envia de novo pela ficha (Enviar de novo) e a tentativa anterior continua na ficha; a tela de comunicações não reenvia advertência e diz onde fazer isso. Se outra revisão for emitida antes da entrega, a anterior não é entregue: aparece como falha, superada pela revisão mais nova, e a cópia por e-mail dela é descartada. Para alterar o que foi emitido, abre-se nova revisão com motivo; a revisão anterior, seus anexos e envios continuam consultáveis. Repetir o mesmo pedido (tempo esgotado) com a mesma chave não cria outra emissão nem outro envio, e a fila entrega cada tentativa uma vez.

## Erros e versão

Toda ação confere empresa, vínculo, ato, situação e a versão vista. Se outra pessoa alterou o registro, nada é gravado, a tela mantém o que foi digitado e mostra a ficha atual. As mensagens dizem o motivo e a saída real e terminam em "Nada foi gravado." quando nada mudou.

## Limites

Ver a decisão 0027: o e-mail é uma cópia mínima, sem arquivo de relatório da advertência (pendente de decisão, proposta para a issue 59), sem cópia do conteúdo para o fornecedor guardar (pendente, proposta para a issue 58) e sem aviso de pendência ao responsável.
