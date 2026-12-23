# Normas técnicas: ART, RRT e CNO

Catálogo `RT-BR-2026.12`, usado pela issue 14. Cada registro, exigência e exceção grava a versão do catálogo. Mudança de norma cria nova versão; o que já foi gravado não é reescrito.

## Situação da conferência

Na preparação da issue 14 (23/12/2026), os endereços oficiais abaixo **não puderam ser acessados** a partir do ambiente de desenvolvimento (rede bloqueada). Por isso as localizações vêm somente do que já está registrado no repositório e ficam marcadas como **pendente de conferência**. Nenhum artigo foi acrescentado além dos registrados.

| Código | Fonte | Localização registrada | Onde está registrada | Situação |
|---|---|---|---|---|
| CONFEA-1137-2023 | [Resolução CONFEA 1.137/2023](https://normativos.confea.org.br/Ementas/Visualizar?id=76099) | arts. 2º e 27 a 30 (ART, registro anterior à atividade, vínculos e substituição) | Matriz BR11 e BR12; [prontidão comercial](../prontidao-comercial.md), seção 5.1 | Pendente de conferência |
| CAU-91-184-2019 | [Resolução CAU/BR 91, consolidada pela 184/2019](https://transparencia.caubr.gov.br/resolucao91/) | art. 2º (prazo do RRT por atividade e evento) | Matriz BR12; prontidão comercial, seção 5.1 | Pendente de conferência |
| RFB-CNO | [Receita Federal, CNO](https://www.gov.br/receitafederal/pt-br/assuntos/construcao-civil/cno/cno) | informações da obra e dos responsáveis | Matriz BR13; prontidão comercial, seção 5.1 | Pendente de conferência |

Enquanto pendente, a fonte pode ser citada como origem de exigência, mas a tela informa que a conferência no texto oficial não foi feita. O prazo do RRT por grupo de atividade não é calculado; a tela só avisa quando o registro é posterior ao início da execução.

## Fontes do SICOP (funcionais, não legais)

| Código | Uso | Registro |
|---|---|---|
| SIC-012 | Elaborador do orçamento (ORC24); tipos que não pediam o campo ART/RRT, pp. 1-2 | [sicop.json](sicop.json) |
| SIC-013 | Dados do cadastro de ART e RRT (RT-04), pp. 1-3 | [sicop.json](sicop.json) |
| SIC-048 | Exigência de ART/RRT na aprovação do orçamento (ORC25), p. 4 física | [sicop.json](sicop.json) |

Fontes do SICOP descrevem o comportamento do sistema legado. Não criam obrigação em contrato privado e não são aceitas como fundamento de não aplicabilidade.

## Para conferir

1. Abrir cada texto oficial e conferir artigo, redação vigente e data.
2. Registrar a data da consulta e o resultado neste arquivo.
3. Publicar nova versão do catálogo com `verified` verdadeiro para a fonte conferida, sem alterar os registros já gravados.
