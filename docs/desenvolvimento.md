# Desenvolvimento em Rust e PostgreSQL

Este procedimento cobre a fundação, a persistência PostgreSQL e a sequência de interface, cálculos, autenticação e organizações até a issue 9. O aplicativo permanece em desenvolvimento. Cadastro verificado, sessões, recuperação, segundo fator e fila de e-mail de acesso estão descritos no [guia de segurança e acesso](seguranca-acesso.md). A rota `/organizacoes`, os convites, membros, pedidos de acesso e isolamento estão no [guia de empresas](organizacoes.md). A rota `/permissoes` e a política de direitos por obra e contrato estão no [guia de alçadas](permissoes-alcadas.md). A rota `/historico`, a auditoria encadeada, as chaves de operação, a saída transacional e o consumidor de avisos estão no [guia de auditoria e concorrência](auditoria-concorrencia.md). Operações comerciais de obras acompanham as etapas seguintes.

## 1. Requisitos

- Git e Rustup em Linux x86_64, com compilador C/C++ e ferramentas de ligação disponíveis.
- Acesso aos registros oficiais de Rust, crates.io e ao banco de avisos RustSec.
- Pelo menos 8 GiB de RAM recomendados para compilar; o repositório limita o paralelismo a dois processos e remove símbolos de depuração dos perfis de desenvolvimento/teste para controlar memória.
- Chrome e ChromeDriver compatíveis somente para os ensaios do navegador. A integração contínua usa Chrome for Testing e ChromeDriver `156.0.8078.80`, ambos fixados.
- PostgreSQL para executar a API, as migrações e os testes de integração. A integração contínua fixa a imagem `postgres:17.7-bookworm`; o [guia de persistência](persistencia.md) descreve identidades, bancos e configuração externa.

`rust-toolchain.toml` instala Rust `1.99.1`, `rustfmt`, `clippy` e `wasm32-unknown-unknown`. As dependências diretas têm versões exatas; `Cargo.lock` fixa o grafo completo. O servidor não precisa de Node e não existe aplicação JS/TS própria.

## 2. Compilar um checkout limpo

Na raiz do repositório:

```sh
rustup show
cargo xtask setup
cargo xtask check
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo test --locked -p canteiro-persistence -- --ignored --nocapture
cargo test --locked -p canteiro-application -- --ignored --nocapture --test-threads=1
cargo deny --locked check
cargo xtask build
cargo clippy --locked -p canteiro-web --no-default-features --features hydrate --target wasm32-unknown-unknown -- -D warnings
cargo xtask budget
```

Os testes ignorados de persistência e aplicação exigem `CANTEIRO_TEST_DATABASE_URL` previamente injetada e acesso administrativo a uma instância descartável, exclusivamente de teste. Eles criam bases e identidades próprias. A ausência dessa configuração produz falha, sem substituir o PostgreSQL por simulação. A compilação e os testes unitários não exigem banco; os cenários de integração precisam ser executados explicitamente. Depois de provisionar a base de desenvolvimento e injetar uma única `CANTEIRO_AUTH_KEY` temporária e uma única `CANTEIRO_PARTY_DATA_KEY` temporária (`1:` seguido de 32 bytes aleatórios em base64url) para essa base, executar também `cargo test --locked -p canteiro-api --test auth -- --ignored --nocapture --test-threads=1` e a suíte de navegador. A suíte de navegador remove a conexão administrativa do ambiente do servidor e do navegador na origem (`env_remove`) e confere em `/proc` que nenhum processo dos grupos que ela iniciou, nem descendente deles, a recebeu; processo que se separa por bifurcação dupla (pai passa a ser o processo 1 ou um subreaper) fica fora dessa conferência, e a garantia é a remoção na origem. As chaves da fixture não devem mudar entre execuções que conservam a mesma base.

`setup` instala `wasm-bindgen-cli 0.2.130` e `cargo-deny 0.20.2`. O comando conserva uma instalação existente somente se a versão coincidir. A versão do gerador de interoperabilidade também precisa coincidir com `wasm-bindgen` no lock.

`build` compila separadamente:

```sh
cargo build --locked -p canteiro-api -p canteiro-jobs -p canteiro-persistence --release
cargo build --locked -p canteiro-web --no-default-features --features hydrate --target wasm32-unknown-unknown --profile wasm-release
```

As duas compilações usam `--cfg erase_components`. O valor está em `.cargo/config.toml` (`[build] rustflags`), que vale para `cargo build`, `cargo test` e `cargo clippy` quando não há `RUSTFLAGS`, `CARGO_ENCODED_RUSTFLAGS` nem flags por alvo (`[target.<alvo>] rustflags` na configuração global ou `CARGO_TARGET_<ALVO>_RUSTFLAGS`): o Cargo usa só a primeira fonte de flags presente, e `build.rustflags` é a última. O `xtask build` impõe o mesmo valor por `CARGO_ENCODED_RUSTFLAGS`, a fonte de maior precedência, nas duas compilações; para com explicação se o ambiente tiver `CARGO_TARGET_*_RUSTFLAGS` ou `CARGO_BUILD_RUSTFLAGS`, substitui `RUSTFLAGS` e registra em `target/evidence/build.json` as flags efetivas, a fonte e as variáveis ignoradas. As flags são as mesmas de `cargo build` com a configuração do repositório; ao alternar entre os dois, só o `ring` e os pacotes que dependem dele são recompilados, porque o script de compilação dele observa `CARGO_ENCODED_RUSTFLAGS`. Com ele, o Leptos apaga o tipo de cada componente e de cada trecho reativo, o que reduziu o WebAssembly inicial de 1.038.881 B para 607.884 B com Brotli ([decisão 0008](decisoes/0008-orcamento-wasm.md)). Servidor e navegador precisam da mesma configuração; com valores diferentes, a hidratação não reconhece o HTML do servidor. A primeira compilação depois de mudar a configuração refaz todas as dependências. `wasm-opt` não é usado: nas medições, todos os níveis aumentaram o tamanho transferido com Brotli.

Em seguida, produz a interoperabilidade com `wasm-bindgen`, copia o CSS, gera os arquivos Brotli, renderiza a rota inicial pelo próprio serviço HTTP e mede o conjunto resultante. Não exporte `LEPTOS_OUTPUT_NAME`: o processo de compilação remove essa variável, pois ela muda a convenção de nome do WASM dentro do Leptos. O nome em execução é configurado por `LeptosOptions`.

Não use `--all-features` para compilar servidor e navegador juntos. `ssr` e `hydrate` pertencem a alvos diferentes; cada um possui sua verificação própria.

Os arquivos distribuíveis são `target/release/canteiro-api`, `target/release/canteiro-db`, `target/release/canteiro-jobs` e `target/site/`. Não versione `target/`. O binário, as migrações embutidas e os arquivos da interface devem ser publicados como uma única versão, sem misturar resultados de compilações diferentes.

## 3. Executar localmente

Provisione o banco e as identidades separadas conforme o [guia de persistência](persistencia.md). Injete `CANTEIRO_ENV`, `CANTEIRO_MIGRATION_DATABASE_URL` e `CANTEIRO_DATABASE_URL` no processo administrativo. As duas conexões precisam apontar ao mesmo banco e a usuários diferentes.

Para iniciar a API, injete também `CANTEIRO_AUTH_KEY` e `CANTEIRO_PARTY_DATA_KEY` e configure `CANTEIRO_PUBLIC_ORIGIN`. O envio usa `CANTEIRO_AUTH_MAIL_CREDENTIAL` e `CANTEIRO_AUTH_MAIL_FROM` com remetente verificado na Resend. Homologação exige HTTPS e transporte configurado; os detalhes estão no [guia de acesso](seguranca-acesso.md#8-configuração-por-ambiente). O modo `--render-shell` não recebe nem requer esses segredos.

```sh
target/release/canteiro-db migrate
env -u CANTEIRO_MIGRATION_DATABASE_URL target/release/canteiro-api
```

O primeiro comando aplica e confere as migrações; o segundo inicia a API somente com a identidade de execução. Fora de desenvolvimento e teste, a tabela de municípios da [carteira](carteira.md#tabela-de-municípios) começa vazia: carregue o arquivo oficial com `target/release/canteiro-db load-municipalities <arquivo> "<fonte e versão>"`, também com a identidade de migração. A inicialização normal exige a conexão de execução, esquema acessível, ambiente compatível e papel sem privilégios que contornem o isolamento. O histórico de migrações precisa coincidir com a versão embutida no binário, incluindo versões, integridade e execução concluída. Banco antigo, migração desconhecida ou integridade divergente são recusados. A migração não ocorre automaticamente no servidor HTTP. `--render-shell` continua disponível sem conexão ao banco para a compilação e a medição dos artefatos.

Abrir `http://127.0.0.1:3000`. A página contém apresentação útil mesmo sem scripts. Quando a hidratação termina, o botão abre detalhes apenas nesta aba. Se o carregamento não termina em dez segundos, aparece a orientação para conferir a conexão e recarregar. A ação não cria nenhum registro.

`GET /healthz` informa apenas que o processo HTTP está em execução. Não é uma verificação de banco, autenticação ou prontidão comercial. Endereços inexistentes retornam 404; arquivos de configuração e do repositório não são publicados pelo servidor.

```sh
target/release/canteiro-jobs --check
```

O comando acima confere o executável sem conectar ao banco. O consumidor de avisos usa as mesmas entradas `CANTEIRO_ENV` e `CANTEIRO_DATABASE_URL` da API, com a identidade de execução:

```sh
target/release/canteiro-jobs --once
target/release/canteiro-jobs
```

`--once` processa um lote de mensagens prontas, reexamina até 20 arquivos em quarentena cujo prazo chegou (somente com `CANTEIRO_OBJECT_ROOT` definido, a mesma raiz da API), encerra envios de documento vencidos e descarta respostas guardadas vencidas. Sem `CANTEIRO_OBJECT_ROOT`, o processo avisa e não toca em arquivos. Sem argumentos, o processo repete o lote a cada 5 segundos quando não há trabalho e encerra com o sinal do sistema, terminando o lote em andamento. As regras de reserva, tentativas e deduplicação estão no [guia de auditoria e concorrência](auditoria-concorrencia.md#saída-transacional).

Nem a inicialização nem `--once` devolvem à inspeção os envios de PDF suspensos por falhas seguidas do leitor isolado ([documentos](documentos.md)). Depois de corrigir o leitor, o operador os retoma com um comando próprio, que confere o leitor como o serviço faria e usa a credencial de operação, a mesma das migrações:

```sh
CANTEIRO_MIGRATION_DATABASE_URL=... target/release/canteiro-jobs --retomar-suspensos --operador "Nome de quem retoma" --motivo "leitor de PDF reinstalado na versão 0.1.0" [--empresa <identificador da empresa>] [--envio <identificador do envio>]
```

Quem retoma (3 a 120 caracteres) e o motivo (3 a 200 caracteres) são obrigatórios e vão para a auditoria de cada envio retomado, com origem de operação e o nome do comando. Sem `--empresa` nem `--envio`, todos os suspensos de todas as empresas voltam; prefira limitar à empresa ou ao envio cujo problema foi corrigido, para não devolver à inspeção arquivos que derrubam o leitor por conta própria. A pessoa autora de cada envio retomado recebe o aviso "A inspeção do seu documento recomeçou". Envios cujo prazo de 7 dias já venceu não são retomados: o serviço os encerra como "não foi possível inspecionar" e a pessoa precisa enviar de novo. O papel de execução não lista os suspensos de todas as empresas, e o banco recusa a retomada, a mudança do prazo e o encerramento antes do prazo de um envio suspenso feitos com esse papel, mesmo por SQL direto (rodada 8, m2). O descarte é aceito quando a pessoa definida na sessão (`canteiro.actor_id`) é a autora do envio; esse parâmetro é definido pela aplicação, e quem controla a conexão do papel de execução também consegue defini-lo por SQL direto, então essa conferência protege contra erro da aplicação, não contra uso indevido da credencial (revisão 010-fix8, m1).

## 4. Configuração e segredos

| Entrada | Desenvolvimento | Homologação |
|---|---|---|
| `CANTEIRO_ENV` | `development`, padrão | `homologation` |
| Endereço padrão | `127.0.0.1:3000` | `0.0.0.0:3000` |
| `CANTEIRO_BIND_ADDR` | Sobrescreve somente o endereço público de escuta | Mesma regra |
| `CANTEIRO_SITE_ROOT` | Diretório dos arquivos compilados, padrão `target/site` | Caminho do artefato da mesma versão |
| `CANTEIRO_DATABASE_URL` | Conexão externa da identidade de execução | Conexão de outro banco e outra identidade, próprios da homologação |
| `CANTEIRO_MIGRATION_DATABASE_URL` | Somente no processo de migração e em `canteiro-jobs --retomar-suspensos` | Somente no processo de migração da homologação e no comando do operador |
| `CANTEIRO_OBJECT_ROOT` | Diretório privado (0700, caminho absoluto) dos documentos enviados; sem ele, envios e downloads ficam suspensos | Volume privado e com cópia de segurança, compartilhado somente entre API e `canteiro-jobs` |
| `CANTEIRO_DOCUMENT_SCAN` | `structural` (padrão) ou `unavailable` para ensaiar quarentena | Registrar o verificador usado; liberação comercial exige antivírus real ([decisão 0003](decisoes/0003-documentos.md)) |
| `CANTEIRO_PDF_SANDBOX` | Opcional: caminho absoluto do leitor isolado de PDF; padrão `canteiro-pdf-sandbox` ao lado do executável (gerado por `cargo xtask build`). Sem o programa, API e `canteiro-jobs` não iniciam | Mesmo artefato da versão, sem permissão de escrita para o usuário do serviço ([documentos](documentos.md#processo-isolado)) |
| `CANTEIRO_PDF_SANDBOX_USER` | Opcional: `uid:gid` numéricos, diferentes de zero, do usuário de serviço do leitor isolado quando API ou `canteiro-jobs` rodam como `root`; padrão `65534:65534`. Esse usuário não pode ter acesso ao armazenamento nem ao ambiente do serviço, e precisa conseguir atravessar o diretório do programa e executá-lo. Em qualquer ambiente, API e `canteiro-jobs` não iniciam se o filho continuar inspecionável por outros processos do mesmo usuário. Com `CANTEIRO_ENV` diferente de `development`, também não iniciam se o filtro de chamadas de sistema não for instalado, se o programa for legível pelo grupo ou por outros, ou, como `root`, se o usuário for o `nobody` (65534), se o filho não trocar de usuário ou não tiver rede própria (o contêiner precisa permitir `unshare(CLONE_NEWNET)`); a rede própria é conferida também em cada inspeção. Cada PDF usa dois leitores em sequência (cópia e conferência), cada um com até 1,5 GiB de espaço de endereçamento, até 4 inspeções ao mesmo tempo por processo | Usuário de serviço dedicado, diferente de `nobody`; programa com dono `root` e permissão 0711 ([documentos](documentos.md#processo-isolado)) |

As bases públicas estão em `config/development.toml` e `config/homologation.toml`. Ambientes não reconhecidos são recusados. A fundação ainda não habilita o ambiente de produção.

Exemplo de execução de homologação em ambiente controlado:

```sh
CANTEIRO_ENV=homologation CANTEIRO_SITE_ROOT=target/site env -u CANTEIRO_MIGRATION_DATABASE_URL target/release/canteiro-api
```

A conexão externa de execução e as migrações da homologação precisam estar preparadas antes desse comando. A exposição, TLS e controle de acesso pertencem à infraestrutura de homologação. Este comando não provisiona hospedagem nem configura um domínio.

Segredos devem ser injetados no ambiente do processo por um cofre ou pelo serviço de execução. `.env.example` contém apenas configurações públicas e não é carregado automaticamente. Arquivos `.env` locais e valores secretos literais são recusados pela política de validação; mantenha os segredos fora do diretório do repositório.

O adaptador recebe uma URL externa por `DatabaseSettings::from_external_url`, não serializa essa configuração e oculta seu conteúdo em erros e diagnóstico. A API consulta somente `CANTEIRO_DATABASE_URL`; a ferramenta administrativa consulta também a configuração de migração. A credencial administrativa não deve ser fornecida ao processo HTTP. Credenciais jamais devem entrar no crate web ou nos contratos públicos. Um marcador persistido identifica `development`, `homologation` ou `test`; tentar reutilizar o banco com outro ambiente é recusado.

## 5. Verificações

| Comando | O que confere |
|---|---|
| `cargo xtask plan` | Sequência das 72 etapas, dependências, fontes e correspondência das regras entre plano, matriz e registros |
| `cargo xtask policy` | Ausência de lógica JS/TS própria, scripts inline próprios e credenciais embutidas detectáveis |
| `cargo xtask check` | Plano e política |
| `cargo xtask build` | Servidor, migrador, processamento, leitor isolado de PDF, WASM, interoperabilidade, Brotli e orçamento |
| `cargo xtask budget` | Integridade das versões Brotli e soma do conjunto inicial, incluindo arquivos adicionais |
| `cargo test --locked -p canteiro-persistence -- --ignored --nocapture` | Migrações, isolamento, falhas e concorrência contra PostgreSQL real |
| `cargo test --locked -p canteiro-pdf` | Cópia segura de PDF e limites do processo isolado (compila o programa `canteiro-pdf-sandbox` antes) |
| `cargo test --locked -p canteiro-api --test auth -- --ignored --test-threads=1` | Fronteira HTTP contra a base de desenvolvimento; além de `CANTEIRO_DATABASE_URL`, `CANTEIRO_AUTH_KEY` e `CANTEIRO_PARTY_DATA_KEY`, exige `CANTEIRO_MIGRATION_DATABASE_URL` para reproduzir uma versão em PDF anterior à cópia segura |
| `cargo xtask ci` | Formatação, análise, testes unitários e de banco real, dependências, compilação e navegador; requer instância de teste, banco da API migrado, ferramentas, Chrome e driver previamente configurados |

As verificações de segredos são uma barreira automatizada de formatos e padrões conhecidos, complementada pela revisão do código. A única exceção de manutenção de dependências está justificada na [decisão técnica da fundação](decisoes/0001-fundacao.md); outras advertências de segurança não recebem exceção automática.

Os limites de UX13 são 1 MiB para WASM, 80 KiB para interoperabilidade JS e 60 KiB para CSS, com Brotli nos arquivos externos. O orçamento soma todos os `.wasm` servidos em `target/site`; não há divisão do pacote por rota, então a entrada principal é o próprio pacote. Em 23/12/2026 o WASM ocupava 607.884 B (folga de 42%). Os scripts inline são cobrados pelo tamanho sem compressão, de forma conservadora, pois fazem parte da resposta HTML inteira. O orçamento não apresenta compressões isoladas desses trechos como se fossem transferências reais.

## 6. Ensaios do navegador

Prepare o banco de desenvolvimento com as migrações e mantenha `CANTEIRO_DATABASE_URL` disponível para os servidores iniciados pelo ensaio. Defina caminhos de Chrome e ChromeDriver compatíveis, já instalados:

```sh
CANTEIRO_BROWSER_BIN=/caminho/chrome CANTEIRO_WEBDRIVER_BIN=/caminho/chromedriver cargo test --locked -p canteiro-e2e -- --ignored --nocapture
```

Os testes iniciam os processos e usam cópias temporárias dos arquivos compilados. Conferem SSR com scripts desativados, hidratação, ausência de divergência, teclado, foco, largura móvel e recuperação após falta do WASM. O teste de desempenho separa computador e celular, cache vazio e repetição, com vinte navegações em cada grupo. Não executá-los com cargas concorrentes se o resultado for usado para comparação de desempenho.

O navegador e seu driver ausentes fazem o ensaio falhar. Os testes marcados `ignored` no comando básico são executados explicitamente pela integração contínua depois da compilação dos artefatos.

Os ensaios de navegador usam só a conexão de execução. Até a issue 20 alguns simulavam a revisão aprovada com uma conexão de superusuário (`CANTEIRO_E2E_ADMIN_DATABASE_URL`); desde a issue 21 a aprovação segue o caminho real da tela e a variável não é mais necessária. O ensaio continua removendo essa variável do ambiente do servidor, do driver e do navegador, e conferindo no Linux o ambiente de cada processo desses grupos e de cada descendente deles, mesmo que tenha saído do grupo (por exemplo, o tratador de falhas do navegador), para que uma conexão administrativa definida por engano nunca chegue a eles.

Rode o pacote inteiro (`cargo test --locked -p canteiro-e2e -- --ignored --nocapture`), como a integração contínua, e não só os arquivos da issue: foi assim que a falha de `browser.rs` entre as issues 13 e 20 passou sem ser vista ([registro da issue 20](validacao/ISSUE-020.md)).

O ensaio do cronograma contratual (`tools/e2e/tests/quotations/contract_schedule.rs`, issue 26) é o primeiro a formalizar um contrato: envia o instrumento e o termo aditivo fictícios pela API de documentos (abertura, transferência do conteúdo e inspeção do servidor), registra a assinatura externa e só então segue pela tela. Precisa do armazenamento de documentos configurado como nos ensaios de documentos.

O ensaio da ordem de início (`tools/e2e/tests/quotations/contract_start_order.rs`, issue 27) repete a formalização e a aprovação do cronograma zero pela API, envia a ordem assinada fictícia e só então usa a tela: o gestor prepara e quem formaliza autoriza pelo teclado, com capturas a 360 e 1280 px.

O ensaio do diário de obra (`tools/e2e/tests/quotations/field_diary.rs`, issue 28) reaproveita a preparação do ensaio da ordem de início (`ready`), autoriza o início pela API e só então usa a tela `/diario-obra`: abre a folha do dia, mostra a recusa de equipe inválida com os campos mantidos, envia uma foto JPEG fictícia com localização no próprio arquivo e uma PNG sem localização pelo campo de arquivo (progresso visível), envia para conferência, confirma com outra pessoa, abre nova revisão e consulta a revisão 1, com capturas a 360 e 1280 px. As imagens são geradas no próprio teste (ponto em alto-mar).

O ensaio de qualidade (`tools/e2e/tests/quotations/quality.rs`, issue 29) usa a mesma preparação com contrato de despesa (`ready_as(h, "expense")`): quem confere abre a não conformidade pelo teclado, o responsável anexa a evidência e recebe a recusa por versão antiga com o texto mantido (outra sessão altera a ficha pela API), quem confere encerra; o gestor prepara a advertência, outro gestor emite pelo teclado, a fila é esvaziada pelo próprio ensaio e o fornecedor responde. Capturas a 360 e 1280 px. Os PDFs são gerados no teste.

O ensaio da paralisação (`tools/e2e/tests/quotations/contract_pause.rs`, issue 30) autoriza o início pela API, envia os termos assinados e a foto fictícios e usa a tela pelo teclado: o gestor abre a ordem, recebe a recusa sem foto com o texto mantido e prepara; quem formaliza autoriza; o gestor prepara a retomada de 3 dias e quem formaliza autoriza; o gestor prepara o registro de ajuste; quem só consulta vê a seção sem formulários. Capturas a 360 e 1280 px.

O ensaio da medição (`tools/e2e/tests/quotations/contract_measurement.rs`, issue 31) autoriza o início pela API e usa a tela pelo teclado: quem registra a execução tenta preparar a capa Sem avanço com justificativa curta, recebe a recusa com o texto mantido e prepara; quem confere registra o Sem avanço quando o período já terminou (ou a ficha mostra a data a partir da qual é possível); quem só consulta vê a cronologia sem formulários. Capturas a 360 e 1280 px.

Medidas, imagens e resultados ficam em `target/evidence/`. O workflow preserva esse diretório como artefato associado ao commit. As evidências anteriores da fundação permanecem no [registro da issue 1](validacao/ISSUE-001.md); não substituem a execução da revisão atual.

## 7. Banco real na integração contínua

O workflow mantém as verificações de Rust, dependências, SSR, WASM, orçamento e navegador. Acrescenta PostgreSQL `17.7`, executa explicitamente os testes marcados `ignored` da persistência, provisiona um banco de desenvolvimento com migrador e execução separados e aplica `canteiro-db migrate` antes de iniciar o navegador.

A instância é descartável e não contém dados reais. A porta do contêiner é publicada apenas em `127.0.0.1`; autenticação local sem senha é uma configuração exclusiva desse ensaio. Os endereços fictícios no workflow não são credenciais de cliente e não devem ser reutilizados em hospedagem ou homologação. A conexão administrativa dos testes e a conexão de migração ficam restritas aos respectivos passos. O passo de navegador recebe só a conexão de execução para os servidores.

`target/evidence/persistence.log` e `target/evidence/migrations.log` registram a execução sem imprimir as configurações externas. Os passos usam `pipefail`, de modo que preservar a saída com `tee` não oculta falhas dos testes ou da migração.
