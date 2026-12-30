# Dependências de calendário

Esta revisão substitui `chrono` e `chrono-tz`, que não têm versões corrigidas para os avisos de manutenção [RUSTSEC-2026-0543](https://rustsec.org/advisories/RUSTSEC-2026-0543.html) e [RUSTSEC-2026-0555](https://rustsec.org/advisories/RUSTSEC-2026-0555.html). O arquivo de travamento fixa `time` 0.3.55, Jiff 0.2.38 e o banco IANA de fusos `jiff-tzdb` 0.1.9. As duas dependências antigas deixam o grafo sem acrescentar exceção à auditoria.

Datas civis continuam como datas, e instantes como texto RFC 3339 na API. O PostgreSQL mantém os mesmos campos `DATE` e `TIMESTAMPTZ`, sem migração de dados. O servidor e o navegador usam a mesma referência de Brasília para as telas. O navegador incorpora apenas a tabela de transições que essas telas precisam.

Os ensaios de calendário e de autorização verificam o mês ancorado, a entrada e expiração de vínculos, a passagem de dia e ano no horário de Brasília, diferenças antes e depois do fim do horário de verão e a rejeição de horários locais ambíguos ou inexistentes. Há casos com precisão de microssegundo e deslocamento histórico em segundos. Nessas situações, a formatação não arredonda um fuso histórico a ponto de alterar o instante.

Para repetir essas verificações na mesma revisão, execute `cargo deny --locked check`, `cargo test --locked -p canteiro-domain --lib --test calendar_rules --test access --test registry_access` e as etapas nativas, PostgreSQL e WebAssembly da verificação de integração.
