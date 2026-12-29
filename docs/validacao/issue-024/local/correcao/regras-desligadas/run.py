# Prova de regra desligada da correção das revisões 023-fix e 024: cada regra é desligada
# no arquivo, o teste que a cobre roda e falha, e o arquivo é restaurado por cópia.
import hashlib, os, shutil, subprocess, sys, datetime
root = '/home/user/canteiro-360'
out = root + '/docs/validacao/issue-024/local/correcao/regras-desligadas'
bakdir = '/tmp/claude-0/s/186163064272/scratchpad/proofs2'
MIG = 'crates/persistence/migrations/0046_contract_services_review.sql'
CT = 'crates/application/src/auth/organizations/contracts.rs'
CS = 'crates/application/src/auth/organizations/contract_services.rs'
RV = 'crates/application/src/auth/organizations/budgets/review.rs'
HI = 'crates/application/src/auth/organizations/history.rs'
QU = 'crates/application/src/auth/organizations/quotations.rs'
def app(f): return ['cargo', 'test', '--locked', '-p', 'canteiro-application', '--lib', '--', '--ignored', '--test-threads=1', f]
unit = ['cargo', 'test', '--locked', '-p', 'canteiro-application', '--lib', 'proposal_document_title_is_masked']
CAT = 'contract_services_catalog_price'
AGAIN = 'contract_services_base_approved_again'
CHOICE = 'contract_services_choice_with_unquoted'
SUP = 'contract_supplier_choice'
QRF = 'quotation_review_fixes'
DBT = 'contract_services_database'
LOCK = 'contract_formalization_refuses_each_condition_alone'
P = [
 ('K01', 'B1: catálogo só com o preço de referência em toda a cadeia (banco)', MIG,
  "                AND top.origin_unit_price IS NOT NULL AND i.unit_price = top.origin_unit_price\n                AND NOT EXISTS (SELECT 1 FROM chain c WHERE c.origin_unit_price IS NULL OR c.unit_price <> c.origin_unit_price)\n",
  "\n", app(CAT)),
 ('K02', 'Competência da edição lida pela fotografia (banco)', MIG,
  "    USING (canteiro.owner_reads_budget() OR canteiro.catalog_reader());",
  "    USING (canteiro.catalog_reader());", app(CAT)),
 ('K03', 'I1: justificativa escondida de quem só consulta (servidor)', CS,
  "            Some(n) if see_note(s.origin_noted_by) => n.clone(),",
  "            Some(n) if see_note(s.origin_noted_by) || true => n.clone(),", app(CAT)),
 ('K04', 'I2: base vale com o mesmo ato de aprovação da fotografia (banco)', MIG,
  "\n                  OR (w.base_kind = 'budget_revision' AND (SELECT a.act_id FROM canteiro.contract_work_base_acts a\n                        WHERE a.tenant_id = w.tenant_id AND a.contract_work_id = w.id)\n                      IS DISTINCT FROM canteiro.contract_last_approval(w.tenant_id, w.base_id))",
  "", app(AGAIN)),
 ('K05', 'I3: escolha com item não cotado não vira base (banco)', MIG,
  "    IF NEW.base_kind = 'supplier_choice' AND NOT canteiro.contract_choice_complete_value(NEW.tenant_id, NEW.base_id) THEN",
  "    IF false THEN", app(CHOICE)),
 ('K06', 'I3: escolha com item não cotado não vira base (servidor)', CT,
  "if !tx.contract_choice_complete(tenant, base).await? {",
  "if false && !tx.contract_choice_complete(tenant, base).await? {", app(CHOICE)),
 ('K07', 'I-A: escolha ligada a contrato formalizado não fica obsoleta (banco)', MIG,
  "WHEN c.state = 'formalized' AND w.base_kind = 'supplier_choice' THEN",
  "WHEN false THEN", app(SUP)),
 ('K08', 'I-A: revisão de origem da escolha ligada não é desaprovada (banco e servidor)', MIG,
  "        OR EXISTS (SELECT 1 FROM canteiro.contract_works w\n                   JOIN canteiro.contracts c ON c.tenant_id = w.tenant_id AND c.id = w.contract_id\n                   JOIN canteiro.quotation_decisions d",
  "        OR false AND EXISTS (SELECT 1 FROM canteiro.contract_works w\n                   JOIN canteiro.contracts c ON c.tenant_id = w.tenant_id AND c.id = w.contract_id\n                   JOIN canteiro.quotation_decisions d", app(SUP)),
 ('K09', 'I-B: restrição de promoção enquanto a cotação vale, inclusive encerrada (banco e servidor)', MIG,
  "AND i.state <> 'withdrawn' AND q.state IN ('draft','open','closed'))",
  "AND i.state <> 'withdrawn' AND q.state IN ('draft','open'))", app(QRF)),
 ('K10', 'm1: limite de 20 incidências (banco)', MIG,
  "AND s.contract_id = NEW.contract_id AND s.kind = 'incidence') >= 20 THEN",
  "AND s.contract_id = NEW.contract_id AND s.kind = 'incidence') >= 2000 THEN", app(DBT)),
 ('K11', 'm2: autoinclusão com recusa própria (banco)', MIG,
  "    IF NEW.service_id = NEW.incidence_id THEN",
  "    IF false THEN", app(DBT)),
 ('K12', 'm3: trava de base antes da regra da situação (servidor)', RV,
  "if action == ReviewAction::Unapprove && tx.contract_base_locked(tenant, b.id, r.id).await? {",
  "if false && action == ReviewAction::Unapprove && tx.contract_base_locked(tenant, b.id, r.id).await? {", app(LOCK)),
 ('K13', 'm2 (023-fix): maiúsculas e espaços não mudam o escopo (banco)', MIG,
  "|| lower(regexp_replace(btrim(x.description), '\\s+', ' ', 'g')),",
  "|| x.description,", app(QRF)),
 ('K14', 'm6 (023-fix): convites não copiados aparecem na resposta (servidor)', QU,
  "let not_copied = if skipped.is_empty() {",
  "let not_copied = if true {", app(QRF)),
 ('K15', 'm5 (023-fix): título de proposta escondido em conflito e assinatura (servidor)', HI,
  'for key in ["titulo", "arquivo", "documento"] {',
  'for key in ["titulo", "arquivo"] {', unit),
]
only = sys.argv[1:]
env = dict(os.environ, CANTEIRO_TEST_DATABASE_URL='postgres://canteiro_test_admin@127.0.0.1:5432/canteiro_test')
os.makedirs(bakdir, exist_ok=True)
log = open(out + '/registro.txt', 'a')
for pid, desc, f, old, new, cmd in P:
    if only and pid not in only:
        continue
    path = os.path.join(root, f)
    bak = os.path.join(bakdir, pid + '.bak')
    shutil.copy2(path, bak)
    orig = open(path).read()
    assert orig.count(old) == 1, (pid, orig.count(old))
    open(path, 'w').write(orig.replace(old, new))
    hd = hashlib.sha256(open(path, 'rb').read()).hexdigest()
    start = datetime.datetime.now(datetime.UTC).isoformat()
    r = subprocess.run(cmd, cwd=root, env=env, capture_output=True, text=True, timeout=2400)
    txt = r.stdout + r.stderr
    res = [l for l in txt.splitlines() if l.startswith('test result') or 'panicked at' in l
           or l.startswith('error') or l.strip().startswith(('left:', 'right:'))][:6]
    shutil.copy(bak, path)  # restauração por cópia
    ho = hashlib.sha256(open(path, 'rb').read()).hexdigest()
    assert ho == hashlib.sha256(orig.encode()).hexdigest()
    line = (f"{pid} | {desc} | {f} | desligado sha256={hd} | restaurado sha256={ho} | saída={r.returncode} | início {start}\n  "
            + ' '.join(cmd) + "\n  " + "\n  ".join(res) + "\n")
    log.write(line); log.flush(); print(line, flush=True)
