# Clientes, fornecedores e profissionais

Issue 11. Tela **Cadastros** (`/cadastros`). Decisões de produto em [0006](decisoes/0006-cadastros.md). Validação em [ISSUE-011](validacao/ISSUE-011.md).

## O que existe

- **Consultar antes de cadastrar** (OP01): tipo e CPF ou CNPJ. Se o documento já existe na empresa ativa, a tela mostra o cadastro para reutilizar; outra empresa nunca é consultada e a resposta é igual à de um documento livre.
- **CNPJ alfanumérico** (BR01): 14 posições, as 12 primeiras com letras ou números e as 2 últimas numéricas. Minúsculas e pontuação são aceitas e normalizadas. O mesmo código do domínio valida no navegador, no servidor, na importação e na exportação. O documento é sempre texto: letras e zeros à esquerda chegam intactos à exportação.
- **Cadastro progressivo**: nome e papel (cliente, fornecedor ou ambos) bastam; nome fantasia só para empresa; contato e endereço opcionais, CEP pode ficar em branco.
- **Contatos**, **inativação com motivo** e **busca** por nome sem acento ou início do documento, com filtros de papel e situação. Sem a permissão Ver CPF completo, o documento só encontra CNPJ: CPF não é pesquisável, nem pelo início nem completo, porque o início somado à máscara permitiria deduzir o CPF inteiro.
- **Conferência de CPF** (consulta antes de cadastrar pessoa física ou profissional, inclusão de pessoa física ou de profissional com CPF e importação com pessoa física): só para quem tem Cadastrar e alterar, com cota de 30 conferências por hora por pessoa na empresa. Quem tem Ver CPF completo já vê os CPFs e não paga a cota. Cada CPF conferido conta uma vez. A conferência sem inclusão (consulta, prévia, linha recusada, inclusão ou alteração recusada porque o CPF já existe) fica na auditoria como "CPF conferido", com o CPF mascarado, a origem e o resultado. Para quem tem Ver CPF completo, que não paga a cota, a prévia e a confirmação de importação geram um único "CPF conferido" por operação, com quem consultou, quando, a quantidade de CPFs, quantos já estavam cadastrados e os números das linhas já cadastradas, sem os CPFs; a inclusão e a alteração feitas ficam no próprio registro, com o CPF mascarado. Sem Ver CPF completo, a prévia de importação não diz se o CPF já está cadastrado: a linha de pessoa física avisa que o CPF é conferido na confirmação, e lá o CPF já cadastrado recusa só a sua linha. Sem Ver CPF completo, importação com mais de 30 pessoas físicas, ou com mais do que resta da cota, é recusada inteira, sem gravar; a mensagem diz quantas conferências restam: divida o texto. A prévia mostra à parte quantas pessoas físicas ainda serão conferidas. CNPJ continua consultável por quem só consulta cadastros.
- **Conta bancária restrita**: revisões permanentes com motivo, antes e depois visíveis só com a permissão própria, aviso aos administradores. Cada vez que a tela abre os números completos de um cadastro, a consulta fica na auditoria (quem, qual cadastro, quantas revisões), sem os números. Número cifrado com a chave própria dos dados de cadastro; revisão que não abre (chave ausente ou trocada sem a anterior) mostra a máscara com um aviso na própria linha, e o restante do cadastro continua disponível.
- **Profissionais** separados de usuários, com conselho, registro e UF, e **designação** em obra ou contrato sem acesso automático.
- **Importação** por texto colado com prévia; **exportação** TSV.
- **Quem pode usar** (administrador): concede e retira as permissões de cadastro. Ao retomar um vínculo encerrado ou vencido (novo convite aceito ou solicitação aprovada), Cadastrar e alterar, Ver CPF completo e as permissões bancárias são retiradas na mesma operação, com motivo e auditoria: voltam só por nova concessão. Consultar cadastros continua registrada.
- **Ordem com a retirada do vínculo**: cada ato de cadastro trava a empresa em modo compartilhado e relê o vínculo e as permissões. Retirada de vínculo ou de permissão confirmada antes prevalece; a iniciada depois espera o ato terminar.

## Interfaces

| Rota | Uso |
|---|---|
| `GET /api/cadastros/contexto?papel=cliente|fornecedor&inativos=true&cadastro=<id>` | Estado da tela. O termo de busca vai no cabeçalho `X-Canteiro-Busca`, codificado em percentual, para que um documento digitado não fique no endereço, no histórico do navegador nem em registros de acesso; `busca` no endereço é recusado com `400` |
| `POST /api/cadastros/comando` | Comandos (`lookup`, `create_party`, `update_party`, `set_party_status`, `add_contact`, `set_contact_active`, `save_bank_account`, `lookup_professional`, `create_professional`, `update_professional`, `set_professional_status`, `designate`, `end_designation`, `set_capability`, `import_preview`, `import_confirm`). Origem e CSRF obrigatórios; mutações exigem `Idempotency-Key` |
| `GET /api/cadastros/exportar.tsv?organization_id=&context_version=` | Exportação com a autorização da lista |

Cadastro de outra empresa ou inexistente responde `404 party_unavailable`, sempre igual. Texto acima de 256 KiB responde `413`. Conferência de CPF sem a permissão de cadastrar responde `403 cpf_check_denied`; cota esgotada ou importação com mais CPFs que a cota, `429 rate_limited`. Na prévia, a linha de pessoa física sem conferência tem `status` `pending` e conta em `pending_count` (não em `new_count`). Conta bancária sem a chave de cadastro configurada responde `503 bank_keys_unavailable`, sem gravar.

A confirmação da importação exige o código da prévia emitido pelo servidor, protegido pela chave do servidor e ligado à empresa, à pessoa e ao texto: o navegador não o calcula, e outra pessoa não confirma a prévia alheia.

## Dados

Migração `0010_parties_professionals.sql`: `organization_capabilities`, `parties`, `party_contacts`, `party_bank_accounts`, `party_bank_account_revisions`, `professionals` e `professional_designations`, todas com isolamento por empresa. Documento único por `(empresa, documento)`, nunca global. Revisões bancárias imutáveis inclusive para o proprietário do esquema; política restritiva do banco libera contas só com a permissão vigente (`canteiro.actor_has`). Exclusão recusada por gatilho e por privilégio.

Migração `0011_parties_review.sql` (revisão da issue 11): políticas restritivas conferem que autor, concedente e quem retira são a pessoa da transação (`created_by`, `updated_by`, `granted_by`, `revoked_by`), como nos documentos; `organization_capability_history` guarda cada concessão e retirada com motivo e autor, permanente (gatilho e privilégio). A linha de `organization_capabilities` mostra só a situação atual.

Migração `0013_capability_history_backfill.sql` (revisão da correção): copia para o histórico as concessões anteriores à `0011`, que a cópia original não alcançou, sem duplicar o que o gatilho já gravou; o histórico passa a ser gravado só pelo gatilho, e o papel de execução perde a inserção direta. A cota de CPF é cobrada na transação do próprio ato, sem segunda conexão.

Envelope do número da conta: `[2][identificador da chave][nonce][texto cifrado]`, com o identificador também no contexto autenticado. Configuração e troca da chave em [segurança e acesso](seguranca-acesso.md#8-configuração-por-ambiente) (`CANTEIRO_PARTY_DATA_KEY` e `CANTEIRO_PARTY_DATA_PREVIOUS_KEYS`).

## Limites desta etapa

Vínculos de contrato, cotação e pagamento com a parte chegam nas issues seguintes; os cenários integrados (comprovante preso à revisão da conta, parte inativa fora de novos contratos, CNPJ alfanumérico até fatura e pagamento, profissional em ART e comissão) pertencem à issue 70. Busca por trecho do nome sem índice próprio, adequada ao volume do piloto.
