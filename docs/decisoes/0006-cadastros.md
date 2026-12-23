# Decisão 0006: clientes, fornecedores e profissionais

Data: 16/12/2026. Escopo: issue 11 (OP01, BR01 e BR02). Situação: padrão conservador adotado na implementação, **aguardando confirmação do responsável pelo produto**. Qualquer mudança gera nova decisão e atualização dos testes, sem edição silenciosa.

Estas decisões são do produto. OP01 vem da [fonte SICOP](https://www.sicop.sc.gov.br/download/sicop/Pacote_de_alteracao_Sicop_2019_04_Cadastro_De_Novos_Contratados_e_Profissionais.pdf) (SIC-036, pp.1-3) apenas quanto a consultar o identificador antes de cadastrar contratado ou profissional; a deduplicação por empresa e o sigilo entre empresas são adaptação do Canteiro 360. BR01 segue o formato do CNPJ alfanumérico publicado pela Receita Federal (IN RFB 2.229/2024).

## D1. Permissões de cadastro por pessoa na empresa

Cadastro pertence à empresa, não a uma obra. Cinco permissões concedidas por pessoa, com motivo, por administrador com verificação em duas etapas: **Consultar cadastros**, **Cadastrar e alterar**, **Ver CPF completo**, **Consultar contas bancárias** e **Alterar contas bancárias** (esta inclui consultar).

- Administrador consulta os cadastros; com verificação em duas etapas também cadastra e altera.
- **Ver CPF completo e as duas permissões bancárias nunca são implícitas, nem para administrador.** O administrador pode concedê-las a si mesmo; a concessão fica no histórico.
- Alterar conta bancária exige também a permissão de consultar cadastros e verificação em duas etapas na sessão.
- Membro sem permissão não lista cadastros. Fornecedor e cliente com acesso a uma obra não veem o cadastro da empresa.
- (Revisão da issue 11, ajustada na revisão da correção) Vínculo encerrado ou vencido que é retomado, por convite aceito ou por pedido de acesso aprovado, não traz de volta Cadastrar e alterar, Ver CPF completo nem as permissões bancárias: elas são retiradas na retomada, com motivo e auditoria, e voltam só por nova concessão. Cadastrar e alterar entra na regra porque libera a conferência de CPF (D5). Consultar cadastros continua registrada, porque não expõe dado sensível além do que o papel já mostra.
- (Revisão da issue 11) Cada concessão e retirada fica num histórico permanente com motivo e autor; reconceder não apaga a retirada anterior. O histórico é gravado só pela própria concessão (revisão da correção); concessões anteriores ao histórico entram com a situação em que estavam, como primeira linha conhecida.

## D2. Documento obrigatório e permanente

CPF para pessoa física e CNPJ para empresa. Estrangeiro sem documento brasileiro fica fora desta etapa. Documento e tipo não mudam depois de gravados: digitação errada se corrige inativando e cadastrando de novo.

## D3. Sequências e colisões

Recusar CNPJ com 14 zeros e CPF com 11 dígitos iguais. Nenhuma letra além de A a Z é restringida. O dígito verificador é módulo 11; com letras, uma troca cuja diferença de valor é múltipla de 11 (por exemplo B por 7) passa na conferência. É propriedade do algoritmo oficial, documentada em teste; a conferência humana do documento continua necessária.

## D4. Contas bancárias

- Titular é sempre a própria parte, com o mesmo documento (conferido também no banco). Conta de terceiro não é aceita nesta etapa.
- Cada alteração cria revisão permanente com motivo; a revisão vigente avança uma por vez e conflita se outra pessoa alterou antes. Comprovantes futuros referenciam (conta, revisão) e não mudam.
- O número da conta é cifrado com uma chave própria dos dados de cadastro, separada da chave de autenticação (revisão da issue 11), e um contexto próprio por empresa, conta, revisão e chave. O identificador da chave fica gravado junto do texto cifrado; a troca usa nova chave para as revisões novas e mantém a anterior configurada para abrir as antigas, que são permanentes e não são recifradas. Decisão da revisão da correção: não recifrar. Recifrar reescreveria um registro definitivo e não protege cópias de segurança já feitas; a saída para chave vazada é trocar a chave e registrar de novo as contas afetadas (nova revisão, com motivo). Uma consulta administrativa conta as revisões por identificador de chave, para saber quando a anterior pode sair da configuração. Revisão que não abre aparece mascarada com aviso na própria linha, sem impedir o restante do cadastro. A auditoria geral e o resultado guardado da operação levam só a máscara (`****1234`); o hash da operação usa um código protegido do número, nunca o número.
- Antes e depois completos ficam nas revisões, legíveis só por quem tem a permissão bancária. O banco recusa leitura e gravação de contas sem a permissão vigente, mesmo que a aplicação erre.
- Administradores e quem altera contas recebem aviso a cada alteração. A separação entre quem altera conta e quem autoriza pagamento fica para a etapa de pagamentos.
- Chave PIX não entra nesta etapa.

## D5. Dados pessoais

CPF aparece mascarado (`***.982.247-**`) na lista, no detalhe, na exportação e na auditoria geral, salvo para quem tem Ver CPF completo.

Revisão da issue 11: a máscara mostra 6 das 11 posições e os 2 dígitos verificadores decorrem das 9 primeiras, então conhecer o início do CPF permite deduzir o restante. Por isso:

- sem Ver CPF completo, a busca por documento encontra só CNPJ; o CPF não é pesquisável, nem pelo início nem completo (o administrador também não, salvo concessão);
- a conferência de um CPF antes de cadastrar (cliente, fornecedor ou profissional), a inclusão de pessoa física ou de profissional com CPF e a importação com pessoa física ficam restritas a quem tem Cadastrar e alterar, com cota de 30 conferências por hora por pessoa na empresa para quem não tem Ver CPF completo. Cada CPF conferido conta uma vez na cota, inclusive cada linha de pessoa física da importação. A conferência sem inclusão (consulta prévia, prévia de importação, linha de importação recusada, inclusão ou alteração recusada) fica na auditoria em `party_cpf_checked`, com o CPF mascarado, a origem e o resultado; a inclusão e a alteração feitas ficam no próprio registro de criação ou de alteração, com o CPF mascarado. A inclusão recusada porque o CPF já existe fica com origem "Inclusão recusada", e a alteração de profissional recusada porque o CPF ou o registro é de outro profissional, com "Alteração recusada"; as duas consomem a cota, embora o ato seja desfeito. (Rodada 3 da revisão) Quem tem Ver CPF completo já vê os CPFs da empresa e os busca pelo início: a cota não limita nenhuma revelação para essa pessoa e não é cobrada dela; as conferências continuam registradas. (Revisão 011-fix3, M-1) Sem a cota, o registro por CPF deixaria a auditoria permanente crescer sem teto (até 500 linhas por prévia e 120 prévias por minuto por sessão). Para quem é isento, a prévia e a confirmação de importação geram um único `party_cpf_checked` por operação, com a origem, a quantidade de CPFs conferidos, quantos já estavam cadastrados e os números das linhas já cadastradas; quem consultou e quando ficam no próprio evento, e o CPF não entra (a pessoa já o vê no cadastro). Consulta, inclusão e alteração continuam com um registro por ato. Quem paga a cota mantém um registro por CPF, mascarado, limitado a 30 por hora. Operação que passa da cota é recusada inteira, sem consultar nada. Quem cadastra continua podendo confirmar se um CPF que já conhece existe na empresa, dentro da cota e com registro; esse é o uso operacional aceito;
- (revisão da correção) sem Ver CPF completo, a prévia de importação não diz se o CPF de uma linha de pessoa física já está cadastrado: a linha informa que o CPF é conferido na confirmação. Sem isso, colar centenas de CPFs com o mesmo miolo da máscara revelaria o número completo em poucas prévias. Na confirmação, o CPF já cadastrado recusa só a sua linha. Com Ver CPF completo, a prévia mostra as linhas já cadastradas, sem cobrança (rodada 3). Consequência: quem não tem Ver CPF completo e importa mais de 30 pessoas físicas por hora precisa dividir o texto; a recusa diz quantas conferências a operação pede e quantas restam;
- o termo de busca não vai no endereço da página nem da chamada; vai em cabeçalho próprio;
- abrir os números completos das contas de um cadastro gera registro na auditoria (quem, qual cadastro, quantas revisões), sem os números. Nome, e-mail e telefone de contatos são visíveis a quem consulta cadastros, por uso operacional. Alterações de contato e endereço aparecem na auditoria geral só como "alterado", sem o conteúdo.

## D6. Importação simples

Texto colado com até 500 linhas e 256 KiB, prévia obrigatória sem efeito sobre os cadastros e confirmação com o código da prévia. O código é emitido pelo servidor, protegido pela chave do servidor e ligado à empresa, à pessoa e ao texto (revisão da issue 11): o navegador não o produz sem pedir a prévia, e a confirmação ainda refaz a análise. A prévia de pessoa física segue D5: sem Ver CPF completo, não confere CPF; com a permissão, confere e registra cada CPF. A confirmação confere e registra cada CPF, com a cota cobrada por linha de pessoa física. A importação só cria cadastros novos: linha de documento existente e linha que passou a existir entre a prévia e a confirmação são relatadas e não alteram nada; linha de pessoa física cujo CPF já existe é recusada na confirmação, com o número da linha na mensagem. Não importa contas bancárias nem contatos.

## D7. Inativação

Cadastro, contato, conta, profissional e designação não são excluídos (o banco recusa). Inativar exige motivo; o inativo some da lista padrão, aparece com o filtro e não recebe contato nem conta nova; reativar exige motivo.

## D8. Profissionais e designação

Profissional não é usuário: não tem vínculo com conta de acesso. Exige CPF ou conselho, registro e UF, para deduplicar na empresa. A designação vale para obra ou contrato (referências de acesso da issue 8), com função e período; responsável técnico exige registro. Designar não cria vínculo, concessão nem acesso. Designa quem cadastra e consulta a obra, ou administrador com verificação em duas etapas. ART/RRT e alertas ficam para a issue 14.

## Revisão 012, N-2

O registro agregado de "CPF conferido" (prévia e confirmação de importação de quem é isento da cota) passa a levar o resumo da prévia (`resumo_da_previa`), o mesmo valor que a confirmação exige. Ele liga a prévia à confirmação do mesmo texto. O texto importado e os CPFs não são guardados; por isso, depois, não se reconstitui a que CPFs correspondem os números de linha já cadastrados, só que foram o mesmo texto conferido na prévia e confirmado.
