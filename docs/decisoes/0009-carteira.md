# Decisão 0009: carteira de empreendimentos, obras e ativos

Data: 23/12/2026. Escopo: issue 12 (OP02 e ORC04). Situação: padrão conservador adotado na implementação, **aguardando confirmação do responsável pelo produto**. Qualquer mudança gera nova decisão e atualização dos testes.

OP02 e ORC04 vêm do SICOP apenas quanto a ligar a obra a um bem ou via com localização geográfica e a distinguir edificação de obra rodoviária com municípios e rodovias. As escolhas abaixo são do Canteiro 360.

| ID | Decisão | Motivo |
|---|---|---|
| D1 | Novo ato **Editar cadastro da obra** (`edit_work`), concedido só ao papel gestor e só em referência de obra. O administrador com verificação em duas etapas também edita. | Separar consulta de alteração do cadastro; contrato e orçamento não têm cadastro de carteira |
| D2 | Criar obra, empreendimento, ativo e centro de custo, vincular ou desvincular ativo e trocar empreendimento ou centro de custo de uma obra são atos do administrador com verificação em duas etapas. | Dados da empresa que afetam várias obras e o cliente |
| D3 | Quem não administra vê só título de empreendimento e nome e tipo de ativo ligados às obras que consulta; centros de custo, partes e demais listas só para o administrador. | Não revelar clientes, titulares e localização de bens fora do acesso |
| D4 | Obra sem acesso ou de outra empresa recebe `404` igual ao de obra inexistente. | Não confirmar a existência por identificador |
| D5 | Coordenada ausente nunca é estimada; município vem da tabela oficial carregada pelo operador. Sem dígito verificador do código IBGE: vale a existência na tabela. | Critério da issue; o código oficial não tem verificador |
| D6 | Em desenvolvimento e teste, sete municípios fictícios marcados; em outros ambientes a tabela começa vazia e é carregada com `canteiro-db load-municipalities`. O acesso ao servidor do IBGE estava bloqueado no ambiente de implementação; a carga real fica pendente do operador. | Não inventar dados oficiais nem embuti-los sem conferência |
| D7 | Rateio pendente: obra linear sem rateio, ou rateio gravado para dimensão diferente da atual. Obra de outra natureza sem rateio não fica pendente. | ORC04 exige municípios para obra rodoviária |
| D8 | Nome da obra é o da referência de permissões e não muda pela carteira. Obras criadas antes da issue 12 aparecem como "Cadastro incompleto", sem preenchimento automático. | Uma só identidade da obra; não inventar natureza |
| D9 | Sem arquivamento nesta etapa; vínculos e identificações se encerram com motivo e não reabrem. | Preservar registros definitivos |
| D10 | Dimensão sem conversão entre unidades; totais por unidade nunca são somados. | Evitar soma sem sentido |
