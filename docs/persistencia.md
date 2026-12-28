# PostgreSQL, migrações e transações

Esta fundação implementa a issue 2. Ela fornece tipos de domínio, integridade entre organizações, migrações, acesso transacional e erros públicos. Os cadastros completos, a autenticação, a autorização por vínculo e obra, a auditoria imutável de negócios e a prevenção de duplicidade financeira serão ligados nas etapas correspondentes do plano. Não há endpoint público de gravação nesta entrega.

## 1. Separar ambiente e identidade

Cada ambiente usa banco e identidades próprios. Não apontar desenvolvimento ou testes a dados reais. A ferramenta de migração grava um marcador com o ambiente selecionado e recusa tentativas de alterá-lo por configuração. A API aceita `development` e `homologation`; os ensaios internos usam `test`. Produção ainda não está habilitada.

| Identidade | Uso | Privilégios necessários |
|---|---|---|
| Administrador de provisionamento | Criar banco e identidades fora da aplicação | Administração da instância, restrita ao provisionamento |
| Migrador | Executar `canteiro-db migrate` | Dono do banco e dos objetos da aplicação; sem superusuário ou `BYPASSRLS` |
| Execução | API e futuras operações autorizadas | Conexão e privilégios concedidos explicitamente pelo migrador; sem propriedade de tabelas ou capacidade de assumir papéis privilegiados |
| Administrador de teste | Ensaios automatizados em instância descartável | Superusuário somente nessa instância, para criar e remover as bases e identidades exclusivas dos ensaios |

Exemplo de provisionamento de desenvolvimento, executado pelo administrador em uma instância destinada a esse ambiente:

```sql
CREATE ROLE canteiro_development_migrator
    LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT NOREPLICATION NOBYPASSRLS;
CREATE ROLE canteiro_development_runtime
    LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT NOREPLICATION NOBYPASSRLS;
CREATE DATABASE canteiro_development OWNER canteiro_development_migrator;
REVOKE ALL ON DATABASE canteiro_development FROM PUBLIC;
```

Configure a autenticação dessas identidades na infraestrutura e mantenha os segredos fora do repositório. As instruções SQL acima não criam senhas nem habilitam acesso de rede. Em homologação, use outro banco, outros papéis e autenticação própria. Não conceda ao papel de execução associação ao migrador, privilégios administrativos, `TRUNCATE`, criação de objetos nos esquemas da aplicação ou em `public`, nem escrita nos metadados, inclusive por coluna.

O isolamento por linhas não substitui autorização de usuário. Quem chama `Database::begin` deve obter empresa e ator de contexto autorizado no servidor. Até as etapas de autenticação e vínculos, a biblioteca permanece sem rotas de mutação acessíveis pelo navegador.

## 2. Aplicar migrações

Injete no processo administrativo, a partir do ambiente de execução ou do cofre:

| Variável | Valor esperado |
|---|---|
| `CANTEIRO_ENV` | `development`, `homologation` ou `test`, explicitamente escolhido |
| `CANTEIRO_MIGRATION_DATABASE_URL` | Conexão PostgreSQL da identidade de migração |
| `CANTEIRO_DATABASE_URL` | Conexão PostgreSQL da identidade de execução para o mesmo banco |

Não há carregamento automático de `.env`. Conexões reais que carregam credenciais permanecem fora de comandos versionados, mensagens, capturas e logs. Os endereços sem senha da integração contínua são dados fictícios restritos ao contêiner descartável.

Com as variáveis já injetadas:

```sh
cargo run --locked -p canteiro-persistence --bin canteiro-db -- migrate
```

Depois de compilar os artefatos de distribuição, o comando equivalente é:

```sh
target/release/canteiro-db migrate
```

O comando verifica que as duas conexões usam identidades diferentes e o mesmo banco, registra ou confere o ambiente, executa as migrações SQLx e concede os privilégios de execução previstos. Por último, conecta com a identidade de execução e verifica se ela pode ser usada pela aplicação. Uma falha nessa conferência termina o processo com erro; não transforma uma configuração inadequada em sucesso.

| Migração | Conteúdo |
|---|---|
| `0001_tenant_foundation.sql` | Organizações e unidades, autoria, instantes, versão, chaves compostas, relações por empresa e políticas de isolamento |
| `0002_civil_dates_and_indexes.sql` | Data civil opcional, índices por organização e limites dos instantes, por expansão aditiva |

As migrações são embutidas no binário. O histórico e as verificações de integridade do SQLx permitem conferir o que já foi aplicado. Não edite uma migração aplicada: crie a próxima versão. A única exceção, a correção da própria `0020` antes de qualquer implantação, está registrada na [decisão 0012](decisoes/0012-correcao-migracao-0020.md) com a condição e o procedimento. Uma repetição sem alterações não recria os dados. Os testes com banco real exercitam tanto a criação vazia quanto a evolução da primeira versão com dados existentes.

Não há comando de reversão destrutiva automática. Uma restauração ou migração futura que remova dados exige procedimento próprio, cópia de segurança verificada e conversão planejada. Voltar apenas o binário não desfaz uma migração.

## 3. Iniciar o servidor

Após as migrações, execute a API apenas com a identidade operacional:

```sh
env -u CANTEIRO_MIGRATION_DATABASE_URL target/release/canteiro-api
```

O processo exige `CANTEIRO_DATABASE_URL`, confere o ambiente persistido e recusa papéis que possam ignorar o isolamento. Também compara o histórico de migrações ao conjunto embutido no binário, verificando versão, integridade e conclusão: banco antigo, incompleto, alterado ou com migração desconhecida é recusado. A identidade de execução tem leitura somente das colunas de histórico necessárias a essa checagem, sem poder alterá-las. O pool fica disponível na camada do servidor; a configuração não é enviada ao HTML ou ao WebAssembly. A rota `/healthz` informa que o processo HTTP está vivo, sem detalhar a infraestrutura ou declarar prontidão comercial.

O comando `target/release/canteiro-api --render-shell` continua sem conexão ao banco. Ele permite compilar e medir o HTML da página informativa; não inicia um serviço apto a gravar dados.

## 4. Integridade e ciclo da transação

As entidades de cliente carregam `tenant_id`. A chave de uma unidade é `(tenant_id, id)`; sua relação com a unidade superior também inclui `tenant_id`. Assim, apontar a uma unidade de outra organização viola a chave estrangeira no próprio PostgreSQL. As políticas de isolamento restringem leitura e gravação, inclusive sem contexto. O papel de execução não é dono das tabelas e não tem permissão para ignorar essas políticas.

`TransactionContext` reúne empresa, ator e identificador de operação. O contexto é definido com escopo local da transação. A limpeza ao criar, devolver e adquirir conexões evita recuperar uma empresa ou um ator deixados por uso anterior do pool. O pool e o executor SQL bruto não são expostos pela API pública da biblioteca.

`UnitOfWork` mantém o conjunto de alterações até a confirmação. As consultas usam parâmetros preparados pelo SQLx. Erro de validação ou SQL interrompe a unidade, mesmo se o chamador ignorar o `Result`. A edição exige a versão esperada; duas alterações concorrentes não sobrescrevem silenciosamente a mesma versão. O valor entregue por uma consulta durante a unidade ainda é provisório. Somente `Committed<T>`, produzido após confirmação positiva do banco, representa o resultado confirmado.

Falha anterior à tentativa de confirmação causa reversão. Descartar uma unidade não confirma suas alterações. Uma falha de conexão ou de tempo durante a confirmação exige tratamento distinto: o servidor pode não saber se o banco confirmou. Nesse caso, a resposta é `C360_OUTCOME_UNKNOWN`, sem repetição automática e sem afirmar que nada foi gravado. O identificador de operação deve acompanhar a investigação. A consulta pública de estado e os efeitos financeiros idempotentes pertencem às etapas posteriores; não há endpoint fictício de recuperação nesta fundação.

## 5. Tipos e limites

| Valor ou limite | Regra |
|---|---|
| Identificadores | Tipos distintos de UUID; valores nulo e máximo são recusados |
| Data civil | `YYYY-MM-DD`, anos 0001 a 9999; sem horário ou conversão de fuso |
| Instante | UTC, até microssegundos, anos 0001 a 9999 após normalização; precisão excedente é recusada |
| Versão | Inteiro positivo de 64 bits; transporte como texto; incremento com verificação de estouro |
| Pool padrão | Até 10 conexões |
| Espera padrão por conexão | 5 segundos |
| Consulta padrão | Até 5 segundos |
| Espera padrão por bloqueio | Até 1 segundo |
| Unidade de trabalho padrão | Até 15 segundos |

`TransactionLimits::new` permite ajustes explícitos pelo servidor, com 1 a 50 conexões e tempos entre 10 e 60.000 milissegundos. A espera por bloqueio não pode superar a consulta; a consulta não pode superar o limite da unidade. Não existe configuração livre enviada pelo cliente para remover esses limites.

## 6. Erros públicos e diagnóstico

A resposta pública contém `code`, `field`, `message`, `operation_id`, `write_outcome` e `recovery`. O adaptador HTTP repete o identificador em `x-operation-id` e usa `Cache-Control: no-store`. Os textos vêm de um catálogo fixo; detalhes de SQL, nome de restrição, configuração externa e conteúdo fornecido pelo usuário não são incorporados à mensagem pública.

| Código | Resposta HTTP | Orientação |
|---|---:|---|
| `C360_INVALID_INPUT` | 422 | Revisar os dados sem apagar os demais campos |
| `C360_NOT_FOUND` | 404 | Conferir registro, empresa e acesso |
| `C360_CONFLICT` | 409 | Conferir o estado ou a versão antes de tentar novamente |
| `C360_UNAVAILABLE` | 503 | Preservar o preenchimento e tentar após a indisponibilidade |
| `C360_TIMEOUT` | 504 | Nenhuma alteração confirmada; preservar os dados e tentar novamente |
| `C360_INTERNAL` | 500 | Preservar dados e informar a operação ao suporte |
| `C360_OUTCOME_UNKNOWN` | 500 | Não reenviar; verificar se a alteração ocorreu |

`write_outcome=not_committed` só é apropriado quando a confirmação não ocorreu. `unknown` indica resultado indeterminado durante a confirmação. O diagnóstico da persistência registra categoria e identificador opaco da operação, sem empresa, ator, parâmetros, consulta ou erro bruto do banco. O adaptador desativa o registro de consultas SQLx para não levar valores ao log. Erros de negócio futuros devem preservar esse contrato.

## 7. Reproduzir os testes com PostgreSQL real

Disponibilize uma instância PostgreSQL descartável e injete `CANTEIRO_TEST_DATABASE_URL` com a identidade administrativa de teste. A suíte exige acesso por `127.0.0.1`, `localhost` ou `::1`, banco de conexão cujo nome contenha `test` e superusuário nessa instância descartável. Essa identidade cria as bases e papéis dos ensaios; ela nunca deve ser a identidade da API. Não use dados de cliente nesse ambiente. O [workflow](../.github/workflows/ci.yml) contém um exemplo completo de provisionamento descartável.

```sh
cargo test --locked -p canteiro-persistence -- --ignored --nocapture
```

Os testes usam bases próprias e dados fictícios. O comando falha quando a configuração necessária está ausente. A marcação `ignored` separa ensaios que precisam da infraestrutura externa dos testes unitários; ela não dispensa sua execução na integração contínua nem no aceite da issue.

Para verificar a versão completa, prepare também o banco de desenvolvimento migrado da API, a conexão de execução, Chrome e ChromeDriver e execute:

```sh
cargo xtask ci
```

A integração contínua executa os testes de banco antes dos ensaios do navegador e preserva os logs em `target/evidence/`. Os resultados de execução e da revisão adversarial devem ser associados ao commit efetivamente conferido, sem usar evidência de uma revisão antiga como aprovação da atual.

## Documentos (issue 10)

A migração `0007_documents.sql` cria `document_uploads`, `documents`, `document_versions` e `document_signatures`, todas com `tenant_id`, chaves compostas e RLS forçada. Gatilhos impedem alterar ou apagar versões e assinaturas, exigem que a assinatura use o hash da versão indicada e limitam as transições do envio. O usuário de execução não recebe `DELETE` nessas tabelas. Os arquivos ficam fora do banco, no diretório de `CANTEIRO_OBJECT_ROOT`; o banco guarda chave de armazenamento, hash, tamanho e formato verificado.

A migração `0009_document_integrity.sql`, da revisão adversarial, acrescenta: chave estrangeira adiada da versão ativa para a versão do próprio documento com o mesmo número; chave estrangeira do envio aceito para a versão criada a partir dele; gatilho que limita o envio de criação à versão 1 e o documento novo à situação ativa na primeira versão; título e categoria permanentes (gatilho e retirada do privilégio de atualização, conferida na inicialização); e a coluna `content_lease`, que registra uma única vez a transferência dona do arquivo em quarentena.

Leituras com bloqueio de documento ou envio travam primeiro a linha sem junção e leem os dados em seguida. Com `FOR UPDATE` sobre consulta com junção, o PostgreSQL em `READ COMMITTED` reavalia a linha travada contra a linha antiga da junção e pode devolver nada quando outra transação acabou de trocar a versão ativa; a revisão da issue 10 encontrou esse caso no teste de substituições concorrentes. Detalhes do fluxo no [guia de documentos](documentos.md).


A migração `0015_document_inspection_slots.sql` (rodada 5 da revisão da issue 10) cria `document_inspection_slots`, uma linha por empresa com o identificador de quem inspeciona e o fim do prazo, com RLS forçada pela empresa da transação. O papel de execução não tem privilégio na tabela: usa só `document_inspection_acquire` e `document_inspection_release` (`SECURITY DEFINER`, cada uma define a empresa na própria instrução), que limitam a uma inspeção de PDF por empresa em todos os processos; a vaga vencida pode ser tomada. A mesma migração refaz `document_scans_ready` para alternar entre empresas: a primeira da fila de cada empresa vem antes da segunda de qualquer empresa. A cota de envios de PDF conta `document_uploads` da última hora com trava consultiva da empresa na transação de abertura do envio.

A migração `0017_document_inspection_limits.sql` (rodada 6 da revisão da issue 10, 010-fix5) acrescenta:

- em `document_uploads`, `inspection_failures` (falhas seguidas do servidor, de 0 a 10) e `inspection_held_at` (suspensão para a operação, só com o envio em quarentena; o envio suspenso tem `scan_available_at` infinito e sai da fila e da contagem de envios em andamento);
- `document_inspection_person_slots`, uma vaga de inspeção de PDF por pessoa somando todas as empresas, com RLS forçada e sem privilégio para o papel de execução;
- novas `document_inspection_acquire(envio, identificador)`, `document_inspection_renew(identificador)` e `document_inspection_release(identificador)` (`SECURITY DEFINER`): usam a empresa da sessão (`canteiro.tenant_id`), tomam a pessoa do próprio envio, pegam a vaga da empresa e a da pessoa juntas ou nenhuma e têm prazo fixo de 90 segundos; as versões antigas, que recebiam empresa e prazo de até 600 segundos, foram removidas;
- `document_pdf_uploads_by_actor(cota)`, que conta os envios de PDF da última hora da pessoa da sessão em todas as empresas e diz quando o próximo cabe na cota, e `document_inspections_held(máximo)`, que listava os envios suspensos para o `canteiro-jobs` (removida na 0020);
- índices `(tenant_id, created_at)` e `(created_by, created_at)` em `document_uploads` para as cotas. A conferência da cota toma a trava consultiva da pessoa e depois a da empresa, nessa ordem, na transação de abertura do envio.

A migração `0020_document_inspection_hold.sql` (rodada 7 da revisão da issue 10, 010-fix6) acrescenta:

- em `document_uploads`, `inspection_hold_deadline`, prazo fixo de 7 dias da suspensão, obrigatório com `inspection_held_at`. O envio suspenso tem `scan_available_at` igual ao prazo e conta nos envios em andamento (as notas da 0017 sobre `scan_available_at` infinito e fora da contagem deixaram de valer); os suspensos anteriores à migração recebem prazo de 7 dias contados da suspensão registrada. A restrição é criada depois desse preenchimento: a primeira redação a criava antes e falhava em base com envio suspenso; a própria 0020 foi corrigida, por exceção registrada na [decisão 0012](decisoes/0012-correcao-migracao-0020.md), e o teste `hold_migration_applies_over_uploads_already_held` aplica a 0020 sobre suspensos da 0017;
- o gatilho de transições de `document_uploads` passa a aceitar `quarantined` para `abandoned` (descarte pela pessoa) e para `expired` (fim do prazo) só quando o envio está suspenso;
- `document_inspections_held` é removida: o papel de execução, comum à API e ao `canteiro-jobs`, não lista os suspensos de todas as empresas. A retomada é o comando `canteiro-jobs --retomar-suspensos`, com a credencial de operação (`CANTEIRO_MIGRATION_DATABASE_URL`, dona do esquema), que passa pela política `owner_maintenance` e grava a auditoria e o aviso à pessoa na mesma transação de cada envio. Até a 0023, o papel de execução ainda conseguia retomar por SQL direto;
- `document_inspection_acquire` passa a devolver o motivo (`ok`, `company`, `person` ou `unavailable`), para que a espera pela vaga da própria pessoa seja tratada como fila e não como servidor ocupado, e `document_inspection_renew` só devolve verdadeiro quando as duas vagas, da empresa e da pessoa, foram renovadas.

A migração `0023_document_inspection_hold_guard.sql` (rodada 8 da revisão da issue 10, 010-fix7, m2) redefine o gatilho de transições de `document_uploads`. Fora da credencial de operação (`canteiro.owner_context()`), ele recusa: tirar a marca de suspensão sem descartar nem encerrar (a retomada); descartar o suspenso fora da sessão da pessoa autora (`canteiro.actor_id`); encerrar o suspenso antes do prazo; mudar o prazo depois de definido; definir o prazo sem a marca, a menos de 1 minuto ou a mais de 30 dias; e marcar a suspensão sem mais de 3 falhas seguidas do servidor (`SERVER_RETRIES`). O privilégio por coluna continua, porque o papel de execução grava a suspensão, o descarte e o encerramento. Limite conhecido: com SQL direto, esse papel ainda pode simular as falhas e suspender uma quarentena comum, que termina descartada ou encerrada sem registro, nunca aceita sem inspeção. A pessoa autora vem de `canteiro.actor_id`, parâmetro que a aplicação define e que quem controla a conexão do papel de execução também consegue definir; as conferências por autoria protegem contra erro da aplicação, não contra uso indevido da credencial (revisão 010-fix8, m1).

## Cadastros (issue 11)

A migração `0010_parties_professionals.sql` cria `organization_capabilities`, `parties`, `party_contacts`, `party_bank_accounts`, `party_bank_account_revisions`, `professionals` e `professional_designations`, com `tenant_id`, chaves compostas e RLS forçada. O documento da parte é texto com formato conferido por `CHECK` e único por `(tenant_id, tax_id)`; não há índice global. A inclusão usa `ON CONFLICT DO NOTHING`, de modo que duas inclusões simultâneas do mesmo documento gravam uma vez e a segunda recebe a orientação de reutilizar.

As tabelas bancárias têm, além do isolamento por empresa, políticas restritivas que chamam `canteiro.actor_has` (capacidade vigente da pessoa da transação): sem a permissão, a leitura devolve nada e a gravação é recusada. Revisões são imutáveis (gatilho e ausência de privilégio), sequenciais e com titular igual ao documento da parte. Exclusões são recusadas por gatilho em todas as tabelas novas; tipo e documento da parte, parte da conta, referência e profissional da designação são permanentes (gatilho e privilégio por coluna, conferidos na inicialização). A leitura das capacidades trava as concessões em modo compartilhado, para que uma revogação simultânea espere o ato em andamento. Guia em [cadastros](cadastros.md).

A migração `0011_parties_review.sql` (revisão da issue 11) acrescenta políticas restritivas de autoria (`created_by`, `updated_by`, `granted_by` e `revoked_by` iguais a `canteiro.actor_id`) e a tabela permanente `organization_capability_history`, preenchida por gatilho a cada concessão e retirada; o papel de execução só lê (desde a `0013`), conferido na inicialização. Atos de cadastro travam a linha da empresa em modo compartilhado (`FOR SHARE`); as alterações de vínculo a travam para alteração, então a retirada de um vínculo e um ato de cadastro nunca se cruzam.

A migração `0013_capability_history_backfill.sql` (revisão da correção da issue 11) refaz a cópia das concessões existentes para o histórico: a cópia da `0011` rodou com a RLS forçada e sem empresa definida e não leu nenhuma linha. A cópia desliga `FORCE ROW LEVEL SECURITY` nas duas tabelas só durante a instrução e religa em seguida, como a `0008`, e não duplica versões que o gatilho já gravou (`ON CONFLICT DO NOTHING`). O gatilho do histórico passa a `SECURITY DEFINER` (dono da tabela, ainda sob RLS forçada) e o papel de execução perde `INSERT` no histórico, conferido na inicialização: o histórico só recebe o que a concessão gravou, com o autor já conferido. Manutenção direta em `organization_capabilities` fora da aplicação precisa definir `canteiro.tenant_id` na transação.

Carga da tabela de municípios da carteira (issue 12): `canteiro-db load-municipalities <arquivo> "<fonte e versão>"`, com `CANTEIRO_MIGRATION_DATABASE_URL`, numa única transação; formato e conferências no [guia da carteira](carteira.md#tabela-de-municípios). O papel de execução só lê essa tabela.

Contagem administrativa das revisões de conta por chave: `canteiro-db party-key-usage`, com `CANTEIRO_MIGRATION_DATABASE_URL`. Desliga a RLS forçada só dentro de uma transação que é sempre desfeita e lê apenas os dois primeiros bytes do envelope; não lê números nem altera o banco. Conta à parte as revisões vigentes e lista empresa, cadastro e conta de cada revisão vigente por chave. O `ALTER TABLE` toma trava exclusiva nas duas tabelas de contas até o fim da transação (no máximo 60 s): rodar fora do horário de uso.

## Projetos (issue 13)

A migração `0019_projects.sql` cria a referência de acesso `project`, o ato Gerir projeto e as tabelas de projeto, revisões de escopo, marcos, entregas, critérios, decisões de aceite, partes interessadas e decisões, com RLS forçada e autoria. A migração `0021_projects_review.sql` (revisão da issue 13) acrescenta a defesa contra instruções diretas do papel de execução: revisão só nasce como rascunho; editores só são acrescentados e as linhas do rascunho só mudam por quem consta entre eles; a aprovação e a decisão de aceite conferem o vínculo usado (`decision_grant_holder`) e o impedimento por delegação (`delegation_peers`); quem registrou a entrega é permanente; aceite e devolução exigem a decisão sobre a mesma versão da entrega e a decisão exige a mudança de situação na mesma transação; a revisão vigente do projeto é sempre a revisão aprovada. Guia em [projetos](projetos.md).

A mesma migração fecha o achado N-1 da revisão da correção da issue 12: a revisão do rateio da obra só avança com o cabeçalho gravado e a de trechos só avança com trechos, salvo para retirar os trechos da revisão anterior.

## Obrigações técnicas (issue 14)

A migração `0022_technical_obligations.sql` acrescenta os atos Gerir obrigações técnicas e Aprovar exceção técnica (com restrição de papel) e as tabelas de registros técnicos, consultas, ligações, atuações, exigências e exceções, com RLS forçada e autoria. O papel de execução só insere e altera as colunas previstas: documento, situação e fim do registro; fim da atuação; retirada da exigência; decisão e revogação da exceção. Consultas e ligações são só de inclusão. A decisão da exceção confere no banco o vínculo usado, a segregação por delegação e a exigência ativa na mesma versão. Guia em [obrigações técnicas](obrigacoes-tecnicas.md).

A migração `0024_technical_review.sql` (correção da revisão da issue 14) acrescenta: restrição que liga o número normalizado ao número; unicidade de licença, seguro e garantia por emissor; data de registro obrigatória em ART e RRT; encerramento de registro e de atuação e prazo de exceção não anteriores à data corrente de São Paulo (`canteiro.technical_today()`); trava consultiva pelo resumo do arquivo antes da conferência "um arquivo, um número"; retirada de exigência conforme a origem (decisão 0011, T14); revogação recusada para a exceção que fundamentou retirada; e o gatilho `check_grant_delegation`, que recusa por instrução direta delegação de vínculo já delegado, para a mesma pessoa ou que amplie atos, alçada ou período. Essas conferências usam `canteiro.actor_id`, definido pela aplicação: protegem contra erro da aplicação, não contra quem controla a conexão do papel de execução.

A migração `0025_inbox.sql` (issue 15) cria a caixa de pendências: `inbox_items` (um item por pessoa e dever, com índice único parcial para o item aberto), `inbox_events` (chave do evento do produtor gravada uma vez, somente inclusão) e `notification_preferences` (por pessoa e categoria; a política de gravação só aceita a própria pessoa, por `canteiro.actor_id`). Todas com isolamento por empresa. O gatilho `protect_inbox_item` recusa exclusão, mudança da identidade do item, alteração de item fechado, versão que não avança uma a uma e motivo de fechamento incoerente; silenciar, marcar como lido e encaminhar só pela própria pessoa destinatária; o registro de quem encaminhou só por quem encaminha, sem somar ocorrência. Restrições de tabela: essencial não fica silenciado, só aviso informativo é marcado como lido, encaminhado exige destino diferente do destinatário. A saída transacional passa a aceitar o tipo `inbox_notice` e o motivo `not_pending` (aviso encerrado sem envio porque o item deixou de valer, auditado como `communication_cancelled`). A função `canteiro.inbox_sweep_tenants`, de definidor, lista só identificadores de empresas com itens abertos para a varredura do `canteiro-jobs`, como `canteiro.outbox_ready`. O papel de execução recebe inclusão nas três tabelas e alteração somente das colunas de situação, silêncio, ocorrência, prazo, encaminhamento e versão. Limite: esse papel pode incluir itens para qualquer pessoa da empresa (os produtores rodam na sessão de quem causa o evento) e define `canteiro.actor_id`; as conferências por autoria protegem contra erro da aplicação, não contra uso indevido da credencial.

A migração `0027_inbox_review.sql` (correção da revisão da issue 15) acrescenta `inbox_items_essential_rule` ("essencial" igual a aprovação, bloqueio ou prazo de impacto alto), o gatilho de inclusão `check_inbox_item_insert` (item nasce aberto, versão 1, uma ocorrência, sem silêncio nem fechamento; `forwarded_by` só igual a `canteiro.actor_id`) e a função de definidor `canteiro.inbox_sweep_tenants_after(after, maximum)`, que pagina as empresas pelo identificador para a varredura. A função antiga continua, sem uso.

A migração `0026_cost_catalogs.sql` (issue 16, decisão [0014](decisoes/0014-catalogos-custos.md)) cria os catálogos de custos: `cost_catalogs`, `catalog_editions`, `catalog_imports` (arquivo original e SHA-256 guardados), `catalog_import_rows` e `catalog_unit_conversions`, todas com isolamento por empresa, leitura só com Consultar catálogos ou para o administrador (`canteiro.catalog_reader`) e sem exclusão nem `TRUNCATE`. As permissões `catalog_view`, `catalog_manage` e `catalog_review` entram em `organization_capabilities`; o gatilho `guard_catalog_capability` só aceita administrador vigente como autor. Gatilhos: `guard_catalog_import_row` aceita linhas só na importação em conferência, por quem enviou; `protect_catalog_import` recalcula contagens e o hash do conteúdo (SHA-256 das linhas canônicas ordenadas por código) ao concluir a conferência, congela o resultado e só deixa descartar com autor e motivo; `protect_catalog_edition` só deixa a edição sair de preparação para disponibilizada, de uma vez, a partir da importação pronta com o mesmo hash e contagem, por quem tem Revisar e não criou a edição, não enviou o arquivo e não registrou conversão usada, sem licença vencida e sem código que mude de categoria ou de unidade sem conversão; depois disso a edição só pode ser retirada uma vez, com motivo. Restrições de tabela: unidade compatível com a categoria (`catalog_unit_allowed`, mesma tabela do domínio), preço positivo ou ausente, uma revisão por combinação de catálogo, competência, UF, município e regime, uma importação ativa por edição e uma conversão por código e par de unidades. O papel de execução recebe inclusão e alteração apenas das colunas de situação. Rodam só na aplicação: a verificação em duas etapas do administrador e a leitura do arquivo (convenção numérica, aspas, cabeçalho). A migração foi editada depois de aplicada no banco de desenvolvimento e antes do commit, para que o motivo da falha permaneça no descarte; ali, os objetos da 0026 e a linha 26 de `_sqlx_migrations` foram removidos como superusuário e a migração foi aplicada de novo (registro em `docs/validacao/issue-016/local/dev-revert-0026.log`).

A migração `0029_catalog_review.sql` (correção da revisão da issue 16, decisão [0014](decisoes/0014-catalogos-custos.md), R1 a R9) acrescenta `source_import_id` e `file_uploaded_by` em `catalog_imports` (o autor do arquivo é herdado ao conferir de novo e não muda), a origem e a licença congeladas na edição ao disponibilizar (`published_source_name`, `published_license_*`), a restrição de tamanho das mensagens de problema (`catalog_problems_fit`), a restrição adiada `catalog_editions_import_published` (edição disponibilizada aponta para importação disponibilizada ao fim da transação), a leitura de importações só para quem prepara ou revisa e de linhas fora de edição disponibilizada idem (`catalog_preparer`), e substitui `protect_catalog_edition` e `protect_catalog_import`: competência futura recusada, quem enviou o mesmo arquivo na edição ou alterou o catálogo depois da criação da edição não disponibiliza, regra de unidade e categoria a partir das edições disponibilizadas e importação usada por edição disponibilizada não descartada. A cópia dos dados existentes desliga a segurança por linha e os gatilhos só durante a cópia, como na 0013.

A migração `0030_composition_review.sql` (correção da revisão independente da issue 17, decisão 0015, P18 a P27) substitui gatilhos sem alterar dados: a publicação de revisão de conjunto ou de composição não muda o conteúdo do rascunho (`freeze_parameter_values` e `check_composition_revision` passam a valer também na transição); `check_composition_calculation` só aceita cálculo de quem publicou, na mesma transação (`xmin` da revisão publicada igual a `pg_current_xact_id()`), aplica o desconto também ao preço de venda, marca gratuito com desconto de 100% e confere a memória (política, base, custo direto, PU, gratuito e, para composição calculada, linhas com valor cuja soma arredondada a 6 casas é o custo direto); a política restritiva `pricing_calculation_reviewer` exige Revisar e disponibilizar edições na inclusão do cálculo (redundante com a exigência de ter publicado, mantida como defesa em profundidade); `guard_composition` e `guard_parameter_set` passam a valer também na inclusão (Preparar, em nome próprio, ativa, versão 1, sem revisão vigente e sem arquivamento) e a descrição da composição não muda (o papel de execução perde `UPDATE (description)`); `composition_graph_guard` recusa escrita no grafo fora do nível de isolamento leitura confirmada, antes da trava por empresa; componente que é outra composição fica na categoria do tipo dela. A migração não foi alterada depois de aplicada no banco de desenvolvimento.

A migração `0031_budgets.sql` (issue 18, decisão [0016](decisoes/0016-orcamentos.md), O1 a O16) cria os grupos de serviço da empresa, o orçamento sobre a referência de acesso do tipo Orçamento (filha de contrato), gestores, variações por obra (`budget_variations`, uma por obra do contrato ou obra vinculada), revisões temporais (`budget_revisions`, só a revisão 1 em conferência nesta etapa), níveis (`budget_nodes`, grupo, etapa e subetapa), itens (`budget_items`, com origem manual, catálogo, colagem ou cópia, total `trunc(Q × PU, 2)` conferido), operações para desfazer (`budget_operations`), cronograma (`budget_schedules`, `budget_schedule_periods`, `budget_schedule_cells`) e a seleção de contexto por pessoa (`budget_selections`). Os gatilhos `guard_budget*` repetem no banco as conferências da aplicação: criação só por administrador, variação na obra certa, gestor com vínculo de edição, níveis, faixas, imutabilidade de código, unidade e origem, exclusão só lógica (o papel de execução não tem `DELETE` nas linhas da planilha) e calendário civil só com justificativa. `guard_budget_sheet` exige gestor ativo com vínculo vigente, reserva própria vigente da revisão em `edit_allocations` e revisão em conferência sem contrato; a restrição adiada `budget_revision_advanced` exige que a revisão tenha avançado na mesma transação (`updated_at = now()` gravado por `guard_budget_revision`, que também aceita só versão + 1, e a mesma pessoa), conferida também depois de `ROLLBACK TO SAVEPOINT`. `guard_budget_allocation` impede que a reserva vigente de outra pessoa sobre uma revisão de orçamento seja tomada ou apagada por instrução direta (o administrador só a apaga ao inativar o gestor). As políticas restritivas `budget_reader` limitam a leitura do orçamento, das revisões, linhas, níveis, operações, cronograma, gestores e variações ao administrador e a quem tem vínculo vigente com Consultar ou Editar orçamento na referência exata. Os GRANTs por coluna do papel de execução estão em `migration.rs`. Antes do commit, a migração foi alterada só em bancos de teste descartáveis; ela foi aplicada ao banco de desenvolvimento pela primeira vez na rodada final de gates e não mudou depois disso.

A migração `0033_budget_sheet_files.sql` (issue 19, decisão [0017](decisoes/0017-planilhas-orcamentarias.md)) cria `budget_sheet_imports` (lote enviado: arquivo até a leitura, SHA-256, convenção, situação, mapeamento, leitura e decisão) e `budget_sheet_import_rows` (células lidas como texto JSON e a marca de exclusão explícita). `guard_budget_sheet_import` aceita o lote na fila só em nome de quem envia, com a reserva vigente da revisão; só a leitura sem autor tira da fila, apagando o conteúdo; só quem enviou ajusta, aplica (com a operação `import` própria na versão gravada) ou descarta; lote decidido não muda; arquivo, revisão e autoria não mudam. `guard_budget_sheet_import_row` aceita linhas só da leitura com a reserva da fila vigente e depois só a troca da marca de exclusão por quem enviou, com a reserva de edição. `budget_sheet_imports_ready` (SECURITY DEFINER) lista a fila de forma justa entre empresas, sem conteúdo. A política restritiva `own_import` limita a leitura dos lotes e das linhas a quem enviou, enquanto ainda lê a revisão. A mesma migração reescreve as políticas `budget_reader` da 0031 em níveis, itens, operações e cronograma como subconsulta sem correlação, com o mesmo resultado, para ler 10.000 serviços dentro do limite de 5 s por instrução. O papel de execução tem `SELECT` e `INSERT` nas duas tabelas e `UPDATE` só nas colunas mutáveis; não tem `DELETE`. A migração foi alterada só em bancos de teste descartáveis antes de ser aplicada ao banco de desenvolvimento, na véspera da rodada final de gates, e não mudou depois disso.

A migração `0034_budget_sheet_review.sql` (correção da revisão 019; decisão [0017](decisoes/0017-planilhas-orcamentarias.md), P19 a P26) corrige o parágrafo acima, que afirmava mais do que o banco garantia: na 0033, com o autor vazio, o papel de execução lia todos os lotes da empresa e gravava linhas em lote alheio. Agora a fila lista os lotes por `budget_sheet_imports_waiting` (SECURITY DEFINER, com o autor de cada lote, sem conteúdo) e abre cada transação em nome de quem enviou e, depois de reservar, com `canteiro.sheet_lease`; `guard_budget_sheet_import` só deixa reservar com o autor do lote (um leitor por vez, prazo até 1 hora, tentativa contada), tirar da fila com a reserva vigente da própria transação e o número exato de linhas gravadas, e confere o SHA-256 contra o arquivo na inclusão e o resumo e o total depois na aplicação; `guard_budget_sheet_import_row` exige o autor e a reserva da transação. A política `own_import` não mostra nada sem autor. Um índice único impede a mesma operação de importação em dois lotes. O gatilho `budget_sheet_import_decided` (SECURITY DEFINER) apaga as linhas do lote decidido; `budget_sheet_imports_expire` (SECURITY DEFINER, chamada pelo serviço de tarefas) encerra lotes abertos há mais de 30 dias e apaga o nome do arquivo de lote decidido há mais de 30 dias, e o gatilho só aceita do dono do esquema essas duas mudanças. `guard_budget_allocation` passa a exigir, na reserva de edição de revisão de orçamento, a própria pessoa como titular, sessão dela, vínculo de gestor com edição e revisão imutável. As conferências de autoria seguem o limite descrito acima: o papel de execução, compartilhado pela API e pelo serviço de tarefas, pode declarar qualquer autor. A migração foi alterada só em bancos de teste descartáveis antes de ser aplicada ao banco de desenvolvimento na rodada final de gates.

A migração `0035_budget_revisions.sql` (issue 20; decisão [0018](decisoes/0018-revisoes-precos.md)) grava a linhagem da revisão (`source_revision_id`, `creation_mode`, `price_edition_id`, `creation_reason`), com um índice único parcial que permite uma só revisão `in_review` por variação. `guard_budget_revision` passa a aceitar revisão a partir da segunda só de gestor com vínculo de edição, da mesma variação e orçamento, com o número seguinte e, no modo de atualização, edição disponibilizada e não retirada; a linhagem não muda depois. Na transação de criação (`budget_revision_creating`), `guard_budget_node_lineage`, `guard_budget_item_origin` e `guard_budget_schedule_lineage` só aceitam níveis, serviços, cronograma, períodos e percentuais copiados da origem (mesmo conteúdo, preço da edição quando atualiza), `guard_budget_creating` recusa qualquer outra mudança, e o gatilho adiado `check_budget_revision_copy` confere no fim que a cópia está completa. `budget_price_updates` e `budget_price_update_lines` registram cada atualização por fator ou índice e não aceitam alteração nem exclusão; os gatilhos conferem autor, quantidade e preço atuais, preço novo `round(preço × fator, 6)` e, no fim da transação, que a planilha recebeu cada preço, que o resumo confere, que "todos" cobre todos os serviços ativos e que o acúmulo foi declarado. As novas tabelas seguem o isolamento por empresa e a leitura restrita do orçamento. As colunas novas não entram nas permissões de alteração do papel de execução. A migração foi alterada só em bancos de teste descartáveis antes de ser aplicada ao banco de desenvolvimento.

A migração `0036_budget_revisions_review.sql` (correção da revisão 020; decisão [0018](decisoes/0018-revisoes-precos.md), R14) troca três funções e um índice, sem alterar dados além do expurgo final. `guard_budget_allocation` recusa reservar ou renovar a reserva de revisão que não está em conferência ou que está vinculada a contrato; a reserva vigente pode ser encerrada. Com isso, a regra "revisão aprovada não muda" tem duas camadas no banco: a reserva e `budget_sheet_writable`. O índice único `budget_revisions_preparing` passa a contar só a revisão em conferência e sem contrato. `guard_budget_sheet_import` e `budget_sheet_imports_expire` apagam o nome do arquivo e o nome da aba no próprio encerramento do lote aberto por mais de 30 dias (o prazo conta do envio) e o nome da aba, junto com o do arquivo, do lote decidido há mais de 30 dias; os lotes já expurgados perdem o nome da aba na migração. A migração foi alterada só em bancos de teste descartáveis antes de ser aplicada ao banco de desenvolvimento.

A migração `0037_budget_sheet_expired_names.sql` (revisão 020-fix, M3) apaga o nome do arquivo, o nome da aba e os títulos dos lotes que a 0034 encerrou pelo prazo sem expurgo (`failed`, `expired`, `name_purged` falso), pelo ramo de manutenção da guarda dos lotes. Sem ela, esses lotes guardariam os nomes até 60 dias depois do envio. Teste: `expired_names_migration_purges_batches_closed_before_0036` aplica até a 0036, grava os lotes como a 0034 os deixava e aplica a 0037.

A migração `0028_compositions.sql` (issue 17, decisão [0015](decisoes/0015-composicoes-precos.md)) cria `pricing_parameter_sets`, `pricing_parameter_revisions`, `compositions`, `composition_revisions`, `composition_components` e `composition_calculations`, todas com isolamento por empresa, leitura só com Consultar catálogos ou para o administrador (`canteiro.catalog_reader`), inclusão e alteração só com Preparar ou Revisar, sem exclusão (exceto componentes de rascunho) e sem `TRUNCATE`. Gatilhos: `guard_pricing_revision` e `check_composition_revision` só aceitam rascunho novo de quem prepara, com a pessoa como único autor; alteração de rascunho só por quem prepara, acumulando a lista de autores; publicação só por quem revisa e não está na lista (a restrição de tabela repete a regra); revisão publicada ou substituída não muda, e a composição precisa estar ativa, com edição disponibilizada e não retirada, filhas com revisão publicada e componentes quando calculada pela fórmula. `guard_composition_component` aceita componente só no rascunho, por autor com Preparar, confere item na edição, categoria compatível com a do catálogo, equipe em h, transporte em t·km, unidade diferente só com conversão registrada, filha ativa e ausência de ciclo (`WITH RECURSIVE`, sob `pg_advisory_xact_lock` por empresa). `guard_composition` mantém código, unidade e tipo imutáveis, versão crescente, arquivamento uma vez, com motivo, por quem prepara e recusado com uso direto. `check_composition_calculation` aceita cálculo só de revisões publicadas, pelo próprio ator, e confere PU = arredondar6(custo × (1 + BDI) × (1 − desconto)) com BDI zerado quando incorporado ou preço de venda, e o indicador de gratuito; cálculos não mudam. Um rascunho por composição e por conjunto, e uma revisão publicada por conjunto, por índice único parcial. O papel de execução recebe inclusão e alteração apenas das colunas de situação e conteúdo do rascunho. O que só a aplicação confere está listado na decisão 0015. A migração não foi alterada depois de aplicada no banco de desenvolvimento.
