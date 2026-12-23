# Documentos, anexos e versões

Guia da issue 10. As decisões de produto estão em [0003](decisoes/0003-documentos.md) e, após a revisão adversarial, em [0005](decisoes/0005-correcoes-revisao-issue-010.md) e [0007](decisoes/0007-copia-segura-pdf.md) (cópia segura de PDF); a validação, em [ISSUE-010](validacao/ISSUE-010.md).

## 1. O que a pessoa vê

A tela `/documentos` lista as obras, contratos e orçamentos que a pessoa pode consultar na empresa selecionada. Para cada referência:

- **Documentos da referência:** título, categoria, formato, tamanho, versão ativa e situação (ativo ou retirado).
- **Anexar novo documento:** título, categoria, descrição desta versão e arquivo. Aparece somente para quem tem o ato "Anexar documentos" na referência. O limite e os formatos aceitos ficam escritos acima do formulário.
- **Transferência:** barra de progresso com percentual. Se a conexão cair, a tela mantém os campos e oferece enviar o arquivo de novo pelo mesmo envio, sem duplicar.
- **Recusa:** a mensagem explica o motivo (extensão que não corresponde ao conteúdo, PDF que não pode ser lido ou copiado com segurança, proteção por senha, arquivo danificado, tipo não permitido, arquivo idêntico à versão ativa) e o que fazer. Título, categoria e descrição continuam preenchidos.
- **Seus envios em andamento ou não aceitos:** envios recusados, em verificação ou em conflito, com a explicação de cada um.
- **Versões:** todas as versões, com autor, datas, descrição, tamanho e hash SHA-256. A versão ativa é marcada. Baixar entrega o arquivo como anexo; imagens têm "Ver prévia".
- **Cópia segura de PDF:** todo PDF aceito vira uma cópia regravada só com as páginas (seção 7). A mensagem de aceite, o texto acima do formulário e cada versão em PDF avisam que scripts, anexos, formulários, ligações, comentários e marcadores ficam de fora e que assinaturas digitais embutidas no PDF não valem na cópia. Quando o arquivo enviado tinha marcações de revisão (comentários, nuvens, carimbos, destaques, desenhos à mão) ou assinaturas embutidas, a mensagem de aceite diz quantas eram e que não aparecem nem valem na cópia; a contagem fica no histórico da versão. O aviso por e-mail de aceite menciona a cópia segura só quando o arquivo é PDF. A versão mostra o SHA-256 do original enviado e o da cópia, que é o arquivo baixado. PDF registrado antes da cópia segura aparece sem o botão Baixar, com orientação para enviar de novo como nova versão.
- **Nova versão:** mantém a anterior. Se outra pessoa registrar uma versão enquanto o arquivo era enviado, o envio fica em conflito: a pessoa compara com a versão ativa e escolhe registrar como versão seguinte ou descartar.
- **Assinaturas externas:** registro de quem assinou, função, data, versão e hash. A tela informa que a assinatura não é aprovação interna, não foi verificada pelo sistema e, quando for de versão anterior, que não se aplica à versão ativa.
- **Retirar documento:** definitivo, com motivo. As versões continuam disponíveis para consulta.

## 2. Ciclo do envio

```
aberto -> recebendo -> (recusado | em quarentena | conflito | aceito)
aberto/recebendo -> expirado (30 min) ; conflito -> aceito | descartado
```

1. `start_upload` registra o envio com título, categoria, descrição, nome e tamanho declarado, conferindo sessão, empresa, versão do contexto, ato de anexar e, para nova versão, a versão esperada do documento. Aceita `Idempotency-Key`: a mesma chave com os mesmos dados devolve o mesmo envio; com dados diferentes, recusa.
2. O arquivo vai por `PUT` no endereço devolvido, com origem, CSRF e `Content-Length` igual ao declarado. O servidor reserva o envio para esta transferência (10 minutos), grava em área temporária privada com nome próprio da transferência, calcula SHA-256 enquanto recebe e para ao passar do limite. Transferência interrompida apaga o temporário e reabre o envio. Terminada a transferência, a reserva é conferida numa leitura curta, sem trava; só então o arquivo entra na quarentena, em `quarantine/{empresa}/{envio}.{transferência}`. A trava do envio vem só na transação da decisão, depois da inspeção, e confere de novo situação e reserva. Transferência com reserva vencida apaga o próprio arquivo e recebe "envio não aguarda mais arquivo", sem tocar o arquivo de outra transferência. Repetir a transferência de envio já decidido exige o mesmo tamanho recebido e devolve a situação quando o conteúdo é o mesmo.
3. Com o arquivo completo, o servidor identifica o formato pelos bytes e confere a extensão. Para PDF, confere cabeçalho e final, gera a cópia segura num processo isolado e limitado (seção 7) e passa a cópia pela verificação estrutural, no processo isolado e de novo no servidor; se a cópia for recusada, o arquivo é recusado. O verificador de segurança examina o original e a cópia. Toda a inspeção tem prazo de 60 segundos e orçamento de passos; no máximo de 1 a 4 inspeções correm ao mesmo tempo em cada processo (uma por processador e uma por 2 GiB de memória da máquina) no máximo 1 inspeção de PDF por empresa e 1 por pessoa, somando todas as empresas da pessoa, em todos os processos (migrações 0015 e 0017; as vagas valem 90 segundos e são renovadas enquanto a inspeção corre), e a espera por vaga dura no máximo 5 segundos (1 segundo no `canteiro-jobs`, que passa ao envio seguinte). A inspeção roda sem transação aberta e sem conexão do banco emprestada: o servidor lê e reserva o envio, devolve a conexão, inspeciona, e só então abre nova transação, trava o envio e confere de novo situação e reserva antes de gravar. Recusa apaga o arquivo; o banco guarda nome, tamanho, hash e motivo.
   Inspeção que não termina não recusa o arquivo na hora: ele fica em quarentena com o motivo no histórico e volta a ser inspecionado pelo `canteiro-jobs`.
   - Servidor ou empresa ocupados (sem vaga no prazo de espera): nova inspeção com espera crescente, sem contar tentativa.
   - Outro PDF da mesma pessoa em inspeção (em qualquer empresa): o envio entra na fila da pessoa e volta logo, sem contar tentativa e sem linha de auditoria a cada espera (só a da chegada à quarentena). A mensagem diz que outro PDF dela está sendo inspecionado e que este será inspecionado em seguida.
   - Processo isolado que não termina no prazo: conta uma tentativa contra o arquivo; depois de 3, o arquivo é recusado como impossível de verificar com segurança. No registro de um envio em conflito a tentativa também conta, e na terceira o envio não pode mais ser registrado.
   - Falha do servidor ou do leitor (programa isolado ausente, de outra versão, encerrado pelo sistema com `SIGKILL`, como faz o limitador de memória do núcleo, memória negada pelo sistema com o mapeado do processo bem abaixo do espaço de endereçamento imposto, encerrado pelo filtro de chamadas de sistema, abortado, com outro término anormal, com resposta fora do formato ou prazo externo de 60 segundos vencido, que só vence por tempo gasto pelo servidor): não conta contra o arquivo e volta com espera crescente (5, 15 e 45 minutos). Depois de 3 voltas o envio fica suspenso (rodada 7, revisão 010-fix6, I1):
     - continua em quarentena e nunca é liberado, sai da inspeção e conta nos 20 envios em andamento da pessoa;
     - a pessoa vê que o leitor de PDF do servidor falhou repetidamente com o arquivo, que a inspeção só recomeça se a operação a retomar, a data a partir da qual o envio será encerrado (o encerramento acontece na primeira verificação automática do `canteiro-jobs` depois dessa data; com o serviço parado, a data mostrada pode já ter passado e o envio continuar suspenso) e que pode descartá-lo pelo botão "Descartar este envio". O botão abre uma confirmação que explica que o descarte é definitivo e que a operação ainda pode retomar a inspeção; só "Confirmar o descarte" envia o comando (`discard_upload`, com `Idempotency-Key`; só a pessoa autora, só com a inspeção suspensa, na empresa da sessão e com vínculo vigente, sem exigir o ato Anexar documentos, rodada 8, m5). O envio suspenso da própria pessoa aparece na lista mesmo que ela tenha perdido a consulta à referência, para que possa descartá-lo;
     - só volta à fila pelo comando do operador `canteiro-jobs --retomar-suspensos --operador "<quem retoma>" --motivo "<motivo>"`, com `--empresa` ou `--envio` opcionais para limitar o alcance ([desenvolvimento](desenvolvimento.md#3-executar-localmente)), nunca na inicialização do `canteiro-jobs` nem em `--once`. A retomada zera as falhas, não recomeça o prazo, grava uma linha de auditoria por envio com origem de operação, o operador e o motivo, e avisa a pessoa autora de que a inspeção recomeçou (rodada 8, m3). O banco recusa a retomada feita pelo papel de execução, com SQL direto (rodada 8, m2);
     - sem retomada, 7 dias depois da primeira suspensão o `canteiro-jobs` encerra o envio sem inspecionar: situação "prazo encerrado" com a explicação "não foi possível inspecionar, envie de novo", sem recusa por defeito do arquivo, com aviso à pessoa, auditoria (`document_inspection_expired`) e o arquivo apagado da quarentena.
     A auditoria registra a primeira volta, a suspensão, a retomada e o encerramento, não cada volta; o alerta operacional (`canteiro::alerta` no registro do processo) sai na primeira ocorrência de cada motivo e, depois, na primeira ocorrência passados 10 minutos do alerta anterior, com a contagem acumulada.
   - Exceção: memória viva acima do teto próprio do processo isolado (768 MiB, conferida pelo próprio processo) é recusa imediata, porque depende só do arquivo.
   Ao abrir um envio de PDF, o servidor confere a cota da última hora: 30 envios de PDF por pessoa na empresa, 60 por pessoa somando todas as empresas e 120 por empresa (valores a confirmar pelo responsável pelo produto). Acima da cota, nada é registrado e a mensagem diz a partir de que horário (de Brasília) o próximo envio de PDF será aceito.
4. Aprovado, o direito de anexar do autor é conferido de novo. Para nova versão, a versão do documento precisa continuar a esperada; senão, conflito. Arquivo idêntico à versão ativa é recusado.
5. Os bytes inspecionados são gravados em `objects/{empresa}/{hash}`, com o hash conferido de novo; para PDF, a cópia segura também é gravada em `objects/{empresa}/{hash da cópia}`. Documento, versão (com os dois hashes) e auditoria são gravados na mesma transação. A cópia da quarentena só é apagada depois da transação confirmada. Se algo falhar antes, nada é registrado, a reserva é liberada e o mesmo envio aceita nova transferência na hora; o objeto já gravado é reaproveitado. Sem conteúdo verificado não existe documento nem versão.

Verificador indisponível mantém o arquivo em quarentena. O processo `canteiro-jobs` reexamina com espera crescente e recusa depois de 20 tentativas; quando decide, avisa o autor pela saída transacional da issue 9. Arquivo da quarentena que não pode ser lido conta como verificação não concluída, nunca como defeito do arquivo. A falha de um envio não interrompe os demais da rodada; o envio volta à fila quando vence a reserva do verificador.

Registrar um envio em conflito inspeciona e verifica de novo os bytes com o verificador configurado naquele momento. Com o verificador indisponível, nada é gravado e o envio continua em conflito.

## 3. Entrega de arquivos

`issue_link` gera um endereço `/api/documentos/arquivo/{versão}.{modo}.{expira}.{assinatura}` válido por 120 segundos. A assinatura HMAC inclui versão, empresa, sessão, modo e prazo; empresa e sessão não aparecem no endereço. Em cada acesso o servidor confere de novo sessão, empresa selecionada, direito de consulta na referência exata, versão disponível e hash do arquivo entregue. O arquivo entregue é a cópia segura, no caso de PDF, ou a própria imagem enviada; o original de um PDF não tem rota de entrega. Versão em PDF sem cópia (registrada antes da migração 0012) não recebe endereço: o servidor responde que o arquivo precisa ser enviado de novo. Qualquer falha responde 404 com a mesma mensagem, inclusive para identificador de outra empresa; endereço vencido responde 410.

Cabeçalhos de toda resposta de arquivo:

| Cabeçalho | Valor |
|---|---|
| `Content-Type` | Decidido pelo servidor a partir do formato verificado: `application/pdf`, `image/png` ou `image/jpeg` |
| `Content-Disposition` | `attachment` para download e para qualquer PDF (a cópia segura não tem prévia na página); `inline` somente na prévia de imagem. Nome em ASCII e em `filename*` UTF-8 |
| `X-Content-Type-Options` | `nosniff` |
| `Content-Security-Policy` | `sandbox; default-src 'none'` |
| `Cross-Origin-Resource-Policy` | `same-origin` |
| `Cache-Control` | `no-store` (definido para todas as respostas do servidor) |

Envios recusados, em quarentena, em conflito ou abandonados não têm versão; nenhum endereço os entrega. O identificador de envio só serve para transferir o conteúdo, nunca para ler.

## 4. Armazenamento e configuração

| Variável | Uso |
|---|---|
| `CANTEIRO_OBJECT_ROOT` | Caminho absoluto de diretório privado (0700) para arquivos. Subpastas `tmp`, `quarantine` e `objects` são criadas com 0700 e os arquivos com 0600. Sem a variável, a tela informa que envios e downloads estão suspensos |
| `CANTEIRO_DOCUMENT_SCAN` | `structural` (padrão) ou `unavailable`, que mantém tudo em quarentena para ensaio da falha do verificador |

API e `canteiro-jobs` precisam da mesma raiz. Cada leitura confere o SHA-256 do arquivo guardado; divergência é auditada e o arquivo não é entregue.

No banco (migrações 0007, 0009 e 0012): versões e assinaturas são permanentes; a versão ativa pertence ao próprio documento e tem o número registrado nele; envio aceito aponta para a versão criada a partir dele; envio de criação só produz a versão 1; título e categoria não mudam; a transferência dona do conteúdo, registrada no envio, não muda. Envios anteriores à migração 0009 usam o caminho antigo da quarentena, `quarantine/{empresa}/{envio}`. A migração 0012 acrescenta à versão o hash, o tamanho e a chave da cópia segura: os três juntos, só para PDF, com a chave derivada do hash e da empresa. Toda versão nova em PDF precisa ter cópia; a regra não é aplicada às versões já registradas (restrição `NOT VALID`).

## 5. Auditoria

Eventos gravados na cadeia da issue 9: envio iniciado, quarentena, conflito, recusa (com motivo), envio descartado, versão aceita (com o hash da cópia segura, quando houver), assinatura registrada, documento retirado, download e prévia (com o hash do arquivo entregue e o do original) e falha de integridade. Decisões tomadas pelo trabalho em segundo plano têm origem automática. O relatório `/historico` mostra esses eventos com rótulos em português.

## 6. Limites conhecidos

- O verificador estrutural e a cópia segura não substituem antivírus. A cópia ainda contém programas de fonte e imagens, que o leitor de PDF interpreta.
- A leitura do PDF original pela biblioteca não tem limite próprio de memória nem pode ser interrompida no meio; por isso ela roda só no processo isolado, que o servidor encerra no prazo e que o sistema limita em memória e processador. Um arquivo que esgota esses limites não afeta o servidor. Cada processo isolado pode usar até 1,5 GiB de espaço de endereçamento e até 4 correm ao mesmo tempo por processo do servidor; a máquina precisa ter memória para isso, ou um arquivo pesado pode atrasar outros envios do mesmo servidor.
- O isolamento descrito na seção 7 depende do sistema: o filtro de chamadas de sistema existe só em Linux x86_64 e aarch64; a troca de usuário e a rede própria só acontecem com o servidor como `root`. Em desenvolvimento sem `root` o filho roda com o usuário do servidor, contido pelo filtro de chamadas de sistema e pelos limites.
- Assinaturas digitais embutidas, anotações (inclusive aparência de campos preenchidos e carimbos), ligações, marcadores e conteúdo opcional não existem na cópia. Conteúdo opcional oculto no original passa a aparecer.
- Se a gravação no banco falhar depois da gravação do objeto e o envio for abandonado, o objeto fica sem referência; não é alcançável por endereço, mas ocupa espaço até uma limpeza futura. Se o banco ficar inacessível no momento de desfazer uma tentativa, o arquivo dela fica na quarentena sem referência pelo mesmo motivo.
- Não há correção de título ou categoria (decisão D5); o banco impede a alteração.
- A cópia recusa alguns PDFs legítimos por cautela (seção 7). A fidelidade visual da cópia com PDFs reais de cada gerador ainda precisa ser medida no piloto.
- Vínculo direto ao orçamento, à revisão e à aprovação chega com essas entidades nas próximas issues.

## 7. Cópia segura de PDF

Decisão [0007](decisoes/0007-copia-segura-pdf.md) (D9, pendente de confirmação do responsável pelo produto). O arquivo baixado nunca é o PDF enviado. O original é lido com um leitor completo (biblioteca `lopdf`, em Rust, versão fixada), que entende `/Length` indireto, fluxos de objetos, tabelas em fluxo e tabelas danificadas, e um PDF novo é escrito só com o que é preciso para exibir as páginas. Nada é procurado para ser retirado: o que não está na lista abaixo simplesmente não é copiado, e o que está só é copiado com o tipo de valor que a norma prevê para a chave.

### Processo isolado

A leitura, a cópia e a primeira verificação rodam no programa `canteiro-pdf-sandbox` (crate `crates/pdf`, em Rust), iniciado pelo servidor e pelo `canteiro-jobs` a cada PDF. O original entra pela entrada padrão; a resposta sai pela saída padrão num formato próprio com versão: `canteiro-pdf-sandbox 3 <versão do pacote> <identificador da compilação>`, a linha `isolamento <usuário> <rede> <inspecionável>` e então `copia <tamanho> <marcações> <assinaturas>` seguido dos bytes, ou `recusa <motivo>`. O identificador da compilação é um resumo do código do leitor, das regras de documentos e das dependências fixadas; resposta de outra versão ou compilação é falha do servidor, não do arquivo. O servidor confere tamanho e formato da resposta e lê no máximo 50 MiB mais o cabeçalho.

O servidor não confia na cópia devolvida. Antes de usá-la, um segundo processo isolado, novo e com os mesmos limites (o mesmo programa com o argumento `conferir`), lê só a cópia, sem a biblioteca de leitura, confere que ela está exatamente na forma canônica (leitor estrito de `crates/pdf/src/canonical.rs`) e que copiá-la de novo pela mesma lista de permissão e pela mesma tipagem dá os mesmos bytes (`canteiro_pdf::copy::conforms`), e responde `conforme <tamanho>` ou `recusa uninspectable`. Uma cópia com chave fora da lista, valor de tipo errado, nome fora dos conjuntos fechados ou qualquer byte fora da forma canônica é recusada. O primeiro processo, se comprometido pelo arquivo, não alcança o segundo, que só recebe a cópia. Até a rodada 5 essa conferência rodava no próprio servidor e montava a cópia inteira na memória dele, sem teto (cerca de 344 MiB para uma cópia de 2 MB com 1 milhão de valores, medido na rodada 6); agora o servidor guarda só os bytes do original, da cópia e da resposta (crescimento de cerca de 5 MiB na mesma medida). Depois disso a cópia passa pela verificação estrutural no servidor, com expansão limitada a 64 MiB.

| Limite do processo isolado | Valor |
|---|---|
| Usuário | Com o servidor como `root`: usuário e grupo de serviço `CANTEIRO_PDF_SANDBOX_USER` (`uid:gid` numéricos, padrão `65534:65534`, o `nobody`), sem grupos suplementares. Em homologação e produção o `nobody` é recusado: o usuário precisa ser dedicado ao leitor, porque outros serviços que rodam como `nobody` poderiam inspecionar o filho no intervalo descrito abaixo (rodada 7, m1). Sem `root`: o usuário do servidor |
| Rede | Com o servidor como `root`, quando o núcleo permite: espaço de rede próprio e vazio (`unshare(CLONE_NEWNET)`); em homologação e produção, sem rede própria o servidor não inicia. Sem `root`, a rede do servidor. Em qualquer caso o filtro abaixo impede criar soquetes |
| Chamadas de sistema | Filtro por lista de permissão (`seccomp`, crate `seccompiler` 0.5.0 fixada): leitura só da entrada padrão, escrita só na saída e no erro, gestão de memória, relógio, números aleatórios, `tgkill` só com `SIGABRT` para o próprio processo (para que `abort` e pilha esgotada apareçam como `SIGABRT`, distintos do filtro) e saída. Qualquer outra chamada, como abrir arquivo, criar soquete ou processo, encerra o filho com `SIGSYS`. Instalado depois de `PR_SET_NO_NEW_PRIVS` |
| Ambiente | Vazio (`env_clear`), diretório `/`, sem acesso ao banco, às chaves ou ao armazenamento. O filho fecha todos os descritores herdados além de entrada, saída e erro (erro descartado), de qualquer número (`close_range`, ou a lista de `/proc/self/fd` em núcleo antigo), e não continua se a lista conferida em `/proc/self/fd` mostrar outro. Não inspecionável por outros processos do mesmo usuário (`PR_SET_DUMPABLE` 0). Intervalo conhecido (rodada 7, m1): entre a execução do programa e o `PR_SET_DUMPABLE` 0, feito na primeira instrução do filho antes de ler a entrada, outro processo do mesmo usuário poderia se anexar; com programa sem permissão de leitura (0711) o núcleo já trata o processo como não inspecionável desde a execução, e o usuário dedicado tira do mesmo usuário qualquer outro processo |
| Memória | Espaço de endereçamento de 1,5 GiB pelo sistema (`RLIMIT_AS`). O próprio programa encerra com código 86, recusa do arquivo, ao passar de 768 MiB vivos ou quando a memória é negada perto do espaço de endereçamento imposto (o mapeado pelo alocador, `mallinfo2`, somado ao pedido e ao que já estava mapeado antes do filtro, passa de três quartos do limite). Encerra com código 88, falha do servidor, só quando o sistema nega memória com o mapeado bem abaixo desse limite (rodada 7, I2). Primeiro alvo do sistema se faltar memória na máquina (`oom_score_adj` 1000, gravado pelo processo pai antes da troca de usuário e da execução do programa e herdado por ele; o filho lê e informa o valor, e no modo estrito o servidor recusa o filho sem 1000, na inicialização e em cada execução, rodada 8, m1): o encerramento pelo sistema (`SIGKILL`) é falha do servidor e não conta contra o arquivo, então a preferência protege o banco e o servidor ao custo de adiar a inspeção |
| Processador | 20 segundos de CPU (`RLIMIT_CPU`) e 25 segundos de relógio por PDF, divididos entre os dois filhos: a conferência recebe o que a cópia deixou, e sem pelo menos 1 segundo de cada o prazo conta contra o arquivo (rodada 7, m8). No prazo, o servidor encerra o processo e espera o fim dele, sem esperar descendentes que segurem a saída |
| Arquivos e processos | Não cria arquivos (`RLIMIT_FSIZE` 0), não gera despejo de memória, não cria processos (`RLIMIT_NPROC` 0, aplicado já com o usuário de serviço), no máximo 16 descritores, morre junto com o processo pai |

Na inicialização, o servidor e o `canteiro-jobs` executam o leitor com uma sonda em cada modo (cópia e conferência) e conferem o isolamento relatado pelo próprio filho. Em qualquer ambiente o processo não inicia se o leitor não responder ou se o filho continuar inspecionável. Com `CANTEIRO_ENV` definido e diferente de `development` (homologação e produção), o processo também não inicia se: o programa puder ser alterado ou lido por quem não deveria (gravável pelo grupo ou por outros, legível pelo grupo ou por outros, ou seja, permissão diferente de 0711 ou mais restrita, ou, com o servidor sem `root`, de propriedade do próprio usuário do servidor; os diretórios acima dele não são conferidos), ou, com o servidor como `root`, o filho rodar como `nobody`, não rodar com outro usuário ou sem rede própria. Nesse modo estrito a rede própria também é conferida em cada execução: um filho que relate rede compartilhada é falha do servidor, sem resposta usada (rodada 7, m6). Com o programa 0711, o filho já nasce não inspecionável e não consegue mais gravar `/proc/self/oom_score_adj`; por isso o valor 1000 é gravado pelo pai antes da execução (rodada 8, m1), conferido no teste com usuário dedicado e programa 0711, e o modo estrito exige que o filho o informe. Em desenvolvimento o limite é registrado como aviso. O registro de inicialização diz qual conferência valeu; sem `CANTEIRO_ENV`, a API assume desenvolvimento e registra um aviso dizendo isso. O programa precisa estar num diretório que o usuário de serviço consiga atravessar.

O programa fica no diretório do executável do servidor (gerado por `cargo xtask build`) ou no caminho absoluto de `CANTEIRO_PDF_SANDBOX`; sem ele, o servidor não inicia. O código inseguro necessário para aplicar os limites está em `crates/pdf/src/sandbox.rs` e no alocador do programa, com a justificativa de cada bloco; o filtro é montado pela crate `seccompiler`, sem código inseguro próprio; o resto do projeto continua proibindo código inseguro.

| Copiado | Por quê |
|---|---|
| Catálogo com `/Type` e `/Pages`; árvore de páginas achatada num nó | Único caminho até as páginas. Nada mais do catálogo é necessário para exibi-las |
| Página: `/MediaBox`, `/CropBox`, `/Rotate`, `/Resources`, `/Contents`, `/Group` | Tamanho, recorte, rotação, recursos e desenho da página; `/Group` muda as cores com transparência. Atributos herdados da árvore são copiados para cada página |
| Recursos: `/Font`, `/XObject`, `/ExtGState`, `/ColorSpace`, `/Pattern`, `/Shading`, `/ProcSet` | Tudo o que os operadores de desenho referenciam por nome |
| Fontes (simples, Type 3, compostas e CID), descritores, programas de fonte, codificações, `/ToUnicode` | Desenho e cópia do texto |
| Imagens e formulários XObject, máscaras, grupos de transparência | Conteúdo visual. Sem `/OC` (conteúdo opcional), `/Ref` (outro arquivo), `/Metadata` e `/OPI` |
| Estados gráficos, espaços de cor, perfis ICC, padrões, sombreamentos e funções | Cores, transparência e preenchimentos, só com as chaves que a norma usa para desenhar |

Valores tipados: cada chave copiada tem um tipo esperado, e valor de outro tipo é descartado (com a chave). Exemplos: `/FontMatrix` só é copiada em fonte Type 3 e só como matriz de 6 números; `/Widths` só com números; `/BBox`, `/FontBBox` e `/MediaBox` só como retângulo de 4 números; `/Differences` só com inteiros e nomes; `/W` de fonte CID só com números e matrizes de números, como a norma prevê; nomes como `/BaseFont`, `/Subtype` e `/Filter` só como nomes; textos como `/FontFamily` só como cadeias de até 32.767 bytes, e `/Registry` e `/Ordering` só com caracteres imprimíveis. Nomes têm no máximo 127 bytes; subtipos de fonte e de programa de fonte, codificações base, modos de mistura, intenções de cor, espaços de cor por nome e nomes de função só são copiados dentro de conjuntos fechados. Assim, uma cadeia colocada em `/FontMatrix` (falha do pdf.js CVE-2024-4367, que executava código a partir desse valor) não chega à cópia.

Não copiado: anotações (ligações, comentários, carimbos e aparência de campos), `/AA`, `/OpenAction`, `/Names` (inclusive JavaScript e arquivos incorporados), `/AcroForm`, `/XFA`, `/Outlines`, `/Metadata` (XMP), `/Info`, `/StructTreeRoot`, `/OCProperties`, `/Properties`, XObject PostScript, mídia, 3D e assinaturas digitais.

Forma da cópia: cabeçalho `%PDF-1.7`, objetos numerados de 1 em diante, uma única tabela de referências clássica, `/Length` inteiro e direto, cadeias em hexadecimal, nenhum comentário além do cabeçalho e de `%%EOF`, nenhum fluxo de objetos nem tabela em fluxo. Copiar a cópia dá exatamente a mesma cópia.

Dados de fluxo:

| Situação | Resultado |
|---|---|
| Fluxo que não é imagem (conteúdo, fonte, função, perfil, CMap) | Decodificado (Flate, LZW, ASCIIHex, ASCII85, RunLength, com preditor), com limite total de 64 MiB expandidos, e gravado de novo com Flate |
| Imagem sem filtro, só com Flate ou com um único filtro de imagem (DCT, JPX, CCITTFax, JBIG2) | Copiada como está, com parâmetros de decodificação filtrados |
| Imagem só com outros filtros gerais | Decodificada e gravada de novo com Flate |
| Imagem com `ASCIIHexDecode` seguido de um filtro de imagem | Hexadecimal decodificado; filtro de imagem mantido com os mesmos bytes |
| Filtro geral junto com filtro de imagem, filtro de imagem em fluxo que não é imagem, dados externos (`/F`), filtro desconhecido ou dados que não decodificam | Recusado |
| Dados gravados que contêm por acaso uma palavra de estrutura (`obj`, `stream`, `trailer`...) ou um nome ativo | Gravados em hexadecimal (`/ASCIIHexDecode` antes dos demais filtros), para que nenhum leitor os confunda com estrutura |

O que passa para a cópia com os mesmos bytes (depois de decodificado e recompactado, sem interpretação do conteúdo):

| Conteúdo | Por que fica | Risco que permanece |
|---|---|---|
| Programas de fonte (TrueType, CFF, Type 1, OpenType) | O texto não se desenha sem eles; converter fontes exigiria reescrever o desenho | Falhas no interpretador de fontes do leitor |
| Imagens JPEG, JPEG 2000, CCITT e JBIG2 | São o próprio conteúdo da prancha ou foto; decodificar e regravar perderia qualidade e tamanho | Falhas nos decodificadores de imagem do leitor |
| Perfis de cor ICC | Mudam as cores impressas | Falhas no leitor de perfis |
| Funções (inclusive as de tipo 4, em linguagem PostScript restrita) | Sombreamentos e transferências de cor | Falhas no interpretador de funções |
| CMaps e `/ToUnicode` | Codificação e cópia do texto | Falhas no leitor de CMaps |
| Conteúdo das páginas | O desenho da página | Falhas no interpretador de operadores |

Esses dados são interpretados pelo leitor de quem baixa. A cópia elimina o conteúdo ativo previsto na norma (scripts, ações, anexos, formulários), não falhas de programa dos leitores; por isso a cópia não substitui antivírus nem atualização do leitor (seção 6).

Recusas próprias da cópia: proteção por senha (`/Encrypt`), arquivo que o leitor não abre, sem páginas, ciclo na árvore de páginas, mais de 10.000 páginas, mais de 40.000 fluxos copiados (4 por página no limite de páginas, o mesmo limite da verificação), mais de 400.000 objetos copiados, aninhamento acima de 32 níveis, orçamento de 40 milhões de passos esgotado e cópia maior que 50 MiB. O tamanho da cópia é contado enquanto ela é montada (inclusive o de valores repetidos por referência) e de novo durante a gravação, então uma cópia grande demais é recusada antes de ocupar memória; o custo em passos é proporcional ao tamanho dos valores copiados. O motivo mostrado é "estrutura ou compactação fora do padrão, danificada ou grande demais para ser verificada com segurança" (ou proteção por senha), com orientação de gerar o documento de novo pela opção de salvar como PDF do editor ou do navegador.

### Verificação estrutural da cópia

A cópia passa pela verificação estrutural das decisões D2 e 0005, como defesa em profundidade: se ela recusar a cópia, o arquivo é recusado. A verificação lê a sintaxe do PDF sem executar nada; comentários, cadeias e nomes são consumidos inteiros. Ela não prova que nenhum leitor enxergaria outra estrutura no arquivo (as rodadas 1 a 3 da revisão mostraram leitores com modos de recuperação que ela não acompanha); por isso a garantia principal é a cópia, e a verificação confere que a cópia tem a forma esperada. Do original, só cabeçalho e final (`%%EOF` sem dados depois) são conferidos por ela.

Estrutura exigida:

- Cada objeto `N G obj ... endobj` fica no nível superior do arquivo, fora de dicionário, matriz ou outro objeto.
- O dicionário de cada fluxo é o que fecha com `>>` logo antes de `stream`; o que ele declara decide a decodificação.
- `/Length` é inteiro direto. Os dados terminam exatamente nele; depois vem só um fim de linha e `endstream`.
- As palavras de estrutura (`N G obj`, `endobj`, `stream`, `endstream`, `xref` e `trailer`) só podem aparecer onde a leitura as reconheceu, nunca dentro de dados brutos de fluxo, de cadeia ou de comentário, nem nos dados decodificados de fluxo de objetos. Nos dados decodificados de outros fluxos (texto da página, fontes, imagens) elas não são procuradas: ali são texto ou binário, nunca estrutura, e uma página com o texto "trailer de obra" é aceita.
- Cada entrada de tabela de referências aponta exatamente para o início de um objeto reconhecido, com o mesmo número e geração. `startxref`, `/Prev` e `/XRefStm` apontam para uma tabela reconhecida. Mais de 256 tabelas são recusadas; a conferência usa conjuntos e tem custo linear.
- A leitura tem orçamento de 30 milhões de itens e consulta o pedido de cancelamento periodicamente.

Os nomes ativos da decisão D2 continuam procurados na cópia, nos objetos, nos fluxos decodificados e, os longos, nos bytes do arquivo inteiro. Na prática eles não aparecem, porque a lista de permissão não os copia; a busca fica como segunda barreira.

| Nomes | Motivo |
|---|---|
| `JavaScript`, `JS` | Código executável |
| `OpenAction`, `AA` | Ações automáticas ao abrir o arquivo, a página ou um campo |
| `Launch` | Abre programa ou arquivo externo |
| `EmbeddedFile`, `EmbeddedFiles`, `FileAttachment`, `EF` | Arquivo incorporado |
| `GoToE` | Salto para documento incorporado |
| `RichMedia`, `RichMediaExecute`, `Screen`, `Rendition`, `MediaClip`, `Movie`, `Sound` | Mídia incorporada e as ações que a reproduzem |
| `3D`, `3DD`, `U3D`, `PRC`, `OnInstantiate`, `GoTo3DView` | Modelo 3D, que pode trazer JavaScript próprio |
| `XFA`, `SubmitForm`, `ImportData` | Formulário XFA, envio e importação de dados de formulário |
| `Encrypt` | Proteção por senha (recusa própria) |

As chaves curtas (`JS`, `AA`, `EF`, `3D`, `3DD`, `U3D`, `PRC`) são procuradas só em texto de objetos e em fluxos de objetos decodificados; dados decodificados de outros fluxos (fontes, imagens, conteúdo) são tratados como binários e não disparam a busca por chaves curtas.

Consequência: PDFs com `/Length` indireto, fluxos de objetos e tabelas em fluxo (Apple, LibreOffice, cairo, Ghostscript) passam a ser aceitos, porque a cópia não os tem. Continuam recusados os arquivos que o leitor não abre, os protegidos por senha e os que excedem os limites. O impacto real e a fidelidade visual da cópia precisam ser medidos no piloto (pendência registrada na decisão 0007).
