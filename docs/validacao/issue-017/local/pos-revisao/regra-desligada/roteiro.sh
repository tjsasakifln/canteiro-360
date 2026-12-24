#!/bin/bash
# Prova de falha da revisão 017 (I-7): desliga uma regra do banco por vez num arquivo
# temporário de migração (só bancos de teste isolados), roda os testes de banco de
# composições e restaura o arquivo original, conferindo o hash.
cd /home/user/canteiro-360
source /tmp/claude-0/s/186163064272/scratchpad/env.sh
M=crates/persistence/migrations/0030_composition_review.sql
OUT=docs/validacao/issue-017/local/pos-revisao/regra-desligada
mkdir -p $OUT
cp $M /tmp/claude-0/s/186163064272/scratchpad/0030.orig
ORIG=$(sha256sum $M | cut -d' ' -f1)
i=0
while IFS= read -r rule; do
  i=$((i+1))
  cp /tmp/claude-0/s/186163064272/scratchpad/0030.orig $M
  python3 - "$M" "$rule" <<'PY'
import sys,re
p,rule=sys.argv[1],sys.argv[2]
s=open(p).read()
if rule.startswith('POLICY:'):
    s+=f"\nDROP POLICY {rule[7:]} ON canteiro.composition_calculations;\n"
else:
    pat=re.compile(r"RAISE EXCEPTION USING ERRCODE = '[0-9A-Z]{5}', MESSAGE = '"+re.escape(rule)+"';")
    n=len(pat.findall(s))
    assert n==1,(rule,n)
    s=pat.sub("NULL; -- regra desligada para a prova de falha",s)
open(p,'w').write(s)
PY
  n=$(printf '%02d' $i)
  diff -u /tmp/claude-0/s/186163064272/scratchpad/0030.orig $M > $OUT/$n-variante.diff
  { echo "Regra desligada: $rule"; cargo test --locked -p canteiro-persistence compositions -- --ignored 2>&1 | grep -E "^test |panicked|left:|right:|^test result" ; } > $OUT/$n-resultado.log
  grep -c "FAILED" $OUT/$n-resultado.log >/dev/null || true
done <<'RULES'
Parâmetros publicados não mudam, nem na publicação; crie nova revisão.
Revisão publicada não muda, nem na publicação; crie nova revisão.
Alterações entre composições exigem o nível de isolamento padrão.
Unidade diferente da do item exige conversão registrada.
Composição usada como componente fica na categoria do seu tipo.
A composição não pode depender de si mesma.
Composição só por quem prepara, em nome próprio.
Composição nasce ativa, na versão 1, sem revisão vigente.
Composição usada por outra composição ativa não é arquivada.
Conjunto só por quem prepara, em nome próprio.
O cálculo é registrado só na publicação, por quem publicou.
Preço unitário diferente da política C360-PRECO-1 para estes parâmetros.
A memória do cálculo não corresponde ao custo e ao preço registrados.
A soma das linhas da memória difere do custo direto.
POLICY:pricing_calculation_reviewer
RULES
cp /tmp/claude-0/s/186163064272/scratchpad/0030.orig $M
NOW=$(sha256sum $M | cut -d' ' -f1)
echo "restaurado: $ORIG $NOW" > $OUT/restauracao.txt
[ "$ORIG" = "$NOW" ] && echo IGUAL >> $OUT/restauracao.txt
