# ART, RRT, licenças e obrigações técnicas

A página `/obrigacoes-tecnicas` (issue 14) controla registros técnicos, atuações de profissionais e exigências por atividade em cada referência de acesso (obra, contrato, orçamento ou projeto). Regras: RT-04, ORC24, ORC25, BR11, BR12 e BR13 da [matriz](MATRIZ-RASTREABILIDADE.md). Decisões pendentes de confirmação em [0011](decisoes/0011-obrigacoes-tecnicas.md). Fontes e situação de conferência em [normas técnicas](fontes/normas-tecnicas.md).

O sistema confere datas, atividades, documentos anexados e atuações. Ele **não** consulta, autentica nem declara regularidade de documento no conselho. A consulta ao conselho é um ato humano registrado com data, fonte e evidência.

## O que a página mostra

- **Referência:** só as referências que a pessoa consulta. Registros de uma referência não valem para outra, sem herança entre obra, contrato e orçamento.
- **Pendências:** cada exigência avaliada na data e no evento escolhidos (finalizar orçamento, aprovar orçamento, início da execução, medição, aceite técnico), com o que falta, a origem da regra e quem pode resolver. Vencimentos (30 dias) e substituições aparecem como alerta. Desde a issue 15, o pedido de exceção entra na caixa de [Pendências](notificacoes.md) de quem pode decidir, e o registro com fim de vigência, na de quem gere, com lembretes (decisão 0013).
- **Documentos técnicos:** ART, RRT, licença ou alvará, seguro, garantia e CNO, com número, atividades cobertas, profissional e conselho (ART e RRT), emissor, vigência, documento anexado, consultas registradas e ligações.
- **Atuações:** quem responde por cada atividade, com período. O relatório de responsáveis técnicos (ORC24) mostra atividade, profissional, registro no conselho, cargo e empresa, ART ou RRT e, à parte, quem digitou.
- **Exigências e exceções:** exigências por atividade e evento, com origem (norma, contrato ou política da empresa) e localização; pedidos de exceção com fundamento e decisão.
- **Fontes:** catálogo versionado (`RT-BR-2026.12`), com a situação de conferência de cada fonte.

## Regras aplicadas

1. **Uma atividade não satisfaz outra** (RT-04, critério 1). ART de orçamento não atende exigência de execução; a pendência diz que o registro cobre outra atividade.
2. **Registro só compõe o evento na data do evento** (critério 2): vigência do registro, situação ativa, documento anexado, profissional ativo e atuação designada que contenha a data. Atuação encerrada não volta a valer sem nova atuação; o fim não pode ser retroativo.
3. **SICOP não é dispensa legal** (ORC25, critério 3). A ausência do campo ART/RRT nos tipos Projetos, Manutenção e Serviços do formulário histórico (SIC-012 pp. 1-2) aparece só como texto fixo de orientação no formulário de exceção; a nota por tipo de orçamento depende do orçamento (issue 18) e não existe nesta etapa (revisão 014, M-6). Não aplicabilidade exige norma do catálogo com artigo, cláusula de contrato com o documento, ou exceção da empresa; em todos os casos, decidida por outra pessoa. Fontes do SICOP não são oferecidas nem aceitas como fundamento.
4. **Substituição conserva o anterior** (BR11, critério 4). O novo registro vale a partir da data de efeito; o anterior mantém número, profissional e período e mostra "Substituído por". Corresponsabilidade, participação técnica e subcontratação também são ligações.
5. **Documento fictício bloqueado** (critério 4). Números provisórios ou de teste (dígito repetido, sequência simples, "TESTE", curtos demais) são recusados; o mesmo número, normalizado, não se repete na empresa; o mesmo arquivo não comprova dois números.
6. **ORC24:** o responsável técnico do orçamento é o profissional designado como elaborador, não quem digitou.
7. **ORC25:** ao finalizar o orçamento, a exigência da aprovação aparece como aviso; ao aprovar, bloqueia. A exigência de elaborador designado pode ser conferida na finalização.
8. **BR12:** registro posterior ao início da execução gera aviso de tempestividade, sem apagar o registro. ART e RRT exigem a data de registro desde a revisão 014; registro antigo sem a data mostra "data de registro não informada; não foi possível conferir a tempestividade". O prazo de RRT por grupo de atividade não é calculado (texto oficial pendente de conferência).
9. **BR13:** CNO é dado de apoio; o cadastro local não é inscrição na Receita.
10. **Exceção no tempo** (revisão 014, M-2): a exceção aprovada vale para datas a partir do dia da decisão; a revogada deixa de valer para datas a partir do dia da revogação. A consulta por data mostra o que valia naquele dia.
11. **Retirada de exigência** (revisão 014, I-1; [decisão 0011](decisoes/0011-obrigacoes-tecnicas.md), T14): motivo de ao menos 40 caracteres, sem frase genérica. Exigência de norma ou de contrato só é retirada depois de exceção aprovada, sem prazo, com fundamento em norma ou contrato, decidida por outra pessoa que não seja quem retira nem esteja ligada a ela por delegação; a exceção que fundamentou a retirada não é revogada. Exigência de política própria não é retirada por quem tem pedido de exceção aberto para ela.
12. **Número único** por tipo; em ART e RRT, por conselho e UF; em licença, seguro e garantia, por emissor (sem diferença de maiúsculas e espaços), porque órgãos e seguradoras diferentes podem usar o mesmo número (revisão 014, M-5).

## Quem faz o quê

- **Gerir obrigações técnicas** (`manage_technical`), só para gestor e responsável técnico: cadastrar registros, anexar documento, registrar consulta, ligar, encerrar, invalidar, designar e encerrar atuação, definir e retirar exigência, pedir e revogar exceção.
- **Aprovar exceção técnica** (`approve_technical_exception`), só para aprovador e responsável técnico: aprovar ou recusar exceção, e revogá-la. Quem pediu não decide, nem quem recebeu dele esse ato por delegação, nem quem delegou Gerir obrigações técnicas a quem pediu.
- Escolher profissional e empresa exige também a capacidade de consultar cadastros (issue 11). O administrador da empresa vê as referências, mas não recebe esses atos automaticamente.
- Quem só consulta vê pendências, registros e atuações, sem e-mails de pessoas nem listas de escolha. No histórico protegido, o autor dos atos técnicos aparece como "Equipe técnica da referência" para quem não gere nem aprova exceção na referência (revisão 014, M-4).

## Proteções

- Banco (migrações `0022_technical_obligations.sql` e `0024_technical_review.sql`): RLS por empresa e autoria; dados do registro imutáveis depois de gravados (só documento, situação e fim mudam, uma vez); número normalizado derivado do número (restrição); número único conforme a regra 12; arquivo de uma só referência e de um só número, com trava pelo resumo do arquivo contra duas gravações simultâneas; data de registro em ART e RRT; encerramento do registro e da atuação a partir de hoje (fuso de São Paulo); prazo de exceção não anterior a hoje; consultas e ligações só de inclusão; atuação sem sobreposição aberta; exceção decidida por outra pessoa, fora de delegação, com vínculo vigente conferido (`decision_grant_holder`, `delegation_peers`) e com a exigência ainda ativa na mesma versão; retirada conforme a regra 11; delegação de um salto, sem ampliar a origem.
- Ficam só na aplicação: a frase genérica no motivo da retirada e na justificativa (o banco confere o tamanho), a data de registro não futura, o início retroativo da atuação (permitido, ver T16) e a escolha de profissional, documento e empresa entre os oferecidos.
- Limite: a autoria no banco vem de `canteiro.actor_id`, que a aplicação define e que quem controla a conexão do papel de execução também consegue definir. As conferências do banco protegem contra erro da aplicação, não contra uso indevido dessa credencial.
- Toda mutação exige origem, CSRF e chave de operação; repetir a chave devolve o mesmo resultado; outro conteúdo com a mesma chave é recusado. Versão antiga é recusada com orientação para atualizar.
- Referência de outra empresa ou fora do acesso recebe a mesma resposta de inexistente (`404`).
- Auditoria na cadeia protegida da issue 9, com rótulos em português; quem pediu a exceção recebe aviso da decisão.

## Integração posterior

As avaliações não são gravadas. Os eventos de orçamento, execução, medição e aceite (issues 18, 21, 34 e 39) chamam a avaliação no próprio evento e gravam o resultado junto do ato. Cenários compostos ficam na issue 70.
