# Integrações externas

Referência da issue 61 e da [decisão 0003](decisoes/0003-integracoes.md). Todos os exemplos usam dados fictícios.

## Tela

`/privado/integracoes`, só para administradores com segundo fator. Mostra, por conexão: nome, tipo, conta no serviço, situação, responsável, identificação visível da credencial, validade, último uso, consultas do dia (contadas a partir da meia-noite no horário de Brasília, `America/Sao_Paulo`), permissões, obras liberadas e histórico (segredo trocado, suspensa, reativada, revogada). As ações ficam em formulários próprios, cada um com motivo e versão esperada.

Responsável é quem trocou o segredo por último, ou quem criou a conexão se o segredo nunca foi trocado. A conexão só funciona enquanto essa pessoa administra a empresa: API, avisos recebidos, envios e consultas ao provedor param juntos. Outra pessoa administradora reassume a conexão trocando o segredo.

Tipos de conexão:

| Tipo | Uso |
|---|---|
| Acesso de sistema à API | Um sistema externo consulta dados liberados. |
| Provedor de assinatura | O Canteiro 360 pede assinatura de uma revisão de documento e recebe avisos do provedor. |
| Aviso para sistema externo | O Canteiro 360 avisa um endereço HTTPS quando uma exportação fica pronta. |

## API versão 1

Base `/api/v1`. Credencial no cabeçalho `Authorization: Bearer c360_<identificação>_<segredo>`. Nenhum parâmetro no endereço é aceito. Respostas em JSON com `Cache-Control: no-store`. Valores monetários e quantidades, quando existirem, vêm como texto decimal.

| Rota | Permissão | Conteúdo |
|---|---|---|
| `GET /api/v1/contexto` | `contexto:ler` | Empresa, conexão, permissões e validade |
| `GET /api/v1/escopos` | `escopos:ler` | Obras e contratos liberados à conexão |
| `GET /api/v1/escopos/{id}/documentos` | `documentos:ler` | Revisões com resumo SHA-256, revisão ativa e assinaturas |
| `GET /api/v1/operacoes/{id}` | `operacoes:ler` | Situação e tentativas de um pedido de assinatura de obra liberada |

Respostas de erro:

| Situação | Código HTTP | `code` |
|---|---|---|
| Credencial ausente ou inválida, por qualquer motivo | 401 | `api_unauthorized` |
| Permissão não concedida à conexão | 403 | `api_scope` |
| Registro de outra empresa, não liberado ou inexistente | 404 | `api_not_found` |
| Parâmetro no endereço | 400 | `api_query_refused` |
| Limite de uso | 429, `Retry-After` com os segundos que faltam na janela que estourou | `rate_limited` |

Limites: credencial conferida conta 60 consultas por minuto e 1.000 por hora por conexão, e 3.000 por hora por empresa. Tentativas com credencial inválida contam em separado, por identificação, com 60 por minuto e 1.000 por hora: quem só conhece a identificação não bloqueia a credencial verdadeira.

## Avisos recebidos do provedor de assinatura

`POST /api/v1/webhooks/{identificação pública}` com os cabeçalhos:

- `x-canteiro-evento`: identificador do evento, igual ao campo `evento` do corpo;
- `x-canteiro-tempo`: segundos Unix; aceito até 5 minutos de diferença;
- `x-canteiro-assinatura`: `v1=` seguido do HMAC-SHA256 em hexadecimal de `v1.<tempo>.<corpo>`, com o segredo da conexão.

Corpo até 64 KiB: `{"evento","pedido","sequencia","situacao","sha256"}`, com `situacao` em `sent`, `signed`, `declined` ou `expired`. A resposta traz `resultado`: `aplicado`, `anterior` (sequência já superada), `repetido` ou `recusado` (resumo diferente do pedido; o mesmo aviso repetido continua `recusado`).

| Situação | Código HTTP | `code` |
|---|---|---|
| Endereço inexistente, assinatura errada, fora da janela, conexão suspensa, revogada, vencida ou com responsável que não administra mais | 401 | `webhook_unauthorized` |
| Corpo acima de 64 KiB (recusado antes da leitura) | 413 | |
| Corpo fora do formato, ou `evento` do corpo diferente do cabeçalho | 400 | `invalid_input` |
| Mesmo evento com outro conteúdo | 409 | `webhook_conflict` |
| Pedido de outra conexão ou empresa | 404 | `api_not_found` |
| Limite: 120 avisos recusados por minuto por endereço, 600 aceitos por minuto por conexão | 429, `Retry-After` | `rate_limited` |

Nada é gravado nos casos de 401, 413 e 400.

## Avisos enviados (sistema documental ou financeiro)

`POST` para o endereço HTTPS da conexão, com os mesmos três cabeçalhos e o mesmo cálculo de assinatura, usando o segredo da conexão de aviso. `x-canteiro-evento` é a chave de idempotência da operação, igual em todas as tentativas; o destino deve tratar o mesmo valor como o mesmo aviso. Corpo: `{"evento","exportacao","sha256"}`.

Resposta esperada do destino: 2xx aceita; 408, 429 e 5xx são indisponibilidade e geram nova tentativa; outro 4xx recusa o aviso e encerra a operação. Aviso para sistema externo não tem consulta de resultado: tempo esgotado depois do envio gera novo envio com a mesma chave.

O envio só sai para endereço público. O processo resolve o nome e descarta endereços de rede local, privada, de serviço da nuvem e reservados; endereço IP interno escrito na URL é recusado sem conexão. Redirecionamentos não são seguidos e o envio não passa por proxy.

## Contrato HTTP do provedor de assinatura

O Canteiro 360 não embute um provedor nomeado. O processamento em segundo plano (`canteiro-jobs`) fala com qualquer provedor, ou adaptador do cliente, que siga este contrato. Configuração só por variável de ambiente ou segredo da plataforma, nunca no repositório:

| Variável | Uso |
|---|---|
| `CANTEIRO_SIGNATURE_PROVIDER_URL` | Endereço base HTTPS do provedor. Sem ela, nenhum pedido de assinatura sai e a tela diz "Envio automático não configurado neste servidor". HTTP só em 127.0.0.1 no ambiente de desenvolvimento. |
| `CANTEIRO_SIGNATURE_PROVIDER_TOKEN` | Opcional. Credencial do servidor junto ao provedor, enviada como `Authorization: Bearer`. |
| `CANTEIRO_AUTH_KEY` | A mesma chave do servidor web. Sem ela o processamento não abre os segredos das conexões e não envia nada. |

A mesma `CANTEIRO_SIGNATURE_PROVIDER_URL` precisa estar no servidor web, para que a tela diga a verdade sobre o envio.

Todas as chamadas levam `Idempotency-Key` (chave da operação), `X-Canteiro-Conta` (conta no serviço cadastrada na conexão), `X-Canteiro-Tempo` e `X-Canteiro-Assinatura` (`v1=` + HMAC-SHA256 de `v1.<tempo>.<corpo>` com o segredo da conexão; corpo vazio no GET). Cada chamada termina em até 20 segundos.

`POST {base}/pedidos` com corpo `{"chave","conta","pedido":{...},"arquivo":{"tipo","base64"}}`, em que `pedido` é o registro gravado antes do envio (pedido, documento, revisão, arquivo, sha256, quem assina, e-mail) e `arquivo` é a própria revisão pedida.

| Resposta do provedor | Efeito |
|---|---|
| 200 ou 201 com `{"referencia"}` | Aceito. |
| 409 com `{"referencia"}` | Já recebido com esta chave; aceito. |
| 2xx sem referência legível, tempo esgotado depois do envio | Resposta perdida: a próxima ação é consultar. |
| Falha de conexão, 408, 429 ou 5xx | Indisponível: a próxima ação consulta antes de qualquer reenvio. |
| Outro 4xx | Recusado; a operação termina. |

`GET {base}/pedidos/{chave}`: 404 significa não recebido; 200 com `{"referencia","sequencia","situacao","sha256"}` significa recebido e informa a situação (`sent`, `signed`, `declined`, `expired`). A mesma consulta serve à reconciliação, que aplica a situação pela mesma regra de sequência dos avisos recebidos.

## Operações externas

Cada operação tem chave de idempotência própria, enviada ao destino em todas as tentativas. Sequência: envio; em tempo esgotado ou destino indisponível, consulta do resultado; só se o destino disser que não recebeu, novo envio. Limite de 6 tentativas.

A espera entre tentativas fica gravada no banco com cada tentativa: 30 segundos, 2 minutos, 10 minutos, 30 minutos e 2 horas. A tela mostra "Nova tentativa a partir de" com o horário. A reserva de cada tentativa dura 2 minutos e cada chamada termina em até 30 segundos; processo que cai no meio registra tentativa sem resposta e espera o intervalo.

Antes de cada chamada o banco confere: conexão ativa com responsável que administra a empresa (senão, tentativa bloqueada); e, para pedido de assinatura, que a revisão pedida ainda é a ativa (senão, "Revisão substituída antes do envio; nada foi enviado"). Operação recusada, bloqueada, substituída ou que esgotou as tentativas encerra a reconciliação do pedido e põe na fila um e-mail ao responsável, pelo mesmo transporte de e-mail do acesso (`CANTEIRO_AUTH_MAIL_CREDENTIAL`). O e-mail diz só o tipo da operação e onde ver o motivo; nenhum dado do pedido vai por e-mail. Sem transporte de e-mail configurado, nada é dado como avisado.

A reconciliação só consulta pedidos que o provedor já recebeu, de conexão ativa com responsável administrador. Conexão revogada ou vencida encerra a consulta; suspensa pausa.

## Exportação completa

ZIP com `dados/<tabela>.json`, `dicionario.json` (colunas, tipos, tabelas e colunas fora com o motivo), `manifesto.json` (SHA-256 de cada arquivo) e `manifesto.assinatura` (HMAC com chave do servidor). O resumo SHA-256 do ZIP aparece na tela e no cabeçalho `x-canteiro-sha256` do download.

As tabelas entram por lista de permissão. Tabela nova fica fora até ser conferida; um teste contra o banco falha enquanto houver tabela da empresa sem decisão. Colunas com resumo de credencial ou sessão, segredo, senha, conteúdo cifrado e dados do segundo fator ficam fora em qualquer tabela. Colunas binárias saem em base64.

Todas as tabelas são lidas num único retrato do banco (leitura repetível, só leitura), para que o arquivo reflita um mesmo instante. Nesta versão o arquivo é montado na própria requisição e tem limite de 64 MiB: o tamanho é estimado antes de montar, e acima do limite nada é gerado e a mensagem diz o tamanho e que a exportação assistida é feita pelo suporte.
