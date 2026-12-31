# Permissões, responsabilidades e alçadas

Implementação da issue [#8](https://github.com/tjsasakifln/canteiro-360/issues/8). Página: `/permissoes`. A base é a integração técnica da [PR #79](https://github.com/tjsasakifln/canteiro-360/pull/79).

## Uso

1. Entre na conta e escolha a empresa em **Empresas**. A empresa ativa aparece no início da página.
2. Um administrador com verificação em duas etapas identifica a obra, os contratos ligados a ela e os orçamentos individuais de cada contrato. Essas referências organizam o acesso. Não formalizam contratos nem substituem o cadastro completo das etapas posteriores.
3. Conceda à pessoa um vínculo específico: obra, contrato ou orçamento individual, função, tarefas, limite monetário por ato, início e término. A pessoa deve participar da empresa. Acesso à obra não concede acesso automático a seus contratos; acesso ao contrato não libera seus orçamentos. O orçamento tem referência própria e depende de concessão expressa.
4. Configure a regra para aprovação de orçamento, alteração, autorização de pagamento ou aceite técnico. Defina o valor a partir do qual serão exigidas duas pessoas e se o proponente fica impedido de aprovar.
5. A pessoa autorizada propõe um pedido com acréscimo e redução separados. Os responsáveis conferem a versão, os valores e os impedimentos antes de decidir. O pedido registra alçada; não executa pagamento, mede serviços ou altera um contrato.

Concessão, delegação, encerramento de direitos e decisão exigem confirmação em duas etapas. Os comandos sensíveis apresentam uma conferência antes da gravação. Falhas preservam campos compatíveis da mesma pessoa e empresa. Desde a issue #9, os comandos aceitam a chave de operação do cabeçalho `Idempotency-Key`: a mesma chave e o mesmo conteúdo devolvem o resultado já gravado, sem repetir o efeito. Esta página ainda não envia a chave; após perda de resposta, confira os registros antes de repetir uma criação. Veja o [guia de auditoria e concorrência](auditoria-concorrencia.md).

Campos ainda não gravados são protegidos nas trocas de formulário e na navegação interna. Retomar a página exige consultar novamente a sessão, a empresa e os direitos antes de restaurar o rascunho compatível. A conservação na memória da aba não representa gravação no servidor.

## Papéis e tarefas

O papel delimita tarefas possíveis; cada vínculo concede expressamente um subconjunto, incluindo consulta. Um papel sem vínculo não concede direito.

| Papel | Tarefas que podem ser concedidas |
|---|---|
| Leitor e cliente | Consulta |
| Gestor | Consulta, proposta de alteração, anexar documentos, editar cadastro da obra (só em obra), gerir projeto (só em projeto) e gerir obrigações técnicas |
| Orçamentista | Consulta, edição e conferência de orçamento como atos separados, proposta de alteração e anexar documentos |
| Fiscal | Consulta, registro de execução, conferência de medição, proposta de alteração e anexar documentos |
| Responsável técnico | Tarefas do fiscal, aceite técnico, gerir projeto (só em projeto), gerir obrigações técnicas e aprovar exceção técnica |
| Aprovador | Consulta, aprovação de orçamento, alteração ou autorização de pagamento, e aprovar exceção técnica |
| Financeiro | Consulta, registro de pagamento e anexar documentos |
| Fornecedor | Consulta, registro de execução e proposta de alteração |
| Suporte | Consulta, obrigatoriamente com término |

"Anexar documentos" (issue 10) permite enviar arquivos e novas versões, registrar assinatura externa e retirar documento na referência; baixar e ver prévia exigem consulta na referência exata. Detalhes no [guia de documentos](documentos.md) e na [decisão 0003](decisoes/0003-documentos.md).

Cadastros da empresa (issue 11) não usam papéis por obra: há permissões por pessoa na empresa (Consultar cadastros, Cadastrar e alterar, Ver CPF completo, Consultar e Alterar contas bancárias). Administrador consulta e, com verificação em duas etapas, cadastra; CPF completo e contas bancárias nunca são implícitos. Ao retomar um vínculo encerrado ou vencido, essas permissões sensíveis são retiradas e exigem nova concessão. Designar profissional numa obra não concede acesso. Ver o [guia de cadastros](cadastros.md) e a [decisão 0006](decisoes/0006-cadastros.md).

"Editar cadastro da obra" (issue 12) permite alterar natureza, localização, dimensão, trechos, rateio por município, vínculos de contrato e identificações externas na carteira. Só pode ser concedido numa obra, nunca em contrato ou orçamento. A carteira mostra só as obras com consulta, também no mapa, na busca e nos totais. Ver o [guia da carteira](carteira.md) e a [decisão 0009](decisoes/0009-carteira.md).

"Gerir projeto" (issue 13) permite alterar o cadastro do projeto, gravar e descartar rascunho do escopo, iniciar a execução, registrar andamento, partes interessadas e decisões e encerrar o projeto. Só pode ser concedido num projeto, ao gestor ou ao responsável técnico. Projeto tem referência de acesso própria, sem herança da obra vinculada. Aprovar o escopo usa Aprovar alteração com impacto zero, e quem editou não aprova; aceitar entrega usa Dar aceite técnico, e quem registrou ou responde pela entrega não aceita. Ver o [guia de projetos](projetos.md) e a [decisão 0010](decisoes/0010-projetos.md).

"Gerir obrigações técnicas" (issue 14) permite cadastrar ART, RRT, licenças, seguros, garantias e CNO, anexar documento, registrar consulta ao conselho, ligar e substituir registros, designar atuações, definir exigências e pedir exceção. "Aprovar exceção técnica" decide a não aplicabilidade com fundamento; quem pediu não decide, nem por delegação. Escolher profissional exige também consultar cadastros. Ver o [guia de obrigações técnicas](obrigacoes-tecnicas.md) e a [decisão 0011](decisoes/0011-obrigacoes-tecnicas.md).

"Consultar catálogos", "Preparar edições de catálogo" e "Revisar e disponibilizar edições" (issue 16) valem para a empresa inteira, como as permissões de cadastros, e só o administrador vigente as concede. O administrador consulta catálogos sem concessão, mas não prepara nem disponibiliza. Quem preparou a edição, enviou o arquivo ou registrou conversão usada por ela não a disponibiliza, mesmo com as duas permissões. Ver o [guia de catálogos](catalogos-custos.md) e a [decisão 0014](decisoes/0014-catalogos-custos.md).

As mesmas três permissões valem para composições e conjuntos de parâmetros (issue 17): consultar, preparar rascunhos e publicar. Quem editou um rascunho não o publica, mesmo com as duas permissões; quem só consulta não vê os e-mails de quem preparou e publicou. Ver o [guia de composições](composicoes-precos.md) e a [decisão 0015](decisoes/0015-composicoes-precos.md).

O orçamento (issue 18) é lido por quem tem Consultar ou Editar orçamento na referência exata do orçamento, ou pelo administrador; vínculo na obra ou no contrato não basta. Editar exige também ser gestor ativo, indicado pelo administrador, e ter a reserva de edição da revisão em conferência. Criar orçamento, grupos de serviço e indicar ou inativar gestores é do administrador com verificação em duas etapas. Incluir serviço pelo código de catálogo exige também Consultar catálogos. Ver o [guia de orçamentos](orcamentos.md) e a [decisão 0016](decisoes/0016-orcamentos.md).

A conferência e a aprovação do orçamento (issue 21) usam a mesma referência exata. Finalizar exige Conferir orçamento; devolver, Conferir ou Aprovar orçamento; aprovar e desaprovar, Aprovar orçamento com verificação em duas etapas, alçada que cubra o total da revisão (na desaprovação, o total aprovado) e a regra de aprovação da referência do orçamento (sem regra, aprovar é recusado). Com "quem propõe fica impedido", não aprova nem desaprova quem alterou a revisão em qualquer versão (planilha, cronograma, cabeçalho ou responsabilidade técnica do orçamento), quem a finalizou nem quem está ligado a eles por delegação nos atos Editar, Conferir ou Aprovar orçamento; com essa regra, ou sem regra, quem alterou também não finaliza; o administrador não tem esses atos sem vínculo. Acima do valor da regra, são exigidas duas aprovações independentes do mesmo conteúdo, e desfazer essa aprovação exige o mesmo número de confirmações independentes. Ver a [decisão 0019](decisoes/0019-conferencia-aprovacao-orcamentos.md).

As cotações (issue 22) usam dois atos novos, concedidos só na referência de um orçamento: **Conduzir cotação**, só para o orçamentista, e **Aprovar escolha de fornecedor**, só para o aprovador, com alçada que cubra o total equalizado e verificação em duas etapas. Quem criou a cotação, equalizou, confirmou a comparação ou propôs a escolha, quem responde por fornecedor na cotação e quem está ligado a uma dessas pessoas por delegação nesses atos não decide. Uma aprovação basta nesta etapa: a regra de aprovação configurada nesta tela (quantidade de aprovações acima de um valor) **não se aplica** a Aprovar escolha de fornecedor, e a tela só a oferece para os outros atos de aprovação. Quem responde por fornecedor não pode ter vínculo no orçamento, e o banco recusa vínculo novo para essa pessoa enquanto responde, assim como promovê-la a administradora, incluí-la como gestora do orçamento ou conceder a ela permissão de cadastros. Documentos da categoria Proposta de fornecedor são lidos por quem os enviou e, ligados a proposta, por quem tem vínculo no orçamento só depois do encerramento do recebimento (lacre, decisão 0020 C7); enviar exige Conduzir cotação. A restrição de promoção e de permissão de cadastros vale enquanto a cotação está em preparação ou aberta para propostas e o convite da pessoa está ativo; termina no encerramento do recebimento, no cancelamento, na retirada ou no declínio (revisão 022-fix, I-3). Desde a revisão 023-fix (I-B, decisão 0020 C21), a promoção a administradora continua recusada depois do encerramento do recebimento, até a cotação ser cancelada ou substituída por nova rodada, ou o convite ser retirado antes do encerramento. Como cotação com escolha pendente ou aprovada não é cancelada e o convite não é retirado depois do encerramento, a restrição é permanente na prática quando há escolha pendente ou aprovada, e também com convite declinado (revisão 024-fix, I-2; quando ela deve terminar é a pergunta pendente C22). Ver a [decisão 0020](decisoes/0020-cotacoes-privadas.md).

Os contratos (issue 23) usam dois atos novos, concedidos só na referência de um contrato: **Gerir contrato**, só para o gestor, e **Formalizar contrato**, só para o aprovador, com alçada que cubra o valor informado e verificação em duas etapas. Ler o contrato exige Consultar na própria referência do contrato; o administrador não lê sem vínculo. Quem abriu, alterou, gere ou enviou o contrato, quem propôs ou aprovou a escolha de fornecedor ligada, quem registrou a assinatura do instrumento (pendente de confirmação) e quem está ligado a essas pessoas por delegação nesses atos não formaliza; a alçada do vínculo usado e, se delegado, a da origem precisam cobrir o valor. Sem gestor vigente, o administrador com verificação em duas etapas e Consultar no contrato indica o sucessor. Enviar exige as regras de Aprovar alteração e Autorizar pagamento configuradas na referência do contrato. Uma formalização basta nesta etapa. Ver a [decisão 0021](decisoes/0021-contratos.md).

O cronograma contratual (issue 26) não cria ato novo. Abrir, distribuir e descartar versão exigem o gestor ativo do contrato (indicação vigente e Gerir contrato). Aprovar exige **Aprovar alteração** vigente na referência do contrato, com verificação em duas etapas; a alçada é conferida sobre zero, porque o cronograma não muda o valor. Quem abriu ou distribuiu a versão, quem é ou foi gestor indicado, quem tem Gerir contrato vigente e quem está ligado a essas pessoas por delegação nesses atos não aprova (opção mais restritiva, pendente de confirmação). O banco repete essas regras. Ver a [decisão 0024](decisoes/0024-cronograma-contratual.md).

A ordem de início (issue 27) não cria ato novo. Preparar e descartar exigem o gestor ativo do contrato (indicação vigente e Gerir contrato). Autorizar exige **Formalizar contrato** vigente na referência do contrato, com alçada para o valor do contrato (e a da origem, quando delegado) e verificação em duas etapas. Quem preparou a ordem, quem é ou foi gestor indicado, quem tem ou teve Gerir contrato na referência (vínculo vigente, revogado, vencido ou delegado, com ou sem indicação de gestor; revisão 027, I2) e quem está ligado a essas pessoas por delegação nesses atos, inclusive por delegação já revogada, não autoriza nem recebe a pendência (opção mais restritiva, pendente de confirmação). O banco repete vínculo, alçada e segregação; a passagem para Em andamento só acontece pela ordem autorizada. Ver a [decisão 0025](decisoes/0025-ordem-de-inicio.md).

A paralisação (issue 30) também não cria ato novo. Preparar e descartar paralisação, retomada e registro de ajuste, aplicar o registro aprovado e registrar ocorrência de execução irregular exigem o gestor ativo do contrato. Autorizar paralisação e retomada exige **Formalizar contrato** com alçada para o valor e verificação em duas etapas; aprovar o registro de ajuste exige **Aprovar alteração** no contrato, com verificação em duas etapas. Nos dois casos, quem preparou o ato (na retomada, também quem preparou a paralisação), quem gere ou geriu o contrato e quem tem ligação por delegação com essas pessoas não decide nem recebe a pendência (opção mais restritiva, pendente de confirmação). O banco repete vínculo, alçada e segregação. Ver a [decisão 0028](decisoes/0028-paralisacao-retomada.md).

A medição (issue 31) também não cria ato novo. Preparar a capa, gravar o rascunho, escolher evidências, mudar contrato ou obra e descartar o rascunho exigem **Registrar execução** vigente na obra da medição (nas duas obras, ao mudar) e **Consultar** no contrato (nos dois, ao mudar). Registrar o Sem avanço e reabrir exigem **Conferir medição** vigente na obra, com verificação em duas etapas; quem escreveu o rascunho não registra, conferido também pelo banco com a lista de autores ([decisão 0029](decisoes/0029-medicoes-capa-cronologia.md), M14). Nenhum desses atos libera faturamento.

O diário de obra (issue 28) não cria ato novo. Abrir a folha, gravar o rascunho, anexar e retirar fotos, enviar para conferência e abrir nova revisão exigem **Registrar execução** vigente na própria obra; enviar foto nova pela tela exige também **Anexar documentos** na obra. Confirmar exige **Conferir medição** na própria obra e não ter criado, escrito, aberto ou enviado a revisão (o banco mantém a lista de autores). Devolver ao rascunho aceita qualquer dos dois atos, com motivo. Consultar o diário exige **Consultar** na própria obra; o administrador da empresa sem vínculo na obra não vê o diário (opções mais restritivas, pendentes de confirmação). O banco repete ato, obra e segregação. Ver a [decisão 0026](decisoes/0026-diario-de-obra.md).

Qualidade e advertências (issue 29) também não criam ato novo. Abrir não conformidade, anexar evidência da constatação, devolver e encerrar exigem **Conferir medição** vigente na própria obra; o responsável pela correção é escolhido entre quem tem **Registrar execução** na obra, e só ele anexa a evidência da correção e informa a correção. Encerrar exige não ser o responsável, quem informou a correção nem autor de evidência da correção do ciclo. Advertência: prepara gestor ativo do contrato formalizado de despesa da obra (Gerir contrato e registro ativo de gestor); emite outro gestor ativo que não escreveu a revisão; destinatário é pessoa com papel **Fornecedor** e Consultar no contrato, a única que responde. Rascunho só para gestores ativos. O banco repete ato, obra, contrato e segregação. Ver a [decisão 0027](decisoes/0027-qualidade-advertencias.md).

Administrador configura direitos, mas não recebe função técnica ou aprovação financeira automaticamente. A consulta aos valores dos pedidos exige vínculo no escopo exato da obra, do contrato ou do orçamento. Funções distintas exigem vínculos pertinentes; múltiplos papéis não anulam conflito de interesse.

## Valores, política e conflito

Valores usam `Money`, são transmitidos como texto e rejeitam mais de duas casas decimais. Acréscimo e redução são magnitudes não negativas independentes. A maior delas define a alçada. Acréscimo de R$ 100,00 e redução de R$ 100,00 exigem alçada de R$ 100,00 e continuam contendo acréscimo. O saldo líquido não reduz a exigência.

O limiar é inclusivo: ao atingir o valor configurado, vale a quantidade definida de uma ou duas aprovações. Abaixo dele, é necessária uma aprovação. Cada pessoa precisa de alçada suficiente para todo o valor; limites individuais não são somados.

Conflitos explicitamente declarados sempre impedem a pessoa e o titular de sua delegação. A opção de segregação acrescenta o proponente ao impedimento. Quando a segregação é exigida, delegar a própria alçada não permite aprovar a própria proposta por intermédio de outra pessoa.

Dupla aprovação exige pessoas com poderes independentes. Duas assinaturas da mesma pessoa, dois delegados do mesmo titular ou titular e delegado não atendem à exigência. Ao completar o quórum, são revalidadas as concessões atuais das assinaturas pendentes, inclusive fonte da delegação e participação na empresa.

## Delegação e responsabilidade contínua

O titular de concessão direta, vigente e confirmado em duas etapas pode delegar para outra pessoa ativa da mesma empresa. A delegação conserva o escopo exato da obra, do contrato ou do orçamento, restringe-se às tarefas concedidas, não aumenta o valor e termina dentro da validade da fonte. O motivo é obrigatório e permanece no vínculo e na auditoria. Vínculos restritos à consulta não podem delegar. Não há redelegação nesta etapa.

Substituição identifica uma delegação durante ausência do titular. Não cria segunda autoridade independente. O prazo efetivo considera também a participação na empresa de quem atua e do titular da fonte. Encerrar ou vencer a concessão original ou uma dessas participações interrompe os direitos dependentes na próxima operação, inclusive com a sessão já aberta.

Gestor, responsável técnico ou aprovador podem ser necessários continuamente. O titular e sua participação devem estar ativos, sem vencimento automático. Antes de retirar o último titular, cadastre sucessor direto que cubra cada tarefa e limite obrigatório. Mesmo papel com apenas consulta, valor menor, início futuro ou prazo de término não cumpre a sucessão. A proteção alcança encerramento do membro e operações concorrentes.

## Versões e histórico

Cada comando confere empresa selecionada, versão do contexto e versão da organização. Delegações, revogações e decisões conferem também versões do vínculo e do pedido. A identidade vem da sessão, nunca do corpo enviado pelo navegador.

O pedido guarda proponente, versão, valores, conflitos e fotografia da política. Nos módulos consumidores, autores e conferentes devem ser identificados a partir dos registros do servidor e inseridos nos impedimentos exigidos pela política; uma lista enviada pelo cliente não pode omitir participantes efetivos. Revisar insere nova versão; decisões anteriores continuam no histórico, mas não aprovam a revisão. Política alterada exige revisar pedidos pendentes. Decisões definitivas permanecem históricas e não podem ser reescritas por revisão.

Versões de pedidos e assinaturas são somente de inserção para a identidade de execução. Configuração e decisões geram auditoria na mesma transação. O bloqueio comum da organização serializa concessão, revogação, sucessão, participação e decisão.

## Integração posterior

`canteiro_domain::access` concentra a política pura. O chamador deve fornecer identidade autenticada, hora do banco, escopo do registro real, valores e versão obtidos no servidor e vínculos atuais. `AuthorizedAccess` é transitório; não deve vir do cliente, funcionar como senha ou ser reaproveitado em outra transação.

Os módulos de orçamento, contrato, medição e financeiro deverão ligar seus registros às referências corretas e autorizar a escrita na mesma transação. Pedido de alçada não permite trocar objeto, versão ou valor. Vínculo de orçamentista usa a referência individual do orçamento, seu contrato e o período autorizado. O módulo consumidor deverá conferir a associação do orçamento real e do gestor, sem aceitar o ID de outro orçamento do mesmo contrato. Os cenários compostos também pertencem à issue #70.

Nesta etapa há limites explícitos de 500 referências, 2000 vínculos históricos e 1000 pedidos por empresa. Os conjuntos de alçada não são truncados silenciosamente. Paginação e retenção deverão preceder a operação comercial em escala.

## Rastreabilidade

| Regra | Implementação |
|---|---|
| OP05 | Consulta distinta de alteração, função e atos explícitos por escopo |
| ORC01 | Consulta, edição, conferência e aprovação de orçamento são atos separados e concedidos expressamente |
| ORC05 | Vigência, encerramento e revalidação do vínculo |
| ORC26 | Orçamento individual ligado ao contrato, finalidade e período; o módulo consumidor confirma o registro real e o gestor |
| BR06 | Limites, delegação, substituição e sucessor suficiente |
| BR07 | Proponente, conflitos, poderes independentes na dupla aprovação e motivo preservado da delegação ou substituição |

As fontes e adaptações estão na [matriz](MATRIZ-RASTREABILIDADE.md), no [PRD](../PRD.md) e nas regras de [operação](regras/operacao.md) e [orçamentos](regras/orcamentos-medicoes.md). Maior magnitude, ausência de redelegação e de herança automática são decisões conservadoras do produto, não afirmações sobre o algoritmo interno do SICOP.

O [registro de validação](validacao/ISSUE-008.md) identifica resultados e limites. O teste humano da issue #3 e a demonstração com gerenciador de senhas da issue #6 permanecem pendentes. Integração técnica não equivale à prontidão comercial da issue #72.
