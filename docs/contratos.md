# Contratos, partes, regime e vigência

Desde a issue 24, também os serviços contratados (seção própria abaixo e [decisão 0022](decisoes/0022-servicos-contratados.md)).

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

## Serviços contratados (issue 24)

Regras CT-07, CT-08 e CT-09 ([issue](issues/024.md)) e decisões do produto da [decisão 0022](decisoes/0022-servicos-contratados.md), pendentes de confirmação; cálculos na política `C360-CONTRATO-SERVICOS-1` ([cálculos 3.4](regras/calculos.md)).

- Ao incluir a obra, o banco copia os itens da base escolhida: título, item, unidade, quantidade, preço, total, data do preço e de onde veio (orçamento, revisão e item, ou proposta do fornecedor escolhido). Mudanças posteriores no orçamento ou no catálogo não alteram essa cópia. Retirar a obra leva junto os itens dela.
- O valor calculado passa a ser a soma dos itens e das incidências. Os itens de cada obra precisam somar o valor da base.
- Preço digitado ou alterado no orçamento precisa de justificativa de origem do gestor antes do envio. Conta como preço do catálogo só o item com o preço de referência da edição, sem mudança em nenhuma cópia; preço de catálogo alterado à mão ou atualizado por fator ou índice conta como alterado, com a data da aprovação da revisão (revisão 024, B1; decisão 0022, S14). Item sem unidade ou sem preço impede enviar e formalizar: escolha outra base.
- Escolha de fornecedor com item não cotado (omitido, excluído ou equalizado) não é aceita como base: use a revisão aprovada do orçamento (revisão 024, I3; S17).
- Se a revisão base for desaprovada e aprovada de novo depois da inclusão, a obra deixa de valer até ser retirada e incluída de novo, porque a cópia é da aprovação anterior (revisão 024, I2; S16).
- Contrato formalizado com escolha de fornecedor continua com a base valendo mesmo que a cotação fique obsoleta por revisão nova do orçamento; a revisão de origem da cotação não é desaprovada nem devolvida para conferência enquanto o contrato está formalizado (revisão 023-fix, I-A, e revisões 024-fix e 025, I-1; decisão 0021, K21). Escolha cuja revisão de origem voltou para conferência ou foi desaprovada depois da cotação não entra no contrato e, já incluída, faz a obra deixar de valer no rascunho e no envio; a saída é usar a revisão aprovada como base ou fazer nova cotação.
- Incidência percentual: o gestor informa título, item, unidade, taxa, títulos elegíveis, exclusões, outras incidências que entram na base e o rateio entre as obras (soma exata de 100%). A própria incidência nunca entra na base e ciclos são recusados. Cada gravação abre nova versão da lista; as anteriores ficam preservadas.
- Dimensões por obra e unidade; os totais só somam a mesma unidade.
- A ficha mostra o total contratado, o executado e o saldo ainda sem execução; nesta etapa ainda não há execução registrada.
- Enviado ou formalizado, nada muda nos serviços. A formalização marca a revisão base como vinculada a contrato.
- Quem consulta o contrato vê os serviços sem formulários; a justificativa de origem aparece, na ficha e no histórico, só a quem gere ou formaliza o contrato, ao administrador com verificação em duas etapas e a quem registrou (revisão 024, I1; S15).
- A tela marca a obra cuja participação e a parcela de incidência que receberam o resíduo do arredondamento (cálculos 10).


## Empreitada global por etapas (issue 25)

Regras EPG01 e EPG02 ([issue](issues/025.md)) e decisões do produto da [decisão 0023](decisoes/0023-empreitada-global.md), pendentes de confirmação; cálculos na política `C360-CONTRATO-ETAPAS-1` ([cálculos 5.2](regras/calculos.md)).

- O regime aparece no início da seção de etapas, antes de qualquer percentual: preço global mede por percentual acumulado de cada etapa; preço unitário mede por quantidade e não usa etapas.
- Ao incluir a obra, o banco fotografa grupos e etapas da base junto com os serviços, ligando cada item à sua etapa e guardando o nó de origem no orçamento. Itens de subetapa contam para a etapa de cima; item direto no grupo fica fora de etapa.
- A ficha mostra, por grupo e etapa, o valor-base (soma exata dos itens), o peso no preço global, o critério de entrega, os itens com a participação informativa na etapa e o que impede medir por etapa. O preço global é a soma das etapas e precisa fechar com o total dos serviços.
- Grupo sem etapa, etapa sem item, item fora de etapa, etapa sem critério de entrega ou com valor zero e incidência percentual impedem enviar e formalizar, com a indicação do que corrigir. A estrutura se corrige no orçamento (nova revisão aprovada) e com nova inclusão da obra.
- O critério de entrega é gravado pelo gestor ativo, no rascunho, com a versão da etapa e do contrato. O texto aparece na ficha e no histórico a quem gere ou formaliza o contrato, ao administrador com verificação em duas etapas e a quem registrou; quem só consulta lê que há critério registrado (revisão 025, m4; decisão 0023, E9). A leitura direta no banco por quem tem Consultar ainda vê o texto (limite declarado em E9). Enviado ou formalizado, nada da estrutura muda, nem o regime.
- Depois da primeira medição (issue 33), mudança em etapa medida só por suplemento formal (issue 40); o botão aparece desabilitado com a explicação, só no contrato formalizado.
- Quem consulta vê etapas, peso e critério, sem formulários; o critério aparece no histórico só a quem gere ou formaliza o contrato, ao administrador com verificação em duas etapas e a quem registrou.

## Cronograma contratual (issue 26)

Regras CR-01 (base inicial e versões) e CR-02 (calendário), com as decisões do produto da [decisão 0024](decisoes/0024-cronograma-contratual.md), pendentes de confirmação; cálculos na política `C360-CRONOGRAMA-CONTRATO-1` ([cálculos 9.1](regras/calculos.md)).

- A seção "Cronograma contratual" aparece na ficha do contrato formalizado. O calendário vem antes das datas: "Mensal civil" (meses do calendário a partir do início da execução) ou "Mensal de 30 dias" (30 dias corridos). No rascunho, a seção explica que o cronograma só é aberto depois da formalização.
- O gestor ativo abre o **cronograma zero**: o banco grava início e término da execução, calendário, valor e referência do contrato, e gera os períodos e os grupos (códigos de grupo dos serviços contratados). O último período pode ser residual e a tabela o identifica.
- Para cada grupo, o gestor digita o percentual de cada período (duas casas, vírgula ou ponto) e grava, ou usa "Distribuir pelos dias", que reparte o que falta pelos dias de cada período. A mensagem diz se o grupo fecha 100%, quantos pontos faltam ou quantos passam; enquanto não fecha, o valor do período é a parte truncada, e ao fechar o valor-base é repartido sem diferença de centavo.
- Quem tem Aprovar alteração no contrato, com verificação em duas etapas, sem ter preparado a versão e sem gerir o contrato, aprova. A aprovação confere de novo que cada grupo fecha 100% e o seu valor e que a soma é o valor do contrato. Aprovado, nada da versão muda.
- A reprogramação recebe número maior, motivo, a data a partir da qual vale e o término. Término diferente do vigente exige instrumento de prorrogação assinado (documento da categoria Contrato diferente do original) e a memória do novo prazo. A distribuição da versão vigente é copiada pela data de início de cada período (o período residual passa para o período que começa na mesma data quando o término aumenta) e a abertura avisa o grupo que não fecha 100%. Período encerrado antes da vigência fica como estava, com o percentual e o valor; só o que sobra do valor-base é repartido entre os períodos livres. O término fica limitado à vigência atual do contrato até existir o aditivo de vigência.
- Cada versão mostra papel ("Original e vigente", "Original", "Vigente", "Substituída", "Proposta de revisão", "Descartada"), calendário, datas, valor, marcos, a curva acumulada e a tabela com os mesmos números. A comparação mostra o cronograma zero, a vigente e a proposta lado a lado. Cada versão pode ser exportada em CSV.
- A proposta pode ser descartada com motivo; o número não é reutilizado. Motivo, memória e motivo do descarte aparecem só a quem gere ou formaliza o contrato, a quem aprova alterações nele, ao administrador com verificação em duas etapas e a quem registrou.
- Execução acumulada no primeiro período da reprogramação, aditivo de prazo e intervalos além do mensal ficam para as issues 40 e 42.

## Ordem de início (issue 27)

Regra CT-05 (Adaptada), com as decisões do produto da [decisão 0025](decisoes/0025-ordem-de-inicio.md), pendentes de confirmação; cálculo na política `C360-ORDEM-INICIO-1` ([cálculos 9.2](regras/calculos.md)).

- A seção "Ordem de início" aparece na ficha do contrato, depois do cronograma, com o atalho "Ir para a ordem de início" no topo da ficha. Antes da formalização, ela explica que a ordem existe a partir do contrato formalizado com cronograma aprovado. Aprovar orçamento, escolher fornecedor, formalizar ou aprovar o cronograma não iniciam a execução: a situação continua A iniciar.
- O gestor ativo prepara a ordem informando emissão, início da execução (como estão no documento assinado) e o documento formal: um documento da categoria Contrato da referência, com assinatura registrada na versão vigente, diferente do instrumento do contrato e dos documentos das reprogramações. O sistema grava número, prazo pactuado, término, escopo (ficha e cronograma, com versões), partes, valor e vigência. A preparação recusa emissão no futuro, início antes da emissão, execução fora da vigência e execução fora do cronograma aprovado, nessa ordem, dizendo o que corrigir.
- O resumo final da ordem mostra o que será autorizado: escopo, partes, emissão, início, término previsto, prazo pactuado com os dias corridos, valor do contrato, vigência "sem alteração pela ordem", documento e preparação. Abaixo, as pendências corrigíveis, cada uma com o caminho para resolver: início ainda não chegou, contrato ou cronograma mudados depois da preparação, documento que deixou de estar assinado, contrato sem gestor ativo e exigências técnicas do início da execução (ART, RRT, licença ou atuação) pendentes no início ou hoje.
- Quem tem Formalizar contrato no contrato, com alçada para o valor e verificação em duas etapas, sem ter preparado a ordem, sem gerir o contrato e sem ligação por delegação com essas pessoas, autoriza. A autorização passa a situação para Em andamento a partir do dia de início, uma única vez, com evento no histórico de situação. A vigência não muda. Reenviar, autorizar de novo ou preparar outra ordem depois do início é recusado com a mensagem de que a ordem vale uma única vez e o prazo não é duplicado.
- A ordem em preparação pode ser descartada pelo gestor com motivo (10 a 1.000 caracteres); o número não volta. Autorizada ou descartada, a ordem é definitiva. O evento de início não aparece entre os eventos que podem ser corrigidos.
- A preparação abre pendência para quem pode autorizar; a autorização avisa os gestores ativos. Quem só consulta vê as ordens e o resumo, sem formulários e sem o motivo do descarte.
- Correção da revisão 027 (migração 0052): com pendência administrativa aberta a partir de A iniciar, a ficha, a preparação e a autorização dizem que o contrato está em pendência (não que a execução começou) e mostram a saída: encerrar a pendência na seção Situação da execução, descartar a ordem preparada antes, porque o contrato mudou, e preparar outra. O início da execução não antecede a data do último registro de situação do contrato. Cada linha de exigência técnica diz em qual referência resolver (o contrato ou a obra). O instrumento de prorrogação não pode ser o documento de uma ordem de início viva. Depois da ordem autorizada, a reprogramação mantém o término da versão vigente, na abertura e na aprovação; a mudança do prazo de execução depois do início depende de aditivo, que ainda não existe (decisão 0025, O17 a O20, pendentes de confirmação).
- Correção das revisões 027-fix e 028 (migração 0054): o último registro de situação conta pela correção mais recente de cada evento, e não pela data original. Se, depois desse registro, o prazo pactuado não cabe mais na vigência, a ficha, a preparação, a autorização e o banco dizem que nenhum início termina dentro dela e que a ampliação depende de aditivo, que ainda não existe; descartar e preparar outra ordem não resolve, e a mensagem diz isso. Sem autorizador possível, a ficha pede o vínculo Formalizar contrato a uma pessoa que nunca teve Gerir contrato neste contrato e não tem ligação por delegação com quem preparou ou gere (decisão 0025, O8 e O18).
- Mudança do início depois da autorização e aditivo de vigência ficam para as etapas próprias (issue 40 e seguintes). Paralisação e retomada por ordem chegaram na issue 30 (seção abaixo).

## Paralisação, retomada e ajuste de prazo (issue 30)

Regras PA-01 e PA-02 (Adaptadas), com as decisões do produto da [decisão 0028](decisoes/0028-paralisacao-retomada.md), pendentes de confirmação; cálculo na política `C360-PARALISACAO-2` ([cálculos 9.3](regras/calculos.md)).

- A seção "Paralisação" aparece na ficha do contrato depois da ordem de início, com o atalho "Ir para a paralisação". Antes da ordem de início autorizada, ela explica que a paralisação existe a partir daí.
- A linha do tempo mostra, para o contrato inteiro e para cada grupo do cronograma aprovado: dias de paralisação retomados, prazo formal da execução, dias ainda não consolidados, paralisação em aberto (com a contagem provisória até hoje e o que falta para retomar: ordem com data, justificativa e termo assinado, preparada pelo gestor e autorizada por quem tem Formalizar contrato), projeção do término e fim da vigência "sem alteração pela paralisação". Quando a projeção passa do fim da vigência, a frente diz que ampliar a vigência depende de aditivo, que ainda não existe nesta versão.
- O gestor ativo prepara a ordem de paralisação: frente (contrato inteiro ou um grupo), emissão, início, retomada estimada opcional, causa, justificativa, responsável (gestor ativo), percentual físico executado até o início (por exemplo 42,50), evidência de comunicação à outra parte, termo assinado próprio e ao menos uma foto histórica com data até o início. Preparar não para a execução.
- Quem tem Formalizar contrato, com alçada, verificação em duas etapas e sem gerir o contrato nem ter preparado a ordem, autoriza a partir do dia de início. A do contrato inteiro passa a situação para Paralisado; a parcial deixa o restante Em andamento. Uma segunda paralisação que se sobrepõe à outra da mesma frente, ou qualquer uma enquanto houver a do contrato inteiro, é recusada com o número e as datas da outra.
- Retomada por ordem própria: dia da retomada (o primeiro dia de execução), emissão, justificativa, documento assinado e fotos de vistoria opcionais. Os dias contam do início até a véspera da retomada (10/03 a 13/03 são 3 dias). A autorização segue a mesma regra e volta a situação para Em andamento.
- Registro de ajuste de prazo: depois da retomada, o gestor prepara o registro com justificativa e documento; o sistema calcula dias, término anterior, novo término e a memória. Quem tem Aprovar alteração aprova; depois de aprovado o cronograma com esse término (seção Cronograma), o gestor aplica uma única vez. O prazo formal da frente muda; a vigência, o preço e o escopo não. Paralisação parcial só muda o prazo daquele grupo.
- Durante a paralisação, o diário não aceita serviço da frente parada naquele dia; o gestor pode registrar ocorrência de execução irregular, que não autoriza o fato nem libera cobrança. Documentos, qualidade, cronograma, caixa de pendências e histórico continuam disponíveis. A lista completa está em [ISSUE-030](validacao/ISSUE-030.md).
- Quem só consulta vê a linha do tempo e os atos, sem formulários e sem os textos livres de outras pessoas.

## Medições: capa, competência e cronologia (issue 31)

Regras MED01, MED02, MED03 e MED06, com as decisões do produto da [decisão 0029](decisoes/0029-medicoes-capa-cronologia.md), pendentes de confirmação.

- A seção "Medições" aparece na ficha do contrato com o atalho "Ir para as medições". Antes da ordem de início autorizada, explica que a medição existe a partir daí.
- Quem tem Registrar execução na obra (e Consultar no contrato) prepara a capa: obra do contrato, tipo, parcial ou final, período, cronograma (com motivo se atrasado), ritmo, percentual físico acumulado, justificativa e evidências existentes (folhas confirmadas do diário no período, documentos e não conformidades). A ficha sugere o próximo período da cronologia e explica os dois tipos: **Sem avanço** registra a competência sem execução, com valor zero e sem parcela faturável; **Medição financeira** terá quantitativos e valores (issue 32) e, nesta versão, fica em rascunho.
- Uma capa aberta por contrato; o número é dado pelo sistema. Período sobreposto ou com lacuna em relação à última medição é recusado com o número e as datas dela. Medição financeira de mês inteiro paralisado é recusada; a ficha sugere Sem avanço.
- Mudar o contrato ou a obra do rascunho com evidências pede confirmação; confirmada, as evidências são conferidas de novo e as que não servem saem (a mensagem diz quantas).
- Quem tem Conferir medição, com verificação em duas etapas e sem ter escrito o rascunho, registra o Sem avanço a partir do último dia do período e reabre a última medição registrada, com motivo. Medição com sucessora não é reaberta; a mensagem diz qual é a sucessora e, se ela estiver em rascunho, que basta descartá-la.
- Quem só consulta vê a cronologia, sem formulários.
