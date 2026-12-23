# Decisão 0011: ART, RRT, licenças e obrigações técnicas

Data: 23/12/2026. Escopo: issue 14 (RT-04, ORC24, ORC25, BR11, BR12, BR13). Situação: padrão conservador adotado na implementação, **aguardando confirmação do responsável pelo produto**. Qualquer mudança gera nova decisão e atualização dos testes.

Regras de origem SICOP apontam para SIC-012, SIC-013 e SIC-048 ([registro](../fontes/sicop.json)). As decisões abaixo são do produto e não são atribuídas ao legado. Nenhuma obrigação de contratação pública foi introduzida em contrato privado: a empresa define cada exigência por norma, contrato ou política própria.

| ID | Decisão | Motivo |
|---|---|---|
| T1 | Dois atos novos em vez de três: **Gerir obrigações técnicas** (gestor e responsável técnico) e **Aprovar exceção técnica** (aprovador e responsável técnico). A migração 0022 amplia a lista de atos com nova restrição, sem editar a 0005. Alternativa em aberto: separar cadastrar registro de definir exigência. | Menos atos para conceder; segregação mantida na exceção |
| T2 | Número do registro único na empresa, comparado sem espaços, barras e pontos. | Impede o mesmo documento em duas referências como se fossem dois |
| T3 | O mesmo arquivo (versão de documento) não comprova dois números. | Bloquear documento fictício usado para passar validação |
| T4 | Encerrar registro ou atuação não pode ser retroativo; erro de cadastro se corrige por invalidação com motivo (ao menos 20 caracteres), que preserva o registro. | Eventos passados continuam com o que valia |
| T5 | Profissionais e empresas aparecem nas listas só para quem também consulta cadastros (issue 11). | Mesmo critério da issue 13 (decisão 0010, P8) |
| T6 | Alertas de vencimento (30 dias) e de substituição são calculados na tela, sem tarefa de aviso por e-mail. O único aviso enviado é a decisão da exceção para quem pediu. | Evitar aviso automático sem regra de destinatário aprovada |
| T7 | As avaliações não são gravadas nesta etapa; os eventos das issues 18, 21, 34 e 39 chamam a avaliação e gravam o resultado junto do ato. | Não registrar decisão sem o evento real |
| T8 | TRT (técnicos industriais, CFT) e outros conselhos ficam fora desta etapa. | Fonte não registrada no repositório |
| T9 | Nome e registro do profissional designado ficam visíveis a quem consulta a referência; e-mails das pessoas que digitaram, pediram ou decidiram só aparecem a quem gere ou aprova. | ORC24 pede o responsável no relatório; dado de conta é mais sensível |
| T10 | A exceção vale para a versão da exigência; retirar a exigência impede decidir pedido aberto. Exceção da empresa exige justificativa de ao menos 40 caracteres, sem frase genérica. Fundamento em norma só aceita norma do catálogo, nunca fonte do SICOP. | Critério 3; fundamento, não texto genérico |
| T11 | A exigência de elaborador designado na finalização do orçamento é uma exigência que a empresa define (tipo "Atuação designada"), não regra automática para todo orçamento. | ORC25 deixa a ART para a aprovação; a designação na finalização depende do processo da empresa |
| T12 | Normas CONFEA 1.137/2023 e CAU 91/184 citadas só nas localizações já registradas (matriz e prontidão comercial), marcadas como pendentes de conferência, porque os textos oficiais não puderam ser acessados. O prazo do RRT por grupo de atividade não é calculado. | Não inventar artigos |
| T13 | Avisos de segurança publicados depois da base (serde_json, url, chrono e chrono-tz em `cargo deny`) não foram corrigidos nesta issue: as versões estão fixadas e a atualização exige decisão e verificação próprias. Registrado também na validação da issue 13. | Não misturar atualização de dependências com a entrega |
