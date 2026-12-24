# Decisão 0014: catálogos de custos e preços de referência

Data: 23/12/2026. Escopo: issue 16 (catálogos de custos e preços de referência). Situação: padrão conservador adotado na implementação, **aguardando confirmação do responsável pelo produto**. Qualquer mudança gera nova decisão e atualização dos testes.

Nenhuma regra desta etapa vem do SICOP nem de norma: a issue 16 se apoia em decisão técnica e comercial do PRD, da arquitetura e dos critérios de aceite. Bases públicas de referência podem ser cadastradas como fonte, mas o sistema não interpreta regra delas (desoneração, encargos, composição). Nada aqui cria obrigação de contratação pública para contrato privado. A migração é a `0026_cost_catalogs.sql`.

| ID | Decisão | Motivo |
|---|---|---|
| C1 | O catálogo pertence a uma empresa e só é lido dentro dela, com isolamento no banco. Não há catálogo compartilhado entre empresas nesta etapa. | Catálogos privados ou autorizados; empresa errada não vê nada |
| C2 | Três permissões por pessoa, no nível da empresa: Consultar catálogos, Preparar edições de catálogo e Revisar e disponibilizar edições. Só o administrador vigente concede e retira (o banco recusa qualquer outro autor); a tela exige verificação em duas etapas do administrador. O administrador consulta sem concessão, mas não prepara nem disponibiliza sem ela. As permissões de preparar e revisar caem ao suspender o vínculo e não voltam sozinhas na retomada, como as bancárias. | Associação à empresa não dá acesso automático; segregação entre quem prepara e quem disponibiliza |
| C3 | Edição é a unidade de consulta: catálogo, competência (mês de referência da fonte), UF, município opcional (código IBGE da tabela de referência) ou local como a fonte descreve, regime (desonerado, não desonerado, não se aplica) e revisão. A mesma combinação só tem uma revisão de cada número, garantido no banco. | Origem, mês e local sempre visíveis; duas edições escolhidas explicitamente |
| C4 | A edição só fica consultável ao ser disponibilizada inteira, a partir de uma importação pronta. Disponibilizada, não muda: preço, contagem e hash ficam congelados. Correção é nova revisão da mesma competência. | Registros definitivos preservados |
| C5 | Unidades por categoria: mão de obra e equipamento em h ou mês; transporte em t·km, m³·km, km ou un; material em qualquer unidade exceto h, mês, t·km e m³·km; serviço em qualquer unidade exceto t·km e m³·km. A mesma tabela está no domínio e no banco. | Unidade incompatível é rejeitada |
| C6 | Um código não muda de categoria entre edições do mesmo catálogo. Se muda de unidade em relação a qualquer edição já disponibilizada, a importação aponta o problema e a disponibilização é recusada até haver conversão registrada para aquele código e par de unidades. | Critério 3: unidade incompatível rejeitada ou com conversão registrada |
| C7 | Conversão: por código, com fator decimal exato ("quantas unidades anteriores cabem em 1 unidade nova") e justificativa de ao menos 10 caracteres. Imutável; uma por código e par de unidades. Quem registrou conversão usada pela edição não a disponibiliza. | Fator não muda depois de usado; segregação |
| C8 | Revisão sempre independente: quem disponibiliza não pode ter criado a edição, enviado o arquivo nem registrado conversão usada. Vale mesmo para quem tem as duas permissões. O revisor confirma o hash do conteúdo que viu; se o conteúdo mudou, a disponibilização é recusada. | Segregação; revisão do que foi realmente visto |
| C9 | Arquivo `C360-CATALOGO-1`: CSV em UTF-8 (BOM aceito), separador ponto e vírgula, aspas conforme RFC 4180, primeira linha exatamente `codigo;descricao;categoria;unidade;preco_unitario`. Até 4 MiB e 20.000 itens, conferido na hora. A pessoa escolhe a convenção numérica (brasileira `1.234,56` ou ponto decimal sem milhar); o sistema não adivinha. Preço vazio é item sem preço; zero e negativo são recusados; até 6 casas decimais. Código repetido no arquivo é problema nas duas linhas. | Validação de códigos e unidades; decimal exato |
| C10 | Importação falha (cabeçalho, codificação, tamanho, arquivo vazio) é registrada com zero linhas e o motivo; importação com problemas fica registrada com as linhas e os problemas, sem hash para revisão. Nenhuma das duas é consultável. O arquivo original é guardado como evidência, com SHA-256. Tentativas não são apagadas: descarte exige motivo e mantém o registro. Conferir de novo é descartar e conferir o mesmo arquivo guardado. | Critério 4: falha não deixa catálogo parcialmente utilizável |
| C11 | O banco recalcula contagens e o hash do conteúdo (SHA-256 das linhas canônicas ordenadas por código) ao concluir a conferência, e confere hash e contagem ao disponibilizar. | Conteúdo revisado é o conteúdo publicado, também contra SQL direto do papel de execução |
| C12 | Aviso de desatualizada: a edição mostra sempre "Preço de referência de MM/AAAA". Passa a avisar quando há edição mais recente disponibilizada da mesma série (catálogo, UF, município, local e regime) ou quando passou do prazo do catálogo (padrão 6 meses, de 1 a 60), contado no mês corrente de São Paulo. O aviso não impede consulta nem comparação. | Critério 1 e experiência exigida: avisar sem impedir uso histórico legítimo |
| C13 | Retirada de novas escolhas: uma vez, com motivo de ao menos 10 caracteres, por quem revisa; a edição continua consultável com os mesmos preços. Nada é excluído. | Preservar o histórico |
| C14 | Licença: base própria, referência pública ou licença de terceiro. Licença de terceiro exige titular e referência. Licença vencida impede disponibilizar nova edição, mas não impede consultar edições já disponibilizadas. | Licença de uso registrada sem bloquear o histórico |

Também decidido:
- Quem só consulta não vê importações em preparação, nem autores, nem arquivos; vê edições disponibilizadas e retiradas.
- Nenhuma pendência na caixa da issue 15 é criada nesta etapa: a revisão é procurada na própria tela.
- Planilha XLSX fica para a issue 19 (importação e exportação). O uso dos preços em orçamento fica para as issues 18 e 24; nenhum contrato ou orçamento existente é atualizado por esta etapa.

Regras que só a aplicação confere (o banco não repete): verificação em duas etapas do administrador ao conceder; leitura e interpretação do arquivo (convenção numérica, aspas, cabeçalho); textos das mensagens por linha (o banco limita só o tamanho, R2); ambiguidade e grupos de milhar do fator de conversão escrito pela pessoa; a orientação do conflito de unidade em importação pronta (R5; o banco recusa a disponibilização de qualquer forma).

## Correção da revisão independente (24/12/2026)

A revisão independente do commit `da35d51` apontou 2 bloqueantes, 5 importantes e 8 menores. Correções na migração `0029_catalog_review.sql` e na aplicação; as decisões novas abaixo também aguardam confirmação.

| ID | Decisão | Origem |
|---|---|---|
| R1 | "Conferir de novo" cria importação que guarda a importação de origem e herda quem enviou o arquivo. Não disponibiliza a edição quem enviou o arquivo da importação, nem quem criou ou enviou qualquer importação da mesma edição com o mesmo arquivo (mesmo SHA-256). Vale na aplicação e no gatilho do banco, também para importação criada por SQL direto sem declarar a origem. | B1 |
| R2 | Código repetido no arquivo: a mensagem diz quantas vezes ele aparece e cita as 3 primeiras linhas ("linhas 2, 3, 4 e outras 19.997"). Cada mensagem tem até 300 caracteres e cada linha até 2.000 na aplicação; o banco recusa mensagem vazia, acima de 500 caracteres ou linha acima de 4.000. A célula aparece entre aspas simples, cortada em 60 caracteres. | B2, M4 |
| R3 | A edição disponibilizada exige, ao fim da transação, a importação marcada disponibilizada (restrição adiada); importação usada por edição disponibilizada não é descartada. A regra de mudança de unidade e categoria parte das edições disponibilizadas, não da situação da importação. | I1 |
| R4 | Ao disponibilizar, a edição guarda a origem e a licença vigentes no catálogo. Alterar o catálogo depois não muda a origem mostrada nas edições já disponibilizadas. O prazo do aviso de desatualizada é política do catálogo e vale para todas as edições, com antes e depois na auditoria. A auditoria da alteração do catálogo registra antes e depois de todos os campos. As edições disponibilizadas antes da 0029 receberam a origem do catálogo no momento da migração (a anterior não estava registrada). A tela da edição mostra a licença guardada ao disponibilizar ("Licença registrada ao disponibilizar"); o aviso de licença vencida ou a vencer continua sobre a licença atual do catálogo, porque é ela que rege as próximas disponibilizações (revisão 018 da correção 016, M2). | I2 |
| R5 | Importação pronta que passou a conflitar com edição disponibilizada depois (outra edição do mesmo catálogo) não oferece disponibilizar: a tela e a recusa citam os códigos e orientam registrar a conversão e conferir o mesmo arquivo de novo, ou descartar e reenviar se a categoria mudou. "Conferir de novo" passa a valer também para importação pronta nesse caso. | I4 |
| R6 | A série do aviso de desatualizada inclui o local, como em C12. | M1 |
| R7 | Competência posterior ao mês corrente de São Paulo é recusada, na aplicação e no banco. | M2 |
| R8 | Conversão de preço para comparação arredondada a 6 casas, empate afastando de zero (regra em `docs/regras/calculos.md`, 3.0); a tela avisa o arredondamento. | M6 |
| R9 | Quem alterou o catálogo (por exemplo, estendeu a licença) depois da criação da edição não a disponibiliza, mesmo que outra pessoa altere o catálogo depois. Cada alteração do catálogo fica registrada com autor e momento da própria transação, que o papel de execução não escolhe (registro de alterações e gatilho da migração 0032); a aplicação e o banco leem esse registro, não o último autor. Alterações anteriores à 0032 entraram no registro só como a última conhecida de cada catálogo. | M8; revisão 018 da correção 016, M3 |

Leitura por quem só consulta (M3): no banco, importações e arquivos ficam só para quem prepara ou revisa, e linhas só são lidas por quem só consulta quando pertencem a edição disponibilizada. **Exceção mantida por decisão:** os dados de identificação da edição em preparação (competência, local, regime, revisão) continuam visíveis a quem consulta, para que saiba que há edição a caminho; nenhum preço, arquivo, autor ou problema de linha é exposto.

Delegação: as permissões de catálogo existem só por concessão direta do administrador (`organization_capabilities`, com gatilho que recusa outro autor). Nenhuma delegação de acesso por escopo (issue 8) concede `catalog_review` ou `catalog_manage`, porque `actor_has` lê só as concessões diretas.

Mensagens técnicas (M5): a tela não mostra mais o hash como informação principal; as identificações SHA-256 ficam num detalhe recolhido e o histórico usa "Identificação do conteúdo revisado (SHA-256)". Na convenção com ponto decimal, o preço mal escrito recebe orientação com exemplo, sem o termo "canônico".

## Pendências para o responsável pelo produto

- Confirmar a tabela de unidades por categoria (C5) e se transporte aceita `un`.
- Confirmar o prazo padrão de desatualização (C12) e a contagem pelo mês de São Paulo.
- Decidir se haverá catálogo compartilhado entre empresas ou fornecido pelo produto (C1).
- Confirmar que o administrador consulta sem concessão, mas não prepara nem disponibiliza (C2).
- Decidir se a revisão deve gerar pendência na caixa para quem revisa.
- Confirmar R1 a R9, em especial R9 (qualquer alteração do catálogo depois da criação da edição impede quem alterou de disponibilizar) e a exceção de leitura da edição em preparação.
