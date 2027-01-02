# Decisão 0003: API e integrações externas controladas

Data: 02/01/2027. Escopo: issue 61, regra OP22 (adaptada).

Situação: **Pendente de confirmação do responsável pelo produto.** As escolhas abaixo são as mais restritivas compatíveis com a issue e com a regra. Podem ser afrouxadas por decisão rastreável, nunca em silêncio.

## Quem gere as conexões

- Criar, trocar segredo, suspender, reativar, revogar, pedir assinatura e gerar ou baixar exportação exige papel administrativo na empresa e segundo fator de autenticação na sessão. Quem não atende vê a página sem conexões nem operações, com a explicação do motivo.
- A pessoa que cria a conexão fica como responsável. A conexão só responde enquanto essa pessoa continua administradora vigente da empresa; se deixar de ser, a API recusa como credencial inválida até que outra pessoa administradora troque o segredo.
- Ao criar uma conexão de API, só é possível liberar obras e contratos que a própria pessoa administradora consegue ver. As obras liberadas ficam gravadas na conexão; uma permissão concedida depois à pessoa não amplia a conexão.
- Não há link da conexão na navegação principal. A página fica em `/privado/integracoes`, como as demais telas de administração sem fluxo diário.

## API

- A API versão 1 é só de leitura: empresa e própria conexão, obras e contratos liberados, revisões de documento com resumo SHA-256 e assinaturas, e resultado de operações externas. Nenhuma mutação entra pela API nesta etapa.
- A credencial vai só no cabeçalho `Authorization: Bearer`. Qualquer parâmetro no endereço é recusado com 400, para que nenhuma credencial fique em registro de acesso, histórico ou planilha.
- Credencial ausente, malformada, inventada, trocada, suspensa, revogada ou vencida recebe a mesma resposta 401, com o mesmo texto.
- Registro de outra empresa, obra não liberada e identificador inexistente recebem a mesma resposta 404.
- Limites: 60 consultas por minuto e 1.000 por hora por identificação de credencial, contados antes da conferência do segredo; 3.000 por hora por empresa. No limite, a resposta é 429 com espera de 60 segundos.
- A consulta de operações devolve só pedidos de assinatura de obras liberadas à conexão. Avisos de saída não são consultáveis pela API.

## Segredos

- O segredo aparece uma única vez, na resposta da criação ou da troca, nunca no endereço, em redirecionamento, no GET seguinte, na lista em JSON ou no histórico. Repetir o mesmo envio devolve o recibo sem o segredo.
- Credencial de API é guardada só como resumo com chave do servidor. Segredos de provedor de assinatura e de aviso de saída são guardados cifrados, porque o servidor precisa deles para assinar e conferir.
- A revogação é definitiva. Uma conexão revogada não volta; cria-se outra.
- Nenhuma conexão pede usuário e senha de outro sistema.

## Avisos recebidos (webhooks)

- Aviso sem assinatura válida, fora da janela de 5 minutos, com mais de 64 KiB, ou com identificador de evento diferente do cabeçalho recebe 401, sem gravar nada.
- O mesmo evento repetido com o mesmo conteúdo devolve o resultado anterior; com conteúdo diferente, é recusado.
- Evento com sequência igual ou anterior à última aplicada é guardado como anterior e não muda a situação.
- Assinatura informada com resumo SHA-256 diferente do pedido é recusada. A assinatura registrada vale só para a revisão assinada; se a revisão ativa mudou, a tela diz que a revisão atual não tem essa assinatura.

## Operações externas

- O pedido de assinatura e o aviso de saída são gravados antes de qualquer chamada. A tentativa é marcada no banco antes da chamada ao destino.
- Depois de tempo esgotado ou resposta perdida, o próximo passo é sempre consultar o resultado no destino. Só se a consulta disser que o envio não existe é que o envio se repete, com a mesma chave de idempotência.
- Se a conexão foi suspensa, revogada ou venceu, a tentativa é registrada como bloqueada e nada sai.
- Há no máximo 6 tentativas por operação.

## Exportação

- A exportação completa gera um arquivo ZIP com os dados de todas as tabelas da empresa, um dicionário e um manifesto assinado com chave do servidor. Segredos, autorizações temporárias, itens pessoais e exportações anteriores ficam fora, com o motivo escrito no dicionário.
- Cada geração e cada download ficam registrados com responsável, finalidade e destino, quando houver.

## Sistemas públicos

- Destinos SICOP e SGPe não são oferecidos. Nome ou conta que cite esses sistemas é recusado com a orientação de registrar só a referência do processo no contrato. Obrigações de contratação pública não entram em contratos privados por esta etapa.

## Fora desta etapa (limites)

- Não há adaptador de provedor real de assinatura, de e-mail transacional nem de serviços financeiros. O contrato de adaptador existe e é exercitado por um provedor simulado e por um receptor HTTP local nos testes.
- O processo de tarefas em segundo plano ainda não chama o envio nem a reconciliação; as funções existem e são testadas, mas a ligação ao processo de tarefas depende da escolha do provedor real.
