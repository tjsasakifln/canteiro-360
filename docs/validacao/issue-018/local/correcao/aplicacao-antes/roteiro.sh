#!/bin/bash
# Prova de falha das correções da revisão 018 na aplicação: desfaz uma correção por vez
# numa cópia temporária do arquivo, roda o teste de aplicação que a cobre (banco de teste
# descartável) e restaura o arquivo, conferindo o hash. Os arquivos de teste usados ficam
# copiados ao lado, com o hash.
cd /home/user/canteiro-360
source /tmp/claude-0/s/186163064272/scratchpad/env.sh
# Bancos de teste que um teste reprovado deixa para trás são apagados a cada rodada.
limpa(){ psql -h 127.0.0.1 -U canteiro_test_admin -d postgres -Atc "select datname from pg_database where datname ~ '^(c360_test_|org_test_|auth_test_)'" | while read d; do psql -h 127.0.0.1 -U canteiro_test_admin -d postgres -qc "DROP DATABASE \"$d\" WITH (FORCE)"; done; }
OUT=docs/validacao/issue-018/local/correcao/aplicacao-antes
S=/tmp/claude-0/s/186163064272/scratchpad
A=crates/application/src/auth/organizations
: > $OUT/arquivo-de-teste.sha256
for f in budgets_tests.rs catalogs_tests.rs compositions_tests.rs; do
  cp $A/$f $OUT/$f.txt; sha256sum $A/$f >> $OUT/arquivo-de-teste.sha256
done
: > $OUT/restauracao.txt
i=0
while IFS=$'\t' read -r file filter runs old new; do
  i=$((i+1)); n=$(printf '%02d' $i)
  cp $A/$file $S/app-orig.rs; before=$(sha256sum $A/$file | cut -d' ' -f1)
  python3 - "$A/$file" "$old" "$new" <<'PY'
import sys
p,old,new=sys.argv[1],sys.argv[2].replace('⏎','\n'),sys.argv[3].replace('⏎','\n')
s=open(p).read()
assert s.count(old)==1,(old,s.count(old))
open(p,'w').write(s.replace(old,new))
PY
  diff -u $S/app-orig.rs $A/$file > $OUT/$n-variante.diff
  { echo "Correção desfeita em $file; teste $filter; $runs execução(ões)"
    for r in $(seq 1 $runs); do cargo test --locked -p canteiro-application $filter -- --ignored 2>&1 | grep -E "^test |panicked|left:|right:|^test result"; done; } > $OUT/$n-resultado.log
  cp $S/app-orig.rs $A/$file; after=$(sha256sum $A/$file | cut -d' ' -f1)
  echo "$n $file $before $after $([ "$before" = "$after" ] && echo IGUAL)" >> $OUT/restauracao.txt
  limpa
done < $OUT/correcoes.txt
