#!/bin/bash
# Prova de falha das regras novas do banco (migração 0034) e das políticas que a 0033
# recriou: desfaz uma regra por vez numa cópia temporária da migração, roda o teste de
# banco que a cobre (base de teste descartável) e restaura a migração, conferindo o hash.
cd /home/user/canteiro-360
export CANTEIRO_TEST_DATABASE_URL=postgres://canteiro_test_admin@127.0.0.1:5432/canteiro_test
OUT=docs/validacao/issue-019/local/correcao/banco-antes
M=crates/persistence/migrations/0034_budget_sheet_review.sql
S=/tmp/claude-0/s/186163064272/scratchpad
for f in budget_sheets_database_tests.rs budgets_database_tests.rs; do
  cp crates/persistence/src/$f $OUT/$f.txt
done
sha256sum crates/persistence/src/budget_sheets_database_tests.rs crates/persistence/src/budgets_database_tests.rs $M > $OUT/arquivos.sha256
: > $OUT/restauracao.txt
i=0
while IFS=$'\t' read -r label filter old new; do
  i=$((i+1)); n=$(printf '%02d' $i)
  cp $M $S/mig-orig.sql; before=$(sha256sum $M | cut -d' ' -f1)
  python3 - "$M" "$old" "$new" <<'PY'
import sys
p,old,new=sys.argv[1],sys.argv[2].replace('⏎','\n'),sys.argv[3].replace('⏎','\n')
s=open(p).read()
assert s.count(old)==1,(old,s.count(old))
open(p,'w').write(s.replace(old,new))
PY
  diff -u $S/mig-orig.sql $M > $OUT/$n-variante.diff
  { echo "Regra desligada: $label; teste $filter"
    cargo test --locked -p canteiro-persistence $filter -- --ignored 2>&1 | grep -E "^error|^test |panicked|regras|: (Ok|Err)\(|left:|right:|^test result"; } > $OUT/$n-resultado.log
  cp $S/mig-orig.sql $M; after=$(sha256sum $M | cut -d' ' -f1)
  echo "$n $before $after $([ "$before" = "$after" ] && echo IGUAL)" >> $OUT/restauracao.txt
done < $OUT/correcoes.txt
