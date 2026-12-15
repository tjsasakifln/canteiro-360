# Auditoria, concorrência e execução idempotente

Implementação da issue [#9](issues/009.md). Página: `/historico`. Regras: REL02, BR09, BR18 e UX04. Decisões em [0002](decisoes/0002-auditoria-concorrencia.md) e, após a revisão adversarial, em [0004](decisoes/0004-correcoes-revisao-issue-009.md).

Esta etapa entrega a infraestrutura transversal que as issues 10 a 28 devem consumir: auditoria encadeada e protegida, controle otimista de versão, bloqueio transacional, chaves de operação idempotente, saída transacional com consumidor deduplicado e alocação de edição. A aplicação real é o cadastro da empresa e os registros de equipe e permissões das issues 7 e 8. Nenhum módulo futuro foi antecipado.

## Uso

1. Entre na conta, escolha a empresa em **Empresas** e abra **Histórico**.
2. O relatório mostra os atos em ordem cronológica, do mais antigo para o mais recente, com número sequencial, data, autor, objeto, versões, motivo e alterações. A página abre nos 50 eventos mais recentes; **Anteriores** e **Mais recentes** percorrem o restante.
3. Administradores com verificação em duas etapas veem o histórico completo, as comunicações à equipe, quem salvou a versão do cadastro e quem está editando. **Conferir encadeamento** percorre todo o histórico e confirma que nenhum registro foi alterado, removido ou incluído fora de ordem; a conferência é feita quando pedida, não a cada leitura. As demais pessoas veem somente eventos das obras, contratos e orçamentos que podem consultar no momento, além do nome e da versão do cadastro, sem autor.
4. **Exportar relatório** gera uma planilha com as mesmas linhas autorizadas. A exportação também fica registrada no histórico.
5. **Editar cadastro** reserva a edição do nome da empresa por 5 minutos, renovada a cada 2 minutos enquanto a página estiver aberta. Outro administrador vê quem está editando e até quando, consulta os dados, mas não salva. O cadastro tem versão própria: convites, pedidos de acesso e outros atos de equipe não mudam essa versão e não geram conflito com quem está editando.
6. Ao salvar, informe o motivo. Ele fica no histórico com a versão anterior e a nova.
7. Se outra versão foi salva antes da sua, nada do rascunho é gravado. A tela compara, campo a campo, a versão que você abriu, a versão salva agora (com autor e horário) e o seu rascunho. Escolha **Manter meu rascunho sobre a versão salva** ou **Usar a versão salva** e salve de novo.
8. Se a resposta se perder, salve de novo: a tela reenvia a mesma identificação da operação e o servidor devolve o resultado já gravado, sem repetir o efeito.
9. Encerrar a edição com uma reserva que já tinha vencido ou sido retomada em outra aba informa isso, e a reserva atual é mantida.
10. Na página **Empresas**, a criação envia a identificação da operação. Repetir a criação com o mesmo nome após perder a resposta devolve a empresa já criada, sem criar outra.

A edição do nome deixou a página **Empresas**, que agora aponta para a edição protegida. O comando de renomear foi retirado da API de organizações: o nome só muda com reserva própria, motivo e versão do cadastro conferidos no servidor.

## Garantias

| Garantia | Onde é imposta |
|---|---|
| Auditoria só recebe inclusões; alteração, remoção e limpeza são recusadas inclusive ao proprietário do esquema | Gatilhos e privilégios em `0006_audit_concurrency.sql`; conexão de execução recusada se tiver privilégio indevido (`pool.rs`) |
| Sequência sem lacunas por empresa e resumo encadeado de cada registro | Gatilho com bloqueio da cabeça da empresa; `audit_verify` aponta o primeiro registro divergente |
| Autor e empresa não podem ser forjados pela aplicação | Política de isolamento exige o autor da sessão e a empresa ativa |
| Mesma chave e mesma entrada devolvem o mesmo resultado, com um único efeito | Reserva na mesma transação do efeito; repetição simultânea espera a primeira confirmar |
| Mesma chave com entrada diferente é conflito | Resumo da entrada canônica inclui ato, empresa e pessoa |
| Repetição revalida o acesso atual | Vínculo, papel, segundo fator e o mesmo direito exigido pelo ato original antes de devolver o resultado |
| Mensagem gravada com o fato; falha no envio mantém pendente; reexecução não duplica | Saída transacional, reserva com prazo e chave única no destino |
| Versão antiga nunca sobrescreve | Versão do registro conferida sob bloqueio, antes da reserva; conflito devolve a versão salva, inclusive para a segunda aba da mesma pessoa |
| Criação de empresa repetida com a mesma chave não cria outra empresa | Identificador derivado da pessoa e da chave; inclusão sem duplicidade e reserva da chave na mesma transação |
| Chave enviada a comando sem repetição protegida não é ignorada | Recusa com entrada inválida antes de qualquer leitura |
| Alocação de edição exclusiva, com prazo e recuperação após queda de sessão | Prazo vencido ou sessão encerrada liberam a reserva |

## API para os próximos módulos

As funções abaixo executam dentro da transação do comando (`AuthTransaction`) e devem ser chamadas depois da autorização de empresa, vínculo, escopo e estado.

### Auditoria

- `protection::AuditDraft::new(ato, tipo_objeto, Some(id))` monta o registro. Use `.versions(anterior, atual)`, `.scope(Some(obra_ou_contrato))`, `.reason(motivo)`, `.before(campo, valor)` e `.after(campo, valor)`. Nunca inclua segredos, códigos ou credenciais.
- `protection::record(tx, empresa, autor, rascunho)` grava e devolve a sequência. Atos sem papel de autor usam `AuditOrigin::Job` em `AuthTransaction::audit_append`.
- Nomes de ato e de tipo usam letras minúsculas e sublinhado (`^[a-z][a-z_]+$`). Inclua o rótulo em português em `action_label` (`organizations/history.rs`).
- Fato ocorrido antes do registro informa `occurred_at`; o banco guarda `recorded_at` próprio e recusa data futura.
- Leitura: `audit_page`, `audit_total` com `AuditFilter` (escopos autorizados), `audit_latest` e `audit_verify`. `audit_verify` percorre toda a cadeia: chame-o em leitura pedida pela pessoa, nunca dentro de um comando que mantém bloqueios.

### Versão e bloqueio

- Bloqueie o registro (`SELECT ... FOR UPDATE`) e compare a versão esperada antes de qualquer escrita. Use `protection::stale()` para a recusa padrão e devolva a versão atual quando a tela precisar comparar.
- `canteiro_domain::concurrency::{compare, rebase, has_conflict}` comparam versão aberta, versão salva e rascunho, no servidor e no navegador.

### Chave de operação

```rust
let hash = protection::request_hash("modulo.ato", empresa, pessoa, &comando)?;
let operacao = protection::begin_operation(tx, empresa, "modulo.ato", chave, pessoa, &hash).await?;
if let protection::Operation::Replay(resultado) = &operacao {
    // revalide o mesmo direito do ato original no escopo guardado em resultado.scope_id
}
// ... efeito, auditoria e mensagens ...
protection::finish_operation(tx, empresa, &operacao, &resultado, escopo, Some("tipo"), Some(id)).await?;
```

- Autorize antes de `begin_operation`: a repetição de uma pessoa sem acesso atual é recusada, não respondida.
- O resultado guardado não pode conter códigos de uso único nem dados de outra empresa. Use `replay_message` para explicar o que não será mostrado de novo.
- A resposta fica disponível por 30 dias (`OPERATION_RESULT_DAYS`). Depois disso, a chave e o resumo continuam impedindo novo efeito e a repetição informa a data de conclusão.
- A chave chega no cabeçalho HTTP `Idempotency-Key` (identificador UUID). Sem o cabeçalho, o comando segue sem proteção de repetição, para compatibilidade. Comando que não implementa a repetição deve recusar a chave, nunca ignorá-la.
- Criação de um registro sem empresa anterior (como a própria empresa) usa identificador derivado da pessoa e da chave, para que a repetição encontre o mesmo registro.

### Saída transacional

- `protection::notify(tx, empresa, destinatário, assunto, sequência_da_auditoria)` grava o aviso deduplicado pelo evento. Para outros tipos, use `AuthTransaction::outbox_enqueue` com uma chave de deduplicação estável.
- O consumidor está em `canteiro_application::jobs`: `Dispatcher` reserva cada mensagem com prazo, processa no contexto da empresa da mensagem e confirma somente com a reserva vigente. Um novo destino implementa `Courier` e deve ser idempotente pela identificação da mensagem.
- Falhas temporárias voltam para a fila com espera de 30 s, 60 s, 120 s, até 1 hora. Depois de 5 tentativas, a comunicação fica como não entregue, com registro de auditoria separado do fato. O administrador pode reenviar pelo histórico.
- Executável: `canteiro-jobs --check` confere o binário; `canteiro-jobs --once` processa um lote; sem argumentos, processa continuamente e encerra com o sinal do sistema.

### Alocação de edição

- `protection::allocate(tx, empresa, tipo, id, pessoa, sessão, versão, EDIT_LEASE_SECONDS)` cria, retoma ou assume a reserva. Outra pessoa com reserva vigente recebe `edit_allocated`.
- Não ofereça outro caminho de gravação do mesmo registro: a edição protegida deve ser o único comando que o altera.
- Compare a versão antes de conferir a reserva, para que quem chega depois de outra gravação receba a comparação.
- A reserva é auxiliar: a versão do registro continua decidindo. Reservas não entram na auditoria por não serem atos de negócio.

## Migração do histórico existente

A auditoria das issues 7 e 8 (`organization_audit`) foi copiada para `audit_events` na migração 0006, em ordem de empresa, data e identificador, com origem `migration` e o detalhe original preservado. A tabela antiga ficou somente para leitura, com alteração e remoção recusadas. A auditoria de identidade da issue 6 (`canteiro_auth.audit`) e a saída de e-mails de autenticação continuam separadas: não têm empresa e a segunda contém códigos de uso único.

## Limites

- O bloqueio da cabeça da auditoria serializa as gravações auditadas de uma mesma empresa. A vazão por empresa deve ser medida antes da operação comercial.
- Avisos de quem deixou a empresa não são lidos depois da saída. O consumidor recusa avisos ainda pendentes para pessoas sem vínculo.
- A entrega atual é interna (avisos na aplicação). E-mail e integrações externas dependem de issues posteriores e devem implementar `Courier`.
- Pedido de acesso e aceite de convite não usam chave de operação e recusam a chave enviada. O pedido pendente é único por pessoa e o convite é de uso único, então a repetição não produz segundo efeito; o aceite repetido recebe recusa em vez do resultado anterior. Seleção de empresa e exportação não produzem efeito duplicável.
- As telas **Empresas** e **Permissões** só enviam a chave na criação de empresa. Os demais comandos dessas telas são protegidos pela versão da empresa: a repetição após perda de resposta é recusada como versão antiga, sem efeito duplicado; quem perdeu a resposta deve atualizar a página antes de repetir.
- Cenários compostos com medição, pagamento e documentos pertencem às issues posteriores e à verificação da issue 70.
