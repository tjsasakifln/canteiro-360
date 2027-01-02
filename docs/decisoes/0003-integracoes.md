# Decisão 0003: API e integrações externas controladas

Data: 02/01/2027. Escopo: issue 61, regra OP22 (adaptada).

Situação: **Pendente de confirmação do responsável pelo produto.** As escolhas abaixo são as mais restritivas compatíveis com a issue e com a regra. Podem ser afrouxadas por decisão rastreável, nunca em silêncio.

## Quem gere as conexões

- Criar, trocar segredo, suspender, reativar, revogar, pedir assinatura e gerar ou baixar exportação exige papel administrativo na empresa e segundo fator de autenticação na sessão. Quem não atende vê a página sem conexões nem operações, com a explicação do motivo.
- Responsável é quem trocou o segredo por último (na criação, quem criou). A conexão só age enquanto essa pessoa continua administradora vigente da empresa; se deixar de ser, a API e os avisos recebidos recusam como credencial inválida, nenhum pedido novo é aceito, nada sai da fila (a tentativa fica bloqueada) e a reconciliação não consulta o provedor, até que outra pessoa administradora troque o segredo e passe a responder por ela. A regra vale na aplicação e no banco. Pedido bloqueado nesse intervalo não é reenviado sozinho depois da troca; é preciso pedir de novo. (Revisão independente, achado I1.)
- Ao criar uma conexão de API, só é possível liberar obras e contratos que a própria pessoa administradora consegue ver. As obras liberadas ficam gravadas na conexão; uma permissão concedida depois à pessoa não amplia a conexão.
- Não há link da conexão na navegação principal. A página fica em `/privado/integracoes`, como as demais telas de administração sem fluxo diário.

## API

- A API versão 1 é só de leitura: empresa e própria conexão, obras e contratos liberados, revisões de documento com resumo SHA-256 e assinaturas, e resultado de operações externas. Nenhuma mutação entra pela API nesta etapa.
- A credencial vai só no cabeçalho `Authorization: Bearer`. Qualquer parâmetro no endereço é recusado com 400, para que nenhuma credencial fique em registro de acesso, histórico ou planilha.
- Credencial ausente, malformada, inventada, trocada, suspensa, revogada ou vencida recebe a mesma resposta 401, com o mesmo texto.
- Registro de outra empresa, obra não liberada e identificador inexistente recebem a mesma resposta 404.
- Limites: credencial conferida, 60 consultas por minuto e 1.000 por hora por conexão, e 3.000 por hora por empresa. Tentativas com credencial inválida contam depois da conferência, em balde separado por identificação (60 por minuto e 1.000 por hora), para que quem só conhece a identificação não bloqueie a credencial verdadeira; o segredo tem 256 bits, e esse limite só reduz ruído. No limite, a resposta é 429 com `Retry-After` igual aos segundos que faltam na janela que estourou. (Revisão independente, achados I4 e M2; a versão anterior contava antes da conferência e permitia esgotar o limite de quem tinha o segredo.)
- A consulta de operações devolve só pedidos de assinatura de obras liberadas à conexão. Avisos de saída não são consultáveis pela API.

## Segredos

- O segredo aparece uma única vez, na resposta da criação ou da troca, nunca no endereço, em redirecionamento, no GET seguinte, na lista em JSON ou no histórico. Repetir o mesmo envio devolve o recibo sem o segredo.
- Credencial de API é guardada só como resumo com chave do servidor. Segredos de provedor de assinatura e de aviso de saída são guardados cifrados, porque o servidor precisa deles para assinar e conferir.
- A revogação é definitiva. Uma conexão revogada não volta; cria-se outra.
- Nenhuma conexão pede usuário e senha de outro sistema.

## Avisos recebidos (webhooks)

- Aviso sem assinatura válida, fora da janela de 5 minutos, de conexão suspensa, revogada, vencida ou com responsável que não administra mais recebe 401, sem gravar nada. Corpo acima de 64 KiB recebe 413 antes da leitura. Corpo fora do formato ou com identificador de evento diferente do cabeçalho recebe 400, também sem gravar. (Revisão independente, achado M1: o texto anterior dizia 401 para todos esses casos, o que não era o comportamento real.)
- Limites dos avisos recebidos, contados depois da conferência da assinatura: 120 recusados por minuto por endereço e 600 aceitos por minuto por conexão.
- O mesmo evento repetido com o mesmo conteúdo devolve o resultado anterior: repetido se foi aplicado ou anterior, recusado se foi recusado. Com conteúdo diferente, é recusado.
- Evento com sequência igual ou anterior à última aplicada é guardado como anterior e não muda a situação.
- Assinatura informada com resumo SHA-256 diferente do pedido é recusada. A assinatura registrada vale só para a revisão assinada; se a revisão ativa mudou, a tela diz que a revisão atual não tem essa assinatura.

## Operações externas

- O pedido de assinatura e o aviso de saída são gravados antes de qualquer chamada. A tentativa é marcada no banco antes da chamada ao destino.
- Depois de tempo esgotado ou resposta perdida, o próximo passo é sempre consultar o resultado no destino. Só se a consulta disser que o envio não existe é que o envio se repete, com a mesma chave de idempotência.
- Se a conexão foi suspensa, revogada, venceu ou o responsável não administra mais a empresa, a tentativa é registrada como bloqueada e nada sai.
- Pedido de assinatura cuja revisão foi substituída antes do envio não é enviado; a tentativa é registrada como "revisão substituída" e a operação termina. (Achado M4.)
- Há no máximo 6 tentativas por operação, com espera crescente gravada no banco: 30 segundos, 2 minutos, 10 minutos, 30 minutos e 2 horas. A reserva de cada tentativa dura 2 minutos e cada chamada externa termina em até 30 segundos. (Achados I6 e I8.)
- O processo `canteiro-jobs` executa a fila e a reconciliação. O aviso para sistema externo sai sempre que houver chave do servidor; o pedido de assinatura só sai com provedor configurado por `CANTEIRO_SIGNATURE_PROVIDER_URL`, seguindo o contrato HTTP de `docs/integracoes.md`. Sem provedor, a tela diz que o envio automático não está configurado, em vez de "Aguardando envio". (Achado B1.)
- A reconciliação só consulta pedidos já recebidos pelo provedor, de conexão ativa com responsável administrador. Conexão revogada ou vencida e operação encerrada sem envio deixam de ser consultadas; suspensa pausa. (Achados I2 e I3.)
- Operação recusada, bloqueada, substituída ou que esgotou as tentativas gera um e-mail ao responsável, pelo transporte de e-mail já usado no acesso, só com o tipo da operação e o caminho para a tela. Se o responsável não administra mais, o e-mail é cancelado e a tela mostra isso.
- Avisos para sistema externo só saem para endereço público: nomes que resolvem para rede local, privada ou de serviço da nuvem são descartados, IP interno na URL é recusado, redirecionamento não é seguido e não há proxy no caminho. (Achado M8.)

## Exportação

- A exportação completa gera um arquivo ZIP com os dados das tabelas da empresa, um dicionário e um manifesto assinado com chave do servidor. As tabelas entram por lista de permissão; tabela nova fica fora até ser conferida, e um teste contra o banco falha enquanto houver tabela sem decisão. Segredos, autorizações temporárias, itens pessoais e exportações anteriores ficam fora, com o motivo escrito no dicionário. Em qualquer tabela, colunas de resumo de credencial ou sessão, segredo, senha, conteúdo cifrado e segundo fator ficam fora, listadas no dicionário. (Achado M3.)
- A leitura de todas as tabelas acontece num único retrato do banco (leitura repetível, só leitura). O arquivo é montado na requisição e guardado no banco, com limite de 64 MiB; o tamanho é estimado antes de montar e, acima do limite, nada é gerado e a mensagem informa o tamanho e orienta a exportação assistida pelo suporte. (Achado I7.)
- Cada geração e cada download ficam registrados com responsável, finalidade e destino, quando houver.

## Sistemas públicos

- Destinos SICOP e SGPe não são oferecidos. Nome ou conta que cite esses sistemas é recusado com a orientação de registrar só a referência do processo no contrato. Obrigações de contratação pública não entram em contratos privados por esta etapa.

- Nome ou conta é recusado quando cita SICOP ou SGPe como palavra inteira; nomes privados que só contêm as letras, como "Sicoplast", são aceitos. (Achado M9.)

## Consultas do dia

- "Consultas hoje" conta a partir da meia-noite no horário de Brasília (`America/Sao_Paulo`), o mesmo fuso das datas de validade. (Achado M6.)

## Fora desta etapa (limites)

- Nenhum provedor de assinatura nomeado está contratado, configurado ou testado. O adaptador HTTP segue um contrato genérico publicado e foi testado só contra servidor falso em 127.0.0.1; a escolha do provedor real, suas credenciais de sandbox e a verificação contra ele dependem do responsável pelo produto.
- Não há adaptador financeiro dedicado: o aviso para sistema externo (HTTP assinado) é o meio de integração documental e financeira nesta etapa.
- O e-mail ao responsável usa o transporte de e-mail existente; sem `CANTEIRO_AUTH_MAIL_CREDENTIAL`, nenhum e-mail sai e nada é dado como avisado.
- A exportação acima de 64 MiB não é gerada pelo sistema; depende do suporte.
