# Clientes, fornecedores e profissionais

Issue 11. Tela **Cadastros** (`/cadastros`). Decisões de produto em [0006](decisoes/0006-cadastros.md). Validação em [ISSUE-011](validacao/ISSUE-011.md).

## O que existe

- **Consultar antes de cadastrar** (OP01): tipo e CPF ou CNPJ. Se o documento já existe na empresa ativa, a tela mostra o cadastro para reutilizar; outra empresa nunca é consultada e a resposta é igual à de um documento livre.
- **CNPJ alfanumérico** (BR01): 14 posições, as 12 primeiras com letras ou números e as 2 últimas numéricas. Minúsculas e pontuação são aceitas e normalizadas. O mesmo código do domínio valida no navegador, no servidor, na importação e na exportação. O documento é sempre texto: letras e zeros à esquerda chegam intactos à exportação.
- **Cadastro progressivo**: nome e papel (cliente, fornecedor ou ambos) bastam; nome fantasia só para empresa; contato e endereço opcionais, CEP pode ficar em branco.
- **Contatos**, **inativação com motivo** e **busca** por nome sem acento ou início do documento, com filtros de papel e situação.
- **Conta bancária restrita**: revisões permanentes com motivo, antes e depois visíveis só com a permissão própria, aviso aos administradores.
- **Profissionais** separados de usuários, com conselho, registro e UF, e **designação** em obra ou contrato sem acesso automático.
- **Importação** por texto colado com prévia; **exportação** TSV.
- **Quem pode usar** (administrador): concede e retira as permissões de cadastro.

## Interfaces

| Rota | Uso |
|---|---|
| `GET /api/cadastros/contexto?busca=&papel=cliente|fornecedor&inativos=true&cadastro=<id>` | Estado da tela |
| `POST /api/cadastros/comando` | Comandos (`lookup`, `create_party`, `update_party`, `set_party_status`, `add_contact`, `set_contact_active`, `save_bank_account`, `lookup_professional`, `create_professional`, `update_professional`, `set_professional_status`, `designate`, `end_designation`, `set_capability`, `import_preview`, `import_confirm`). Origem e CSRF obrigatórios; mutações exigem `Idempotency-Key` |
| `GET /api/cadastros/exportar.tsv?organization_id=&context_version=` | Exportação com a autorização da lista |

Cadastro de outra empresa ou inexistente responde `404 party_unavailable`, sempre igual. Texto acima de 256 KiB responde `413`.

## Dados

Migração `0010_parties_professionals.sql`: `organization_capabilities`, `parties`, `party_contacts`, `party_bank_accounts`, `party_bank_account_revisions`, `professionals` e `professional_designations`, todas com isolamento por empresa. Documento único por `(empresa, documento)`, nunca global. Revisões bancárias imutáveis inclusive para o proprietário do esquema; política restritiva do banco libera contas só com a permissão vigente (`canteiro.actor_has`). Exclusão recusada por gatilho e por privilégio.

## Limites desta etapa

Vínculos de contrato, cotação e pagamento com a parte chegam nas issues seguintes; os cenários integrados (comprovante preso à revisão da conta, parte inativa fora de novos contratos, CNPJ alfanumérico até fatura e pagamento, profissional em ART e comissão) pertencem à issue 70. Busca por trecho do nome sem índice próprio, adequada ao volume do piloto.
