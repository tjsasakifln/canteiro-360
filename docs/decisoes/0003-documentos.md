# Decisão 0003: documentos, anexos e versões imutáveis

Data: 14/12/2026. Escopo: issue 10 (ORC10, BR10 e BR20). Situação: padrão conservador adotado na implementação, **aguardando confirmação do responsável pelo produto**. Qualquer mudança gera nova decisão e atualização dos testes, sem edição silenciosa.

Estas decisões são do produto. Não são atribuídas ao SICOP. ORC10 vem da [fonte](https://www.sicop.sc.gov.br/download/sicop/Guia_Orcamento_Consulta_e_Cadastro.pdf) (SIC-001, pp.22-23) apenas quanto a documentos com descrição e arquivo vinculados ao orçamento. Nesta etapa o vínculo é a referência de acesso (obra, contrato ou orçamento) da issue 8; a entidade orçamento e sua revisão chegam nas issues seguintes.

## D1. Quem anexa

Novo ato "Anexar documentos" (`attach_document`), concedido expressamente no vínculo. Pode ser concedido a gestor, orçamentista, fiscal, responsável técnico e financeiro. Não pode ser concedido a leitor, cliente, suporte, aprovador e fornecedor. Consultar, baixar e ver prévia exigem o ato de consulta na referência exata do documento. Administrador da empresa sem vínculo na obra não consulta nem baixa.

Registrar assinatura externa e retirar documento usam o mesmo ato de anexar. Alternativa descartada: deduzir o direito de anexar de qualquer ato de escrita, que misturaria funções distintas.

## D2. Formatos aceitos

PDF, PNG e JPEG. O tipo é decidido pelos bytes do arquivo; a extensão do nome precisa corresponder. Planilhas, textos, desenhos, arquivos compactados, páginas da internet, SVG e programas são recusados com orientação para exportar em PDF. PDF com JavaScript, ações automáticas (`/OpenAction`, `/AA`), `/Launch`, arquivos incorporados, mídia incorporada, formulário XFA, envio ou importação de formulário, salto para arquivo incorporado ou proteção por senha é recusado, inclusive quando escondido em fluxo comprimido ou em nome com escape `#xx`. Fluxo com compressão desconhecida, danificada, indireta ou que ultrapasse 64 MiB expandidos é recusado como não verificável.

Consequência: alguns PDFs legítimos gerados com compressões antigas (LZW, por exemplo) ou com formulários serão recusados. A orientação é gerar o documento de novo, por exemplo imprimindo em PDF.

## D3. Limites

| Limite | Valor |
|---|---|
| Tamanho por arquivo | 25 MiB (26.214.400 bytes), conferido na declaração, durante a transferência e no fim |
| Envios abertos por pessoa e empresa | 20 |
| Validade de um envio aberto | 30 minutos |
| Transferência em andamento | Reserva de 10 minutos; outra transferência do mesmo envio é recusada enquanto a reserva vale |
| Endereço de download ou prévia | 120 segundos, preso à sessão e à empresa que o pediram |
| Imagem | Até 20.000 px de lado e 100 milhões de pixels |

Cota de armazenamento por empresa fica para a etapa de operação e limites comerciais.

## D4. Categorias

Memorial, projeto, especificação, contrato, fotografia, comprovante e outro. Categorias técnicas específicas (ART, RRT) entram na etapa que as tratar, por ampliação da lista.

## D5. Metadados, retirada e correção

Título e categoria são definidos na criação. Descrição, arquivo, hash, autor e datas de cada versão são imutáveis. Esta etapa não oferece correção de título ou categoria: um documento registrado por engano é retirado com motivo e outro é criado. A retirada é definitiva, exige o ato de anexar, a versão atual do documento e motivo, e mantém todas as versões e assinaturas disponíveis para consulta. O plano original previa correção de título e categoria com motivo; ela fica pendente para decisão do responsável.

## D6. Prévia e download

Somente imagens têm prévia, servida com o tipo decidido pelo servidor (`image/png` ou `image/jpeg`), `Content-Disposition: inline`, `X-Content-Type-Options: nosniff` e `Content-Security-Policy: sandbox; default-src 'none'`. PDF é sempre entregue como anexo (`Content-Disposition: attachment`), com os mesmos cabeçalhos, para não ser aberto no domínio da aplicação. Todas as respostas de arquivo usam `Cache-Control: no-store` e `Cross-Origin-Resource-Policy: same-origin`. Antes de produção, avaliar uma origem separada para conteúdo enviado.

## D7. Assinaturas

O registro de assinatura externa guarda tipo (eletrônica externa ou manuscrita digitalizada), signatário, função declarada, data, versão e hash SHA-256 exatos, com situação "não verificada pelo sistema". O hash precisa ser o da versão escolhida. A assinatura não é aprovação interna, não valida certificado ICP-Brasil e não é transferida para versões novas: a tela mostra que ela não se aplica à versão ativa. A verificação criptográfica fica para etapa própria.

## D8. Verificação de conteúdo

O verificador estrutural desta etapa reconhece a assinatura de teste EICAR, além das regras de formato acima. Não é um antivírus completo. Com `CANTEIRO_DOCUMENT_SCAN=unavailable`, ou em falha do verificador, o arquivo fica em quarentena; o trabalho em segundo plano tenta de novo com espera crescente e recusa depois de 20 tentativas. Nada sai da quarentena sem verificação aprovada. A liberação comercial (issue 72) exige verificador real integrado e registrado.

## Alternativas descartadas

- Confiar no `Content-Type` ou na extensão enviados: permitiria disfarçar página ou programa como PDF.
- Prévia de PDF no navegador dentro do domínio da aplicação: o leitor de PDF executa conteúdo e amplia a superfície de ataque.
- Endereço permanente de arquivo: vazaria por histórico, encaminhamento ou registro de servidor; o endereço curto é conferido de novo a cada acesso.
- Guardar o arquivo recusado para consulta: o requisito proíbe obtê-lo por qualquer endereço; o banco guarda só nome, tamanho, hash e motivo.
