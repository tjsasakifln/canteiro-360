# Catálogos de custos e preços de referência

A página `/catalogos` (issue 16) guarda as bases de custos da empresa ativa, sempre por edição: origem, mês de referência, local, regime e revisão aparecem junto de cada preço. Decisões pendentes de confirmação em [0014](decisoes/0014-catalogos-custos.md). **Nenhuma regra desta página vem do SICOP nem de norma**: são decisões do produto, tomadas a partir do PRD, da arquitetura e dos critérios da issue. Bases públicas podem ser cadastradas como fonte; o sistema não interpreta regras delas.

Esta etapa não atualiza orçamento nem contrato. O uso dos preços em orçamento vem nas issues 18 e 24; planilha XLSX, na issue 19.

## Quem faz o quê

| Permissão | O que permite |
|---|---|
| Consultar catálogos | Ver catálogos, edições disponibilizadas ou retiradas, itens, comparação e histórico de um código. Não vê arquivos em preparação nem autores |
| Preparar edições de catálogo | Cadastrar e alterar catálogo, criar edição, enviar arquivo, descartar importação e registrar conversão de unidade |
| Revisar e disponibilizar edições | Conferir a importação pronta e disponibilizar; retirar edição de novas escolhas |

O administrador vigente concede e retira as permissões, com verificação em duas etapas, e consulta sem concessão. Quem preparou a edição, enviou o arquivo (também quando outra pessoa conferiu o mesmo arquivo de novo), registrou conversão usada por ele ou alterou o catálogo depois de criada a edição não disponibiliza essa edição, mesmo tendo as duas permissões.

## Fluxo

1. **Catálogo:** nome, origem, licença (base própria, referência pública ou licença de terceiro com titular e referência, endereço, data de acesso e validade) e o prazo para o aviso de desatualizada (padrão 6 meses).
2. **Edição:** mês de referência dos preços (não posterior ao mês corrente), UF, município (código IBGE) ou local como a fonte descreve, regime. Nasce em preparação; nada é consultável.
3. **Arquivo:** CSV `C360-CATALOGO-1` com a linha `codigo;descricao;categoria;unidade;preco_unitario`, separado por ponto e vírgula, em UTF-8, até 4 MiB e 20.000 itens. A pessoa escolhe a convenção numérica. Categorias: `material`, `mao_de_obra`, `equipamento`, `servico`, `transporte`. Preço vazio é item sem preço; zero é recusado.
4. **Conferência:** feita na hora. Resultado:
   - **pronta para revisão:** contagem por categoria, identificação do conteúdo (num detalhe recolhido) e prévia contra a edição disponibilizada mais recente da mesma série (incluídos, excluídos, alterados, com diferença em reais e percentual);
   - **com linhas a corrigir:** cada linha com o texto original e o motivo; botão para preparar a conversão quando o código mudou de unidade;
   - **falha:** o arquivo inteiro foi recusado (cabeçalho, codificação, tamanho, vazio), sem linhas gravadas.
5. **Revisão:** outra pessoa com a permissão de revisão marca que conferiu itens, contagens e comparação e disponibiliza. Se o conteúdo mudou desde que a tela foi aberta, nada é gravado, a tela recarrega e a marcação é desfeita.
6. **Consulta:** busca por código ou descrição, filtro por categoria, páginas de 50 itens. Cada edição mostra "Preço de referência de MM/AAAA" e avisa quando está desatualizada, sem impedir o uso para histórico.
7. **Comparação e histórico:** duas edições disponibilizadas escolhidas explicitamente; histórico de um código em todas as edições, com a origem de cada uma. Quando a unidade mudou, o preço anterior é convertido pela conversão registrada, arredondado a 6 casas ([cálculos, 3.0](regras/calculos.md)); sem ela, os preços não são comparados. No celular, cada diferença aparece como cartão com Código, Mudança, Antes, Depois e Diferença.
   A origem e a licença mostradas numa edição disponibilizada são as de quando ela foi disponibilizada.
   Se outra edição foi disponibilizada depois da conferência e um código mudou de unidade ou categoria, a importação pronta mostra os códigos e o que fazer: registrar a conversão e conferir o mesmo arquivo de novo, ou descartar e reenviar.
8. **Retirada:** com motivo, uma vez; a edição continua consultável com os mesmos preços.

Estados da tela: carregando, sem sessão, sem empresa, sem acesso (explica qual permissão pedir), lista vazia, erro com papel de alerta, conflito (a tela recarrega e mantém os campos). Ao sair com campos alterados, o navegador pede confirmação.

## Auditoria

Ações registradas no histórico da empresa: permissão de catálogo concedida e retirada; catálogo cadastrado e alterado; edição criada, disponibilizada e retirada; importação conferida e descartada; conversão registrada. Cada registro traz versões, motivo quando há, e os dados relevantes (competência, local, regime, contagens, hashes, convenção).

## Rotas

- `GET /api/catalogos/contexto` com `catalogo`, `edicao`, `busca`, `categoria`, `pagina`, `de`, `para`, `codigo`. Parâmetro desconhecido ou identificador malformado dá 400; edição de outra empresa e inexistente dão a mesma resposta 404.
- `POST /api/catalogos/comando` com origem, `X-CSRF-Token` e `Idempotency-Key`. Corpo até 6 MiB (arquivo em base64); campo desconhecido é recusado.
