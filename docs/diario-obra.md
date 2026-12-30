# Diário de obra, fotos e registros de campo

Issue 28. Regra: OP16 (fonte na [issue](issues/028.md) e na [matriz](MATRIZ-RASTREABILIDADE.md)) e as decisões do produto da [decisão 0026](decisoes/0026-diario-de-obra.md), pendentes de confirmação.

## Quem faz o quê

| Pessoa | Precisa de | Faz |
|---|---|---|
| Quem registra | Vínculo com **Registrar execução** na própria obra (Fiscal, Responsável técnico ou Fornecedor) | Abre a folha do dia, grava o rascunho, anexa e retira fotos, envia para conferência, devolve ao rascunho com motivo e abre nova revisão com motivo |
| Quem envia foto nova | Também **Anexar documentos** na obra | Envia a imagem pela própria tela do diário; sem esse ato, escolhe uma foto já enviada aos documentos da obra |
| Quem confere | Vínculo com **Conferir medição** na própria obra (Fiscal ou Responsável técnico) | Confirma a revisão em conferência ou a devolve ao rascunho com motivo; não confirma a revisão que criou, escreveu, abriu ou enviou |
| Quem consulta | Vínculo com **Consultar** na própria obra | Vê os dias, as revisões, a consulta "como estava em" e baixa o relatório da revisão confirmada; a trilha mostra funções, não e-mails |

O administrador da empresa não vê o diário sem vínculo na obra. Vínculo no contrato ou no orçamento não dá acesso ao diário.

## Tela

`/diario-obra`: escolha da obra, barra fixa no topo com obra, dia, número e situação da revisão (fica visível ao rolar, a partir de 360 px), abertura da folha do dia, lista dos dias registrados, registro do dia (tempo, terreno, equipes, serviços, impedimentos, responsáveis e observações), fotos com progresso do envio, seletor de revisão, consulta "como estava em" (data e hora de Brasília) e relatório. Ao imprimir a página pelo navegador, formulários e navegação ficam de fora.

Quando o servidor recusa ou a rede falha, o que foi digitado continua na tela e a mensagem diz o motivo e como resolver. Repetir o mesmo pedido depois de um tempo esgotado usa a mesma chave de operação: o servidor devolve a resposta já registrada, sem duplicar folha nem foto.

## Fluxo

1. O contrato da obra precisa estar **Em andamento** (ordem de início autorizada, issue 27). Antes disso, a tela diz que o diário começa depois da autorização da ordem de início.
2. Quem registra abre a folha do dia (hoje ou um dia anterior, a partir do início autorizado). Há uma folha por obra e dia.
3. Grava o rascunho quantas vezes precisar e anexa fotos. Para enviar à conferência, a revisão precisa de equipe ou impedimento e de ao menos um responsável.
4. Quem confere confirma ou devolve com motivo. A revisão confirmada é **definitiva**.
5. Para corrigir, quem registra abre nova revisão com motivo; ela começa com o conteúdo da anterior, que continua consultável no seletor de revisão e no relatório.

## Fotos e localização

- A foto entra como documento da categoria **Fotografia** da própria obra, pelo fluxo de documentos (quarentena, inspeção e cópia segura); PNG ou JPEG. O original fica preservado nos documentos da obra.
- O servidor lê o arquivo guardado, confere o resumo SHA-256 e procura a localização no próprio arquivo (EXIF do JPEG ou bloco eXIf do PNG). Achou: grava latitude e longitude com 7 casas e a origem "Lida do próprio arquivo". Não achou: grava "Sem coordenada no arquivo". O arquivo tem dados de localização que o servidor não leu (incompletos, ilegíveis ou em formato não lido, como XMP): grava "Coordenada não lida do arquivo", sem coordenada, e a mensagem lembra que o original nos documentos da obra pode conter a localização. A tela e a API não aceitam coordenada digitada.
- A coordenada aparece só para quem registra ou confere o diário da obra (tela, API e página gerada no servidor); quem só consulta lê "Coordenada visível só para quem registra ou confere o diário desta obra. Em Documentos, quem só consulta recebe esta imagem sem os dados de localização". Na tela Documentos, a imagem baixada ou vista por quem não registra nem confere sai sem os dados de localização (EXIF e XMP); a imagem que não pode ser limpa não é entregue, e a mensagem diz como resolver. O original, com a localização, fica preservado e chega a quem registra ou confere.
- Foto já registrada em outra folha com outra leitura dos dados de localização (dados gravados antes da migração 0054) não é anexada de novo: a mensagem pede uma nova versão da foto em Documentos, na categoria Fotografia da obra. Antes de migrar, `canteiro-db migrate` confere se há a mesma imagem duas vezes na mesma revisão e, se houver, para com a explicação e a saída, sem mudar nada.
- Enviar para conferência usa o que está gravado na folha. Com o formulário diferente do gravado, o primeiro clique avisa e mantém o digitado; para incluir as alterações, grave o rascunho; para enviar sem elas, clique de novo.
- Conflito de versão em Enviar, Confirmar, Devolver, Nova revisão, Anexar e Retirar tem mensagem própria: a tela mostra a situação atual da folha para conferir antes de repetir.
- A mesma imagem não entra duas vezes na revisão, nem como outro documento (mesmo resumo SHA-256): o reenvio depois de a resposta se perder recebe a mensagem de que a imagem já está na revisão.
- Arquivo guardado que não confere com o registro: a foto não é anexada e o fato fica no histórico, gravado à parte do anexo desfeito.
- Só fotos desta obra entram no diário: trocar o identificador por documento de outra obra, de outra empresa, de outra categoria ou com outro resumo é recusado na aplicação e no banco.

## Relatório

O relatório é um arquivo de texto da revisão confirmada escolhida: obra, dia, número da revisão, motivo, conteúdo, trilha e lista de fotos com legenda, local, hora, serviço e resumo SHA-256. Ele não traz coordenadas nem imagens. Versão da imagem sem metadados para divulgação ainda não é gerada (limite registrado na decisão 0026).

## Mensagens de recusa

Cada recusa diz o motivo e o que fazer, e termina com "Nada foi gravado." quando nada mudou: obra sem contrato Em andamento, dia no futuro ou antes do início autorizado, folha já existente no dia, equipe, serviço, impedimento ou responsável inválido, conteúdo fora do rascunho, revisão definitiva, confirmação por quem escreveu, motivo curto, foto de outra obra, foto repetida, arquivo alterado no armazenamento, versão antiga e chave repetida com outro conteúdo. Na versão antiga, com a revisão ainda em rascunho, o formulário mantém o que a pessoa digitou e a tela mostra à parte, em "Gravado agora na folha", o conteúdo que outra pessoa gravou; gravar de novo substitui. O envio de foto que o servidor não abriu diz isso e mantém legenda e local na tela. A folha tem o botão Imprimir, que usa a impressão do navegador.

## Paralisação (issue 30)

Durante a paralisação autorizada do contrato inteiro ou de um grupo, o serviço da frente parada não aparece na lista da folha daquele dia e não é aceito ao gravar, ao anexar foto ligada a ele, ao enviar para conferência nem ao confirmar. A recusa diz o contrato, o número da paralisação e o início, e orienta retirar o serviço do dia; o fato fica registrado pelo gestor como ocorrência de execução irregular na seção Paralisação do contrato. A paralisação só começa depois do último serviço executado registrado em diário confirmado da frente. O dia da retomada já é de execução. Ver a [decisão 0028](decisoes/0028-paralisacao-retomada.md).

## Banco de dados

Tabelas `field_diaries`, `field_diary_revisions` e as de conteúdo (equipes, serviços, impedimentos, responsáveis e fotos), com isolamento por empresa e regras repetidas em gatilhos: data, ato na obra, autores da revisão, transições, conteúdo só em rascunho, revisão confirmada sem mudança nem exclusão, serviço do contrato Em andamento, responsável com vínculo, foto da mesma obra e coordenada só com origem no arquivo. Detalhes em [persistência](persistencia.md) e [modelo de dados](modelo-dados.md).
