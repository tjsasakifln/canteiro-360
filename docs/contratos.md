# Contratos, partes, regime e vigência

Issue 23. Regras: CT-01, CT-02, CT-03, CT-06 e BR14 (fontes na [issue](issues/023.md) e na [matriz](MATRIZ-RASTREABILIDADE.md)) e as decisões do produto da [decisão 0021](decisoes/0021-contratos.md), pendentes de confirmação. Vale para contratos privados: não há licitação, publicação, garantia legal nem outra obrigação de contratação pública.

## Quem faz o quê

| Pessoa | Precisa de | Faz |
|---|---|---|
| Gestor do contrato | Vínculo de gestor com **Gerir contrato** na referência do contrato; para escolher a outra parte, consultar os cadastros da empresa | Abre o rascunho, grava a capa, inclui e retira obras, indica e inativa gestores, envia para formalização, devolve ou descarta o rascunho com motivo, registra e corrige eventos de situação |
| Quem formaliza | Vínculo de aprovador com **Formalizar contrato**, alçada para o valor e verificação em duas etapas | Formaliza ou devolve ao rascunho; não pode ter aberto, alterado, gerido nem enviado o contrato, nem proposto ou aprovado a escolha de fornecedor ligada, nem estar ligado a essas pessoas por delegação |
| Quem consulta | Vínculo com **Consultar** na referência do contrato | Vê a ficha; a outra parte aparece só pelo nome e os gestores pela função |

O administrador da empresa não lê nem altera contrato sem vínculo na referência. Vínculo na obra ou no orçamento não dá acesso ao contrato. Quando não resta gestor com Gerir contrato vigente, o administrador com verificação em duas etapas que tem Consultar no contrato indica o sucessor pela ficha (em Permissões, conceda a si Consultar na referência e abra a ficha); com gestor efetivo, só o gestor indica.

## Tela

`/contratos`: lista dos contratos que a pessoa consulta, abertura do rascunho nas referências em que ela gere, ficha com capa, o que falta para enviar, obras e valores (informado, calculado e diferença), envio e formalização, gestores e situação da execução com eventos.

## Fluxo

1. Em Permissões, o administrador cria a referência do contrato (filha da obra) e concede Gerir contrato e Formalizar contrato a pessoas diferentes, além das regras de Aprovar alteração e Autorizar pagamento nessa referência.
2. O gestor abre o rascunho: recebe o código `CT-NNNNN/AAAA`. O rascunho não autoriza execução, medição nem faturamento.
3. O gestor grava a capa (outra parte, datas, prazo, valor, reajuste, calendário, retenção, campos do tipo e instrumento assinado em Documentos) e inclui as obras com a base do valor: revisão aprovada do orçamento ou escolha de fornecedor aprovada.
4. Com tudo pronto e o valor informado igual ao calculado, o gestor envia. A capa trava e quem pode formalizar recebe a pendência.
5. Quem formaliza confere e formaliza. Não formaliza quem editou, gere ou enviou o contrato, quem propôs ou aprovou a escolha de fornecedor ligada, quem registrou a assinatura do instrumento, nem quem está ligado a essas pessoas por delegação; a alçada do vínculo usado e, quando delegado, a da origem precisam cobrir o valor. O contrato passa a A iniciar e fica disponível às próximas etapas. A formalização interna não equivale a assinatura qualificada.
6. Depois disso, a situação muda só por evento: nesta etapa, pendência administrativa (repetível) e seu encerramento; correção de evento preserva o original.

## Mensagens de recusa

Cada recusa diz o motivo e o que fazer, e termina com "Nada foi gravado." quando nada mudou: execução fora da vigência, outra parte com papel errado, diferença de valor sem tolerância, capa travada, alçada insuficiente, participação no contrato ou na escolha ligada, verificação em duas etapas ausente, último gestor, evento fora da vigência, versão antiga e chave repetida com outro conteúdo. Também: limite de 99.999 contratos por empresa no ano (o próximo código só existe no ano seguinte) e valor com mais de 18 dígitos antes dos centavos.

## Bases de valor depois da formalização

A revisão de orçamento aprovada e a escolha de fornecedor aprovada que sustentam contrato formalizado não são desaprovadas nem anuladas: a tela do orçamento e a da cotação explicam, e a mudança segue por aditivo, em etapa própria. Enquanto o contrato está em rascunho ou enviado, a base ainda pode ser desfeita, e a formalização recusa a base que deixou de valer. Se uma base de contrato formalizado deixar de valer por outro caminho, a ficha mostra um aviso; os caminhos conhecidos estão travados, e o aviso não tem teste que o faça aparecer.

## Quem vê motivos

Motivo de devolução e de descarte e justificativa de evento de situação aparecem a quem gere ou formaliza o contrato, ao administrador com verificação em duas etapas e a quem registrou; os demais leem que há motivo registrado. A mesma regra vale no histórico da empresa.
