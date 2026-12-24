#!/bin/bash
# Prova de falha da correção da revisão 018: desliga uma regra do banco por vez numa cópia
# temporária da migração (só bancos de teste descartáveis, criados pelos testes), roda os
# testes de banco de catálogos, composições e orçamentos e restaura o arquivo, conferindo
# o hash. Regra de 0031 é desligada em 0031; regra de 0032, em 0032; política é retirada
# com DROP POLICY acrescentado ao fim de 0032. Os arquivos de teste usados ficam copiados
# ao lado, com o hash, para que as linhas citadas nos resultados batam com eles.
cd ${PROVA_REPO:-/home/user/canteiro-360}
source /tmp/claude-0/s/186163064272/scratchpad/env.sh
# Bancos de teste que um teste reprovado deixa para trás são apagados a cada rodada.
limpa(){ psql -h 127.0.0.1 -U canteiro_test_admin -d postgres -Atc "select datname from pg_database where datname ~ '^(c360_test_|org_test_|auth_test_)'" | while read d; do psql -h 127.0.0.1 -U canteiro_test_admin -d postgres -qc "DROP DATABASE \"$d\" WITH (FORCE)"; done; }
OUT=${PROVA_OUT:-docs/validacao/issue-018/local/correcao/regra-desligada}
S=/tmp/claude-0/s/186163064272/scratchpad
M31=crates/persistence/migrations/0031_budgets.sql
M32=crates/persistence/migrations/0032_budget_review.sql
cp $M31 $S/0031.orig; cp $M32 $S/0032.orig
O31=$(sha256sum $M31 | cut -d' ' -f1); O32=$(sha256sum $M32 | cut -d' ' -f1)
: > $OUT/arquivo-de-teste.sha256
for f in budgets_database_tests.rs catalogs_database_tests.rs compositions_database_tests.rs technical_database_tests.rs; do
  cp crates/persistence/src/$f $OUT/$f.txt
  sha256sum crates/persistence/src/$f >> $OUT/arquivo-de-teste.sha256
done
{ echo "Sem regra desligada (referência)"; cargo test --locked -p canteiro-persistence technical::catalogs -- --ignored 2>&1 | grep -E "^test |panicked|left:|right:|^test result" ; } > $OUT/00-resultado.log
i=0
while IFS= read -r line; do
  i=$((i+1))
  file=${line%%|*}; rule=${line#*|}
  cp $S/0031.orig $M31; cp $S/0032.orig $M32
  if [ "$file" = 0031 ]; then M=$M31; ORIGF=$S/0031.orig; else M=$M32; ORIGF=$S/0032.orig; fi
  python3 - "$M" "$rule" <<'PY'
import sys,re
p,rule=sys.argv[1],sys.argv[2]
s=open(p).read()
if rule.startswith('POLICY:'):
    name,table=rule[7:].split(' ON ')
    s+=f"\nDROP POLICY {name} ON canteiro.{table};\n"
else:
    pat=re.compile(r"RAISE EXCEPTION USING ERRCODE = '[0-9A-Z]{5}',\s*MESSAGE = '"+re.escape(rule)+"';")
    n=len(pat.findall(s))
    assert n>=1,(rule,n)
    s=pat.sub("NULL; -- regra desligada para a prova de falha",s)
open(p,'w').write(s)
PY
  n=$(printf '%02d' $i)
  diff -u $ORIGF $M > $OUT/$n-variante.diff
  { echo "Regra desligada ($file): $rule"; cargo test --locked -p canteiro-persistence technical::catalogs -- --ignored 2>&1 | grep -E "^test |panicked|left:|right:|^test result" ; } > $OUT/$n-resultado.log
  limpa
done < $OUT/regras.txt
cp $S/0031.orig $M31; cp $S/0032.orig $M32
N31=$(sha256sum $M31 | cut -d' ' -f1); N32=$(sha256sum $M32 | cut -d' ' -f1)
{ echo "0031 antes $O31 depois $N31"; echo "0032 antes $O32 depois $N32"; [ "$O31" = "$N31" ] && [ "$O32" = "$N32" ] && echo IGUAL; } > $OUT/restauracao.txt
