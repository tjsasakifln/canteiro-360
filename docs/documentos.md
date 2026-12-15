# Documentos, anexos e versões

Guia da issue 10. As decisões de produto estão em [0003](decisoes/0003-documentos.md) e, após a revisão adversarial, em [0005](decisoes/0005-correcoes-revisao-issue-010.md); a validação, em [ISSUE-010](validacao/ISSUE-010.md).

## 1. O que a pessoa vê

A tela `/documentos` lista as obras, contratos e orçamentos que a pessoa pode consultar na empresa selecionada. Para cada referência:

- **Documentos da referência:** título, categoria, formato, tamanho, versão ativa e situação (ativo ou retirado).
- **Anexar novo documento:** título, categoria, descrição desta versão e arquivo. Aparece somente para quem tem o ato "Anexar documentos" na referência. O limite e os formatos aceitos ficam escritos acima do formulário.
- **Transferência:** barra de progresso com percentual. Se a conexão cair, a tela mantém os campos e oferece enviar o arquivo de novo pelo mesmo envio, sem duplicar.
- **Recusa:** a mensagem explica o motivo (extensão que não corresponde ao conteúdo, conteúdo ativo no PDF, proteção por senha, arquivo danificado, tipo não permitido, arquivo idêntico à versão ativa) e o que fazer. Título, categoria e descrição continuam preenchidos.
- **Seus envios em andamento ou não aceitos:** envios recusados, em verificação ou em conflito, com a explicação de cada um.
- **Versões:** todas as versões, com autor, datas, descrição, tamanho e hash SHA-256. A versão ativa é marcada. Baixar entrega o arquivo como anexo; imagens têm "Ver prévia".
- **Nova versão:** mantém a anterior. Se outra pessoa registrar uma versão enquanto o arquivo era enviado, o envio fica em conflito: a pessoa compara com a versão ativa e escolhe registrar como versão seguinte ou descartar.
- **Assinaturas externas:** registro de quem assinou, função, data, versão e hash. A tela informa que a assinatura não é aprovação interna, não foi verificada pelo sistema e, quando for de versão anterior, que não se aplica à versão ativa.
- **Retirar documento:** definitivo, com motivo. As versões continuam disponíveis para consulta.

## 2. Ciclo do envio

```
aberto -> recebendo -> (recusado | em quarentena | conflito | aceito)
aberto/recebendo -> expirado (30 min) ; conflito -> aceito | descartado
```

1. `start_upload` registra o envio com título, categoria, descrição, nome e tamanho declarado, conferindo sessão, empresa, versão do contexto, ato de anexar e, para nova versão, a versão esperada do documento. Aceita `Idempotency-Key`: a mesma chave com os mesmos dados devolve o mesmo envio; com dados diferentes, recusa.
2. O arquivo vai por `PUT` no endereço devolvido, com origem, CSRF e `Content-Length` igual ao declarado. O servidor reserva o envio para esta transferência (10 minutos), grava em área temporária privada com nome próprio da transferência, calcula SHA-256 enquanto recebe e para ao passar do limite. Transferência interrompida apaga o temporário e reabre o envio. Terminada a transferência, o envio é travado e a reserva conferida; só então o arquivo entra na quarentena, em `quarantine/{empresa}/{envio}.{transferência}`. Transferência com reserva vencida apaga o próprio arquivo e recebe "envio não aguarda mais arquivo", sem tocar o arquivo de outra transferência. Repetir a transferência de envio já decidido exige o mesmo tamanho recebido e devolve a situação quando o conteúdo é o mesmo.
3. Com o arquivo completo, o servidor identifica o formato pelos bytes, confere a extensão, inspeciona o PDF e aplica o verificador. A inspeção do PDF segue a sintaxe do formato (seção 7), decodifica os fluxos com limite de 64 MiB expandidos e recusa o que não consegue delimitar com certeza. Recusa apaga o arquivo; o banco guarda nome, tamanho, hash e motivo.
4. Aprovado, o direito de anexar do autor é conferido de novo. Para nova versão, a versão do documento precisa continuar a esperada; senão, conflito. Arquivo idêntico à versão ativa é recusado.
5. Os bytes inspecionados são gravados em `objects/{empresa}/{hash}`, com o hash conferido de novo, e documento, versão e auditoria são gravados na mesma transação. A cópia da quarentena só é apagada depois da transação confirmada. Se algo falhar antes, nada é registrado, a reserva é liberada e o mesmo envio aceita nova transferência na hora; o objeto já gravado é reaproveitado. Sem conteúdo verificado não existe documento nem versão.

Verificador indisponível mantém o arquivo em quarentena. O processo `canteiro-jobs` reexamina com espera crescente e recusa depois de 20 tentativas; quando decide, avisa o autor pela saída transacional da issue 9. Arquivo da quarentena que não pode ser lido conta como verificação não concluída, nunca como defeito do arquivo. A falha de um envio não interrompe os demais da rodada; o envio volta à fila quando vence a reserva do verificador.

Registrar um envio em conflito inspeciona e verifica de novo os bytes com o verificador configurado naquele momento. Com o verificador indisponível, nada é gravado e o envio continua em conflito.

## 3. Entrega de arquivos

`issue_link` gera um endereço `/api/documentos/arquivo/{versão}.{modo}.{expira}.{assinatura}` válido por 120 segundos. A assinatura HMAC inclui versão, empresa, sessão, modo e prazo; empresa e sessão não aparecem no endereço. Em cada acesso o servidor confere de novo sessão, empresa selecionada, direito de consulta na referência exata, versão disponível e hash do arquivo guardado. Qualquer falha responde 404 com a mesma mensagem, inclusive para identificador de outra empresa; endereço vencido responde 410.

Cabeçalhos de toda resposta de arquivo:

| Cabeçalho | Valor |
|---|---|
| `Content-Type` | Decidido pelo servidor a partir do formato verificado: `application/pdf`, `image/png` ou `image/jpeg` |
| `Content-Disposition` | `attachment` para download e para qualquer PDF; `inline` somente na prévia de imagem. Nome em ASCII e em `filename*` UTF-8 |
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

No banco (migrações 0007 e 0009): versões e assinaturas são permanentes; a versão ativa pertence ao próprio documento e tem o número registrado nele; envio aceito aponta para a versão criada a partir dele; envio de criação só produz a versão 1; título e categoria não mudam; a transferência dona do conteúdo, registrada no envio, não muda. Envios anteriores à migração 0009 usam o caminho antigo da quarentena, `quarantine/{empresa}/{envio}`.

## 5. Auditoria

Eventos gravados na cadeia da issue 9: envio iniciado, quarentena, conflito, recusa (com motivo), envio descartado, versão aceita, assinatura registrada, documento retirado, download, prévia e falha de integridade. Decisões tomadas pelo trabalho em segundo plano têm origem automática. O relatório `/historico` mostra esses eventos com rótulos em português.

## 6. Limites conhecidos

- O verificador estrutural não substitui antivírus.
- Se a gravação no banco falhar depois da gravação do objeto e o envio for abandonado, o objeto fica sem referência; não é alcançável por endereço, mas ocupa espaço até uma limpeza futura. Se o banco ficar inacessível no momento de desfazer uma tentativa, o arquivo dela fica na quarentena sem referência pelo mesmo motivo.
- Não há correção de título ou categoria (decisão D5); o banco impede a alteração.
- A inspeção recusa alguns PDFs legítimos por cautela (seção 7).
- Vínculo direto ao orçamento, à revisão e à aprovação chega com essas entidades nas próximas issues.

## 7. Inspeção de PDF

O arquivo é lido pela sintaxe do PDF, sem executar nada. Comentários, cadeias e nomes são consumidos inteiros, de modo que palavras dentro deles não são tomadas por estrutura. O dicionário de cada fluxo é o que fecha com `>>` logo antes de `stream`, delimitado pelo `<<` correspondente; o que ele declara decide a decodificação. Os nomes ativos são procurados no texto dos objetos, em cada fluxo decodificado e, os longos, nos bytes do arquivo inteiro.

| Situação | Resultado |
|---|---|
| Fluxo de objetos (`/Type /ObjStm`, `/N` ou `/First`), com ou sem `/Type` | Decodificado por inteiro (Flate, ASCIIHex, ASCII85, até 4 filtros), com preditor PNG ou TIFF aplicado |
| Imagem declarada (`/Subtype /Image`, sem `/N` e `/First`) | Dados de pixel não decodificados; nomes longos procurados nos bytes |
| Codificação de imagem em fluxo que não é imagem declarada | Recusado |
| Dicionário maior que 64 KiB, chave repetida, valor indireto em filtro ou parâmetros, dados externos (`/F`) | Recusado |
| `stream` fora de fluxo reconhecido (em cadeia ou comentário), `/Length` direto que não termina no `endstream`, sintaxe que não fecha | Recusado |

Recusado aqui significa motivo "compactação desconhecida, danificada ou grande demais para ser verificada com segurança", com orientação de gerar o documento de novo.
