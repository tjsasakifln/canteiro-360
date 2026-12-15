# Decisão 0002: auditoria, concorrência e repetição de operações

Data: 14/12/2026. Escopo: issue 9 (REL02, BR09, BR18 e UX04). Complementada pela [decisão 0004](0004-correcoes-revisao-issue-009.md) após a revisão adversarial, que restringe o autor da versão e a conferência do encadeamento e trata a chave na criação de empresa.

Estas decisões são do produto. Não são atribuídas ao SICOP. REL02 vem da [fonte adaptada](https://www.sicop.sc.gov.br/download/sicop/AT-SICOP-ModuloMedicao.2010.0002.pdf) (SIC-003, p.47 impressa, PDF p.48) apenas quanto à ordem cronológica dos eventos e à geração do relatório.

## Auditoria única por empresa, com encadeamento

Todos os atos de empresa passam a gravar em `canteiro.audit_events`, com sequência sem lacunas por empresa e resumo encadeado do registro anterior. A ordem do relatório é a sequência de gravação, que coincide com a data de registro. Quando o fato ocorreu antes do registro, as duas datas aparecem e a inclusão tardia é sinalizada; o banco recusa data de fato no futuro.

O histórico de empresa das issues 7 e 8 (`organization_audit`) foi copiado na migração, preservando data, autor e detalhe original, e a tabela anterior ficou somente para leitura. A auditoria de identidade da issue 6 e a fila de e-mails de autenticação continuam separadas, porque não pertencem a uma empresa e a fila contém códigos de uso único.

Consequência: as gravações auditadas de uma empresa são serializadas pelo bloqueio da cabeça do encadeamento. A vazão por empresa deve ser medida antes da operação comercial.

## Relatório autorizado

Administrador com verificação em duas etapas vê todos os eventos da empresa, o estado do encadeamento e as comunicações. As demais pessoas veem apenas eventos ligados às obras, contratos e orçamentos que podem consultar no momento da leitura. Eventos sem referência de obra, como mudanças de equipe, ficam restritos ao administrador. A exportação usa a mesma regra e também é auditada.

## Chave de operação

- A chave é um identificador UUID enviado no cabeçalho `Idempotency-Key`. Sem cabeçalho, o comando segue sem proteção de repetição, para não quebrar clientes existentes.
- O escopo da chave é empresa e tipo de ato. O resumo da entrada inclui o ato, a empresa, a pessoa e a entrada em forma canônica. Outra pessoa com a mesma chave e o mesmo conteúdo recebe conflito, nunca o resultado de outra pessoa.
- A repetição revalida o acesso atual antes de responder. Pessoa removida, sem o papel exigido ou de outra empresa é recusada como em um comando novo.
- O resultado guardado fica disponível por 30 dias. Depois disso, a chave e o resumo continuam gravados e impedem novo efeito; a resposta informa a data de conclusão. Códigos de uso único nunca são guardados no resultado.

## Edição protegida

A reserva de edição dura 5 minutos e é renovada a cada 2 minutos pela página aberta. É exclusiva: outra pessoa vê quem edita e até quando, mas não salva. A reserva termina por prazo, por encerramento da sessão do titular, ao salvar ou ao encerrar sem salvar. A mesma pessoa retoma em outra sessão. A versão do registro continua decidindo: um rascunho de versão antiga é recusado com a versão salva, autor e horário, para comparação campo a campo. O motivo é obrigatório na alteração protegida do nome da empresa.

A reserva não é registrada na auditoria, porque não altera dados de negócio.

## Saída transacional e consumidor

Avisos à equipe são gravados na mesma transação do ato, deduplicados pelo evento de auditoria. O consumidor reserva cada mensagem com prazo, processa no contexto da empresa da mensagem e confirma somente com a reserva vigente. A entrega usa a identificação da mensagem como chave única no destino, então uma queda entre entregar e confirmar não duplica o aviso. Falhas temporárias aguardam 30 s, 60 s, 120 s, até 1 hora; após 5 tentativas, a comunicação fica como não entregue e a falha é auditada separadamente do fato, com origem automática. O administrador pode recolocar na fila com a versão atual da mensagem.

Avisos para quem deixou a empresa não são entregues e ficam como não entregues por falta de vínculo.

## Alternativas descartadas

- Hash da entrada sem a pessoa: permitiria a outra pessoa consultar o resultado de uma operação alheia ao reutilizar a chave.
- Bloqueio pessimista sem prazo: uma aba esquecida impediria a edição de toda a equipe.
- Reprocessar a fila sem chave no destino: uma queda entre entrega e confirmação geraria aviso duplicado.
