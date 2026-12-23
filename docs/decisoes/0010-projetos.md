# Decisão 0010: projetos, escopo, entregas e responsáveis

Data: 23/12/2026. Escopo: issue 13 (OP23). Situação: padrão conservador adotado na implementação, **aguardando confirmação do responsável pelo produto**. Qualquer mudança gera nova decisão e atualização dos testes.

OP23 é uma decisão do produto: os manuais públicos do SICOP não especificam o módulo de gestão de projetos. Nenhuma regra abaixo é atribuída ao legado.

| ID | Decisão | Motivo |
|---|---|---|
| P1 | Cada projeto tem referência de acesso própria (`project`), sem obra mãe e sem herança: acesso à obra vinculada não libera o projeto, nem o contrário. A referência só nasce junto com o cadastro do projeto, na página de projetos; Permissões não cria projeto solto. | Projeto pode existir antes da obra; mesma regra de não herança da issue 8 |
| P2 | Novo ato **Gerir projeto** (`manage_project`), só para os papéis gestor e responsável técnico e só em projeto. Atos reaproveitados: Consultar, Aprovar alteração (aprova o escopo), Dar aceite técnico (aceita entrega) e Registrar execução (andamento da entrega). | Não dar a atos existentes um sentido diferente |
| P3 | Criar projeto é ato do administrador com verificação em duas etapas, como criar referência de acesso. Criar não dá direito técnico automático; a tela orienta a conceder os atos em Permissões. Alternativa em aberto: permitir criar a quem gere a obra vinculada. | Cria referência de acesso da empresa |
| P4 | Aprovar escopo usa a alçada Aprovar alteração do projeto com impacto financeiro zero (uma aprovação) e segregação obrigatória: quem editou o rascunho, ou delegou acesso a quem editou, não aprova, mesmo que tenha vínculo de aprovador. | Segregação de funções sem inventar valor |
| P5 | Aceite: quem registrou a entrega, ou o membro responsável por ela, não decide o aceite, nem por delegação. Aceitar exige todos os critérios da revisão vigente conferidos; devolver exige motivo com ao menos 5 caracteres. | Conferente diferente do executor |
| P6 | Entrega entregue ou aceita não muda nem sai em revisão posterior; entrega retirada fica cancelada e o código não volta. Mudança depois do aceite vira entrega nova. | Preservar registros definitivos |
| P7 | Estados: em elaboração, em execução, encerrado. Iniciar execução exige escopo aprovado. Encerrar exige verificação em duas etapas, tipo (concluído ou cancelado) e motivo; entregas pendentes ficam registradas como estavam, sem aceite automático. Encerrado não reabre nesta etapa. | Estado final sem efeito escondido |
| P8 | Responsável do projeto e de cada entrega: um membro da empresa ou um profissional ativo dos cadastros. Profissional sem conta não ganha acesso. | Critério da issue 11 |
| P9 | Partes interessadas não são usuários e não recebem acesso; vínculo opcional a cliente ou fornecedor ativo dos cadastros. | Separar contato de permissão |
| P10 | Vínculo com contrato reservado (coluna sempre nula) até existirem contratos; registrar o cenário composto na issue 70. | Contratos são etapa posterior |
| P11 | Sem valores monetários em projeto e entrega. Aceite não gera medição, fatura, transferência de direitos, aviso nem pedido de alçada. | Separação entre execução, medição e pagamento |
| P12 | Nome do projeto é o da referência de acesso e não muda; código único na empresa e fixo. Datas exibidas no fuso de São Paulo. Quem gere ou aprova vê o e-mail de quem editou e aprovou; o histórico mostra os mesmos dados conforme o acesso de quem lê. | Uma só identidade; rastreabilidade |
