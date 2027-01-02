# Integrações externas

Referência da issue 61 e da [decisão 0003](decisoes/0003-integracoes.md). Todos os exemplos usam dados fictícios.

## Tela

`/privado/integracoes`, só para administradores com segundo fator. Mostra, por conexão: nome, tipo, conta no serviço, situação, responsável, identificação visível da credencial, validade, último uso, consultas do dia, permissões, obras liberadas e histórico (segredo trocado, suspensa, reativada, revogada). As ações ficam em formulários próprios, cada um com motivo e versão esperada.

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
| Limite de uso | 429, `Retry-After: 60` | `rate_limited` |

## Avisos recebidos do provedor de assinatura

`POST /api/v1/webhooks/{identificação pública}` com os cabeçalhos:

- `x-canteiro-evento`: identificador do evento, igual ao campo `evento` do corpo;
- `x-canteiro-tempo`: segundos Unix; aceito até 5 minutos de diferença;
- `x-canteiro-assinatura`: `v1=` seguido do HMAC-SHA256 em hexadecimal de `v1.<tempo>.<corpo>`, com o segredo da conexão.

Corpo até 64 KiB: `{"evento","pedido","sequencia","situacao","sha256"}`, com `situacao` em `sent`, `signed`, `declined` ou `expired`. A resposta traz `resultado`: `aplicado`, `anterior` (sequência já superada), `repetido` ou `recusado` (resumo diferente do pedido). Falha de assinatura, janela ou tamanho recebe 401 sem gravar nada.

## Avisos enviados

Enviados com os mesmos três cabeçalhos e o mesmo cálculo de assinatura, usando o segredo da conexão de aviso. Corpo: `{"evento","exportacao","sha256"}`. O endereço de destino precisa ser HTTPS.

## Operações externas

Cada operação tem chave de idempotência própria, enviada ao destino em todas as tentativas. Sequência: envio; em tempo esgotado ou destino indisponível, consulta do resultado; só se o destino disser que não recebeu, novo envio. Limite de 6 tentativas. Destino suspenso, revogado ou vencido bloqueia a tentativa.

## Exportação completa

ZIP com `dados/<tabela>.json`, `dicionario.json` (colunas, tipos e tabelas fora com o motivo), `manifesto.json` (SHA-256 de cada arquivo) e `manifesto.assinatura` (HMAC com chave do servidor). O resumo SHA-256 do ZIP aparece na tela e no cabeçalho `x-canteiro-sha256` do download.
