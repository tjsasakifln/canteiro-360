# Carteira de empreendimentos, obras e ativos

Issue 12 (regras OP02 e ORC04, adaptadas). Tela em `/carteira`, rotas em `/api/carteira/*`, migração `0016_portfolio.sql`. Decisões pendentes de confirmação na [decisão 0009](decisoes/0009-carteira.md).

## O que a carteira organiza

- **Empreendimento**: título que agrupa obras, com código, cliente (cadastro da issue 11) e centro de custo opcionais.
- **Obra**: a mesma referência de obra usada em permissões, documentos e histórico. A carteira acrescenta natureza (edificação, obra linear ou outra), código interno, empreendimento, centro de custo, descrição, via (só obra linear), dimensão total com unidade (m, m² ou un; obra linear só em metros), endereço, município e coordenada.
- **Ativo**: bem privado em que a obra acontece (edificação, terreno, via, rede, equipamento ou outro), próprio, locado ou de terceiro. Locado e de terceiro exigem o titular. Duas obras no mesmo ativo continuam sendo obras distintas.
- **Centro de custo**: código e nome da empresa.
- **Vínculos**: uma obra se liga a vários ativos e a contratos de outras obras sem se duplicar na lista. Os contratos da própria obra aparecem como "Contrato desta obra" e não podem ser vinculados de novo. Vínculos são organizacionais: não criam rateio, custo, saldo nem acesso. Encerrar vínculo exige motivo e não apaga o registro; um vínculo encerrado não reabre, cria-se outro.
- **Identificações externas**: sistema de origem e código, únicos entre as identificações vigentes da empresa, até 20 por obra.

## Localização sem estimativa

- Latitude e longitude são opcionais e vão como texto com vírgula ou ponto decimal, até 7 casas. As duas em branco significam "sem coordenada": a obra fica fora do mapa e aparece em "Sem localização no mapa". Nada é estimado a partir do município ou do endereço.
- Recusas, todas antes de gravar e repetidas no servidor e no banco: só uma das duas preenchida, texto que não é número, mais de 7 casas, latitude fora de -90 a 90 (ou valores aparentemente invertidos, com mensagem própria), longitude fora de -180 a 180, ponto 0,0 e coordenada sem origem (digitada, levantamento, documento ou importação). Coordenada fora do Brasil exige confirmação explícita.
- Município vem de lista por UF, nunca texto livre. A localização pode ser completa sem tocar no mapa.

## Trechos e rateio por município

- Obra linear aceita trechos e subtrechos (código, trecho de origem, marcos inicial e final, extensão em metros e descrição). Cada gravação cria uma revisão nova; as anteriores ficam guardadas sem alteração. O histórico registra quem gravou, a revisão, quantos trechos e subtrechos e um resumo verificável das linhas; a tela mostra só a revisão vigente (consulta das revisões anteriores fica para depois).
- O rateio distribui a obra entre municípios. Os percentuais somam exatamente 100% e, se a obra tem dimensão, as dimensões somam exatamente a dimensão total, em decimal exato. A tela mostra a soma enquanto se digita e diz quanto falta ou excede ("faltam 10% e 0,5 m"); o servidor recusa com a mesma parcela e nada é gravado. O banco confere de novo ao fim da transação, também quando a transação só inclui linhas; uma revisão de rateio ou de trechos só recebe linhas na transação que a abriu, e uma revisão já gravada não recebe linha nova (migração 0018). A revisão do rateio só avança com o rateio gravado, e a de trechos só avança com trechos ou para retirar os trechos da revisão anterior (migração 0021); gravar uma lista vazia numa obra sem trechos é recusado com a orientação de incluir ao menos um trecho.
- "Calcular percentuais pelas dimensões" distribui 100% proporcionalmente às dimensões informadas, com o resto na maior parcela, para conferência antes de gravar.
- Obra linear sem rateio, ou com rateio gravado para uma dimensão que depois mudou, aparece com "Rateio pendente".

## Quem vê e quem altera

- Lista, busca, filtros, mapa, totais, contagem por natureza e UF e detalhe usam o mesmo conjunto: as obras que a pessoa consulta pelas permissões da issue 8. O administrador com verificação em duas etapas vê todas. Obra de outra empresa ou sem acesso recebe a mesma resposta de obra inexistente (`404`).
- Alterar o cadastro, trechos, rateio, vínculos de contrato e identificações de uma obra exige o ato **Editar cadastro da obra**, concedido só ao papel gestor e só em obra, ou ser administrador com verificação em duas etapas.
- Criar obra, criar ou alterar empreendimento, ativo e centro de custo, vincular e desvincular ativo e trocar empreendimento ou centro de custo de uma obra são atos do administrador com verificação em duas etapas.
- Quem não administra vê só o título dos empreendimentos e o nome e o tipo dos ativos ligados às obras que consulta, sem cliente, titular ou localização do ativo.
- Contagem de contratos: cada contrato distinto conta uma vez (vinculado ou com a obra como principal), e só os que a pessoa consulta. Contrato fora do acesso aparece como "Contrato fora do seu acesso", sem nome nem identificador.
- O histórico guarda o contrato de um vínculo só como referência e mostra o nome apenas a quem consulta o contrato no momento da leitura. Valores aparecem com rótulos em português e vírgula decimal; rateio com mais de 20 municípios fica resumido (quantidade e resumo verificável das linhas).
- Código interno e identificação externa são únicos na empresa. Quando o valor já está numa obra que a pessoa não vê, a recusa não diz onde ele está (decisão 0009, D11).
- Toda mutação confere empresa, vínculo, versão esperada e chave de operação (inclusive vincular, desvincular e acrescentar ou encerrar identificação externa); repetir a mesma chave devolve o resultado guardado, e conteúdo diferente com a mesma chave é recusado. Cada ato entra na auditoria encadeada da issue 9 com antes e depois.

## Mapa privado

Desenho em SVG com a posição relativa entre as obras com coordenada, sem mapa de fundo e sem consulta a serviço externo. Cada ponto é um vínculo focável pelo teclado que abre a obra, e há uma tabela equivalente com nome e coordenada. A projeção é feita no servidor em inteiros, a partir das coordenadas exatas.

## Tabela de municípios

A tabela `canteiro_ref.municipalities` é de referência, sem escrita pelo servidor. Em desenvolvimento e teste, a migração inclui sete municípios fictícios com códigos que não existem no IBGE (prefixo de UF e sufixo 99xxx). Em homologação e produção ela começa vazia, e o operador carrega o arquivo oficial do IBGE (DTB) com a credencial de migração:

```
CANTEIRO_MIGRATION_DATABASE_URL=... target/release/canteiro-db load-municipalities municipios.csv "IBGE DTB 2024"
```

O arquivo tem uma linha por município, `código;nome;UF` (vírgula também é aceita), cabeçalho e BOM ignorados, até 10.000 linhas. Cada linha é conferida (7 dígitos, prefixo compatível com a UF, nome de 2 a 120 caracteres, sem código repetido) e qualquer erro recusa o arquivo inteiro com o número da linha. A carga é uma transação: inclui, atualiza nomes e informa quantos ficaram sem alteração. A fonte e a versão ficam registradas em cada linha alterada.

## Limites desta etapa

- Prazos, custos, saldos e avanço no painel dependem de contratos, medições e pagamentos (issues posteriores); a tela diz isso.
- Sem arquivamento de obra, empreendimento ou ativo nesta etapa.
- O nome da obra é o da referência de permissões e não muda pela carteira.
- Cenários integrados (rateio usado por medição e financeiro, contratos de várias obras) pertencem à issue 70.
