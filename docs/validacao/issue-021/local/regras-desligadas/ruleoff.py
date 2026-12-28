import subprocess, shutil, os, sys, hashlib, datetime
ROOT='/home/user/canteiro-360'
OUT=ROOT+'/docs/validacao/issue-021/local/regras-desligadas'
MIG='crates/persistence/migrations/0038_budget_approval.sql'
DOM='crates/domain/src/budget_review.rs'
REV='crates/application/src/auth/organizations/budgets/review.rs'
P=('persistence',['cargo','test','--locked','-q','-p','canteiro-persistence','--','--ignored','reviews'])
A=('application',['cargo','test','--locked','-q','-p','canteiro-application','--','--ignored','--test-threads=1','budget_reviews_tests'])
cases=[
('D01','situação muda sem o ato registrado',MIG,"           OR NOT EXISTS (SELECT 1 FROM canteiro.budget_review_acts a WHERE a.tenant_id = NEW.tenant_id\n               AND a.revision_id = NEW.id AND a.action = act","           OR FALSE AND NOT EXISTS (SELECT 1 FROM canteiro.budget_review_acts a WHERE a.tenant_id = NEW.tenant_id\n               AND a.revision_id = NEW.id AND a.action = act",P),
('D02','ato sem autor ou em nome de outra pessoa',MIG,"    IF actor IS NULL OR NEW.actor_id IS DISTINCT FROM actor THEN","    IF FALSE THEN",P),
('D03','transição muda o horário da planilha junto',MIG,"           OR NEW.version <> OLD.version + 1 OR NEW.updated_at IS DISTINCT FROM OLD.updated_at\n","           OR NEW.version <> OLD.version + 1\n",P),
('D04','finalizar sem Conferir orçamento',MIG,"        IF NOT canteiro.budget_grant(NEW.budget_id, 'review_budget') THEN","        IF FALSE THEN",P),
('D05','finalizar com pendência',MIG,"        IF NOT canteiro.budget_revision_complete(NEW.tenant_id, NEW.budget_id, NEW.revision_id) THEN\n            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A conferência tem pendências que impedem finalizar.';","        IF FALSE THEN\n            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A conferência tem pendências que impedem finalizar.';",P),
('D06','pessoa impedida assina',MIG,"    IF actor = ANY(impeded) OR holder = ANY(impeded) THEN","    IF FALSE THEN",P),
('D07','aprovar sem a quantidade de aprovações',MIG,"    IF signers < needed THEN","    IF FALSE THEN",P),
('D08','resumo SHA-256 diferente da fotografia',MIG,"    IF NEW.snapshot_sha256 IS DISTINCT FROM encode(sha256(convert_to(NEW.snapshot, 'UTF8')), 'hex') THEN","    IF FALSE THEN",P),
('D09','desaprovar vinculada',MIG,"        IF r.contract_linked THEN\n            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A revisão vinculada a contrato não é desaprovada.';","        IF FALSE THEN\n            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A revisão vinculada a contrato não é desaprovada.';",P),
('D10','atos alterados ou apagados',MIG,"    IF TG_OP <> 'INSERT' THEN\n        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Os atos da conferência e da aprovação são definitivos.';\n    END IF;","    IF TG_OP = 'DELETE' THEN RETURN OLD; END IF;\n    IF TG_OP <> 'INSERT' THEN RETURN NEW; END IF;",P),
('D11','trava da referência durante a aprovação',MIG,"    SELECT pg_advisory_xact_lock(","    SELECT pg_advisory_xact_lock_shared(",P),
('D12','assinar sem regra de aprovação',MIG,"    IF NOT FOUND OR p.version IS DISTINCT FROM NEW.policy_version THEN","    IF p.version IS DISTINCT FROM NEW.policy_version AND FOUND THEN",P),
('A01','prévia diferente do clique',REV,"            if review.hash != review_hash.trim() {","            if false && review.hash != review_hash.trim() {",A),
('A02','verificação em duas etapas para aprovar',REV,"        ReviewStep::Approve { .. } | ReviewStep::Unapprove { .. } if !actor.mfa => {","        ReviewStep::Approve { .. } | ReviewStep::Unapprove { .. } if false && !actor.mfa => {",A),
('A03','segregação na aplicação',REV,"            proposer,\n            people,\n            Money::new(review.total)","            Uuid::new_v4(),\n            vec![],\n            Money::new(review.total)",A),
('A04','quantidade zero impede finalizar',DOM,"        facts.items.iter().filter(|i| i.quantity_zero).collect(),","        facts.items.iter().filter(|i| i.quantity_zero && false).collect(),",A),
('A05','ART pendente impede aprovar',DOM,"        .filter(|t| t.pending && !t.at_finalize)","        .filter(|t| t.pending && !t.at_finalize && false)",A),
('A06','mudança depois da finalização impede aprovar',DOM,"    if !facts.changed_since_finalize.is_empty() {","    if false && !facts.changed_since_finalize.is_empty() {",A),
('A07','vinculada não se desaprova (domínio)',DOM,"        (ReviewAction::Unapprove, S::Approved) if contract_linked => {","        (ReviewAction::Unapprove, S::Approved) if false && contract_linked => {",A),
]
only=sys.argv[1:] 
summary=[]
for cid,desc,f,old,new,(pkg,cmd) in cases:
    if only and cid not in only: continue
    path=os.path.join(ROOT,f)
    src=open(path).read()
    if src.count(old)!=1:
        summary.append(f"{cid} ERRO: trecho não encontrado uma vez ({src.count(old)})"); continue
    bak=path+'.bak-ruleoff'
    shutil.copy(path,bak)
    try:
        open(path,'w').write(src.replace(old,new))
        env=dict(os.environ)
        env['CANTEIRO_TEST_DATABASE_URL']='postgres://canteiro_test_admin@127.0.0.1:5432/canteiro_test'
        p=subprocess.run(cmd,cwd=ROOT,env=env,capture_output=True,text=True,timeout=2400)
        out=p.stdout+p.stderr
        lines=[l for l in out.splitlines() if l.startswith('test result') or 'panicked at' in l or l.strip().startswith('auth::') or l.strip().startswith('database_tests::') or l.startswith('error')]
        with open(f"{OUT}/{cid}.log",'w') as g:
            g.write(f"{cid}: {desc}\narquivo: {f}\ndesligado: {old!r}\nvirou: {new!r}\ncomando: {' '.join(cmd)}\nrc={p.returncode}\n\n"+"\n".join(lines)+"\n")
        summary.append(f"{cid} {'FALHOU (esperado)' if p.returncode!=0 else 'PASSOU (regra não coberta!)'} rc={p.returncode} {desc}")
    finally:
        shutil.move(bak,path)
        # Data atual: sem isso o cargo considera o arquivo restaurado mais antigo que a compilação
        # e reaproveita o binário com a regra desligada.
        os.utime(path,None)
with open(f"{OUT}/resumo{'-'+'-'.join(only) if only else ''}.txt",'w') as g:
    g.write("Regras desligadas uma de cada vez (issue 21), "+datetime.datetime.utcnow().isoformat()+"Z\n")
    for f in ['crates/persistence/src/budget_reviews_database_tests.rs','crates/application/src/auth/organizations/budget_reviews_tests.rs']:
        g.write(f"sha256 {hashlib.sha256(open(os.path.join(ROOT,f),'rb').read()).hexdigest()}  {f}\n")
    g.write("\n".join(summary)+"\n")
print("\n".join(summary))
