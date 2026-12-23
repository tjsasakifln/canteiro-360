# Projetos, escopo, entregas e responsáveis

A página `/projetos` (issue 13) controla projetos antes e durante a obra. O projeto pode existir sem obra e sem contrato. Decisões pendentes de confirmação em [0010](decisoes/0010-projetos.md). OP23 é decisão do produto, não do SICOP.

## O que a página mostra

- Lista dos projetos que a pessoa consulta, com situação, disciplina, obra vinculada (quando ela também consulta a obra), pendências e próximo compromisso. Filtros por texto, situação e disciplina.
- Detalhe com cadastro, próximos compromissos (entregas e marcos com prazo, atrasos destacados), escopo vigente, revisão em preparação, revisões anteriores somente para consulta, partes interessadas, decisões e encerramento.
- Cada pessoa vê só os botões dos atos que tem no projeto. O servidor confere de novo empresa, vínculo, versão, estado e segregação em cada comando.

## Fluxo

1. O administrador da empresa, com verificação em duas etapas, cadastra o projeto (código, nome, disciplina, objetivo; obra, empreendimento, responsável e referência externa são opcionais). Depois concede em Permissões o acesso Consultar e os atos no projeto.
2. Quem tem **Gerir projeto** grava o rascunho do escopo: texto, fora do escopo, marcos e entregas. O rascunho pode ficar incompleto; o aviso lista o que falta.
3. Outra pessoa com **Aprovar alteração** aprova a revisão. Entrega sem responsável ou sem critério de aceite bloqueia a aprovação, com o código da entrega na mensagem. A partir da segunda revisão o motivo da alteração é obrigatório; a revisão anterior fica guardada como substituída, sem alteração.
4. Quem gere inicia a execução. Quem gere ou tem **Registrar execução** marca o andamento e registra a entrega.
5. Outra pessoa com **Dar aceite técnico** confere cada critério e aceita, ou devolve com motivo. O aceite referencia a revisão e o responsável e não gera medição, fatura nem transferência de direitos.
6. Quem gere encerra o projeto com tipo e motivo; as entregas pendentes ficam registradas como estavam.

## Proteções

- Banco: isolamento por empresa (RLS), autoria, revisão aprovada imutável, aprovação completa verificada no fim da transação, decisão de aceite só de inserção e única por entrega aceita, identidade do projeto e das revisões sem permissão de alteração para o servidor.
- Banco, desde a migração 0021 (revisão 013): revisão só nasce como rascunho; editores só são acrescentados e quem grava o rascunho ou suas linhas consta entre eles; a aprovação confere o vínculo usado (da pessoa, no projeto, com Aprovar alteração, vigente e na versão gravada) e recusa quem abriu ou editou o rascunho e quem está ligado a essas pessoas por delegação de Gerir projeto; quem registrou a entrega e quando não mudam; aceite e devolução só com a decisão da mesma pessoa sobre a mesma versão da entrega, e decisão sem a mudança de situação não fecha a transação; o vínculo do aceite é conferido como o da aprovação, com o impedimento por delegação; a revisão vigente do projeto é sempre a revisão aprovada.
- Listas de escolha restritas conforme a decisão 0010, P8, P12 e P14: quem só gere não recebe o diretório de e-mails da empresa nem os cadastros sem a capacidade de consulta.
- Projeto de outra empresa ou fora do acesso recebe a mesma resposta de inexistente (`404`).
- Toda mutação exige chave de operação; repetir a chave devolve o mesmo resultado sem gravar de novo. Versão antiga é recusada com orientação para atualizar.
- Auditoria na cadeia protegida da issue 9, com rótulos em português no histórico.
