# Decisão 0004: correções da revisão adversarial da issue 9

Data: 15/12/2026. Escopo: issue 9 (REL02, BR09, BR18 e UX04), após a [revisão adversarial](../validacao/ISSUE-009.md#correções-pós-revisão).

Estas decisões são do produto. Nenhuma é atribuída ao SICOP. Em cada ponto que pedia escolha, foi adotada a opção mais restritiva, sem afrouxar requisito.

## Nome da empresa só muda pela edição protegida

O comando de renomear da gestão de organizações foi retirado do contrato. A única forma de mudar o nome é a edição protegida do histórico, que exige reserva da própria pessoa, motivo de 3 a 500 caracteres e versão do cadastro conferida no servidor, e devolve a versão salva para comparação quando a versão é antiga. Um cliente que ainda envie `rename` recebe recusa de entrada inválida e nada é gravado.

Alternativa descartada: manter o comando exigindo reserva e motivo. Seriam dois caminhos para o mesmo ato, com risco de divergência futura.

## Versão própria do cadastro

O cadastro da empresa (nome) tem versão própria, separada da versão geral da empresa. A versão geral continua avançando a cada ato de equipe, convite, pedido de acesso e permissão, e continua protegendo esses atos. A edição protegida compara somente a versão do cadastro. Assim, uma pessoa de fora com o código de acesso, ou um convite emitido no meio da edição, não provoca conflito falso. Empresas existentes recebem como versão do cadastro 1 mais o número de alterações de nome já auditadas (migração 0008).

## Autor da versão e titular da edição só para quem vê o histórico completo

"Salva por", o horário da versão e o e-mail de quem detém a edição são enviados somente a administradores com verificação em duas etapas, os mesmos que veem o histórico completo (decisão 0002). Os demais membros veem o nome e a versão do cadastro. O autor da versão vigente é sempre o ato que a produziu (criação ou alteração do nome), nunca um pedido de acesso ou outro ato de equipe.

## Conferência do encadeamento sob demanda

A conferência completa da cadeia deixou de rodar a cada leitura e dentro dos comandos. Ela roda quando o administrador pede, em leitura própria, com cota de 6 conferências por minuto por sessão. Os comandos não percorrem a cadeia enquanto mantêm bloqueados a empresa e a cabeça da auditoria. A gravação continua conferindo o encadeamento registro a registro.

## Chave de operação na criação de empresa

A criação de empresa aceita a chave de operação. O identificador da nova empresa é derivado da pessoa e da chave, por resumo criptográfico, e marcado como versão própria de identificador, sem colisão com os identificadores aleatórios. A repetição com a mesma chave encontra a mesma empresa e devolve o resultado guardado, sem repetir o código de acesso; duas abas simultâneas com a mesma chave produzem uma única empresa; a mesma chave com outro nome é conflito; outra pessoa com a mesma chave cria a própria empresa. A tela **Empresas** envia a chave na criação e a reutiliza enquanto o nome enviado for idêntico.

Os comandos que não têm proteção de repetição (seleção, encerramento da seleção, pedido de acesso, prévia e aceite de convite) recusam a chave com entrada inválida, em vez de ignorá-la em silêncio. O pedido de acesso e o aceite de convite continuam de efeito único pela unicidade do pedido pendente e pelo uso único do convite.

## Repetição revalida o mesmo direito do ato

A repetição de um ato de alçada que não é de administrador revalida o direito exigido pelo ato original: propor ou revisar exige o ato de proposição no valor pedido; delegar exige o vínculo de origem vigente da própria pessoa; revogar uma delegação exige continuar titular do vínculo de origem; decidir exige consulta à referência e o vínculo de decisão vigente para o ato do pedido. Consulta à referência, sozinha, não basta.

## Encerrar edição sem reserva vigente

Encerrar a edição com uma reserva que já tinha vencido ou sido retomada informa isso, em vez de dizer que a edição foi encerrada. A reserva atual, se houver, é mantida.
