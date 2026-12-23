# Decisão 0008: componentes Leptos com tipo apagado para caber no orçamento do WebAssembly

Data: 23/12/2026. Situação: decisão técnica adotada; não muda requisito de produto. O limite continua o de [experiência](../experiencia.md#91-interface): até 1 MiB transferido com Brotli por entrada principal. Evidências em [orcamento-wasm](../validacao/orcamento-wasm/).

## Contexto

Na base `e0dff78` (issues 1 a 11), o WebAssembly inicial tinha 1.038.881 B com Brotli, de 1.048.576 B permitidos: folga de 9.695 B (0,9%). A próxima issue com tela não cabia. O arquivo sem compressão tinha 5.941.849 B. Pela seção de nomes do arquivo compilado, 47% do código vinha de `tachys` e 16% de `reactive_graph`, isto é, do código de visualização do Leptos gerado uma vez para cada combinação de tipos de cada tela (monomorfização). Os dados estáticos (textos, tabelas) pesavam pouco depois da compressão.

## Decisão

1. **`--cfg erase_components` no servidor e no navegador.** Com essa configuração, o Leptos 0.8.23 apaga o tipo de cada componente (cada componente devolve uma visão genérica) e de cada trecho reativo do `view!` (uma função compartilhada no lugar de um tipo de closure por ponto de uso). O código de visualização deixa de ser copiado por combinação de tipos. A configuração fica em `.cargo/config.toml` (`[build] rustflags`), vale para `cargo build`, `cargo test` e `cargo clippy` em todos os alvos, e o `cargo xtask build` a aplica de novo nas duas compilações, retirando `RUSTFLAGS` e `CARGO_ENCODED_RUSTFLAGS` do ambiente, que teriam precedência. O relatório `target/evidence/build.json` registra o valor usado (`rustflags`).
2. **Servidor e navegador iguais.** Aplicada só ao navegador, a configuração muda a estrutura de marcadores que a hidratação espera, e a página de permissões parou com erro de hidratação (`tachys` `hydration.rs:195`, marcador esperado e outro nó encontrado). Com a mesma configuração nos dois lados, todos os ensaios de navegador passam. Não compilar o servidor e o navegador com configurações diferentes.
3. **`wasm-opt` não entra no processo.** Medido sobre o WASM já reduzido (3.997.304 B sem compressão, 607.884 B com Brotli), o Binaryen 116 (pacote `wasm-opt` 0.116.1) diminuiu o arquivo sem compressão e aumentou o transferido: `-O1` 618.719 B, `-O2` 661.471 B, `-O3` 659.297 B, `-O4` 660.137 B, `-Os` 656.458 B, `-Oz` 661.232 B, `-Oz --converge` 658.817 B. Só retirar seções de depuração e de produtor economizou 412 B, o que não paga uma ferramenta nativa a mais na instalação. O orçamento mede bytes transferidos com Brotli, então a ferramenta ficaria contra a meta.
4. **Sem divisão por rota nesta etapa.** O carregamento tardio de rotas do Leptos 0.8 depende de pós-processamento do WASM (`wasm-split`, integrado ao `cargo-leptos --split`), que não faz parte das ferramentas fixadas (`wasm-bindgen-cli` 0.2.130 chamado pelo `xtask`). Com a folga obtida, não há necessidade atual. Se for adotada no futuro, o `xtask budget` precisa medir a entrada principal e cada parte tardia em separado; hoje ele soma todos os `.wasm` servidos, o que continua conservador.

## Resultado

| Medida | Antes (`e0dff78`) | Depois |
| --- | ---: | ---: |
| WASM com Brotli | 1.038.881 B | 607.884 B |
| WASM sem compressão | 5.941.849 B | 3.997.304 B |
| Seção de código sem compressão | 5.504.613 B | 2.828.643 B |
| Folga até 1.048.576 B | 9.695 B (0,9%) | 440.692 B (42,0%) |
| Interoperabilidade JS (Brotli + inline) | 9.177 B | 9.190 B |
| CSS | 12.781 B | 12.781 B |

A meta de folga de pelo menos 25% (WASM inicial até cerca de 786 KB) foi atingida.

## Consequências

- Cada trecho reativo passa a ter uma alocação compartilhada e uma chamada indireta ao atualizar. Nos ensaios locais de desempenho (Chrome 156, 20 navegações por grupo, executor compartilhado), a rota inicial ficou com LCP p75 de 692 a 700 ms, interação controlada p75 de 27 a 32 ms, CLS 0 e hidratação p75 de cerca de 1,72 s, nos quatro grupos (computador e celular, cache vazio e repetido). Não houve medição de comparação no mesmo executor antes da mudança; a comparação com execuções antigas registradas em outras validações não é válida, porque as máquinas eram outras.
- A primeira compilação depois da mudança refaz todas as dependências (a configuração faz parte da impressão de cada artefato). Compilações seguintes voltam ao normal.
- Mensagens de erro de tipo em `view!` passam a citar a visão genérica em alguns casos.
- A configuração é usada pelo próprio Leptos no modo de desenvolvimento do `cargo-leptos`; aqui ela vale também na versão publicada. Uma atualização do Leptos precisa repetir os ensaios de navegador e a medição do orçamento.

## Alternativas consideradas

- Subir o limite: recusado; o limite é requisito de experiência e não muda por conveniência.
- Retirar telas ou funções do navegador: desnecessário depois da medida 1.
- Reescrever telas para usar mais `into_any()` à mão: a medida 1 faz isso de forma sistemática e sem mudar o código das telas.
