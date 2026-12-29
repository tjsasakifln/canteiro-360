import subprocess, shutil, os, sys, hashlib, datetime
ROOT='/home/user/canteiro-360'
OUT=ROOT+'/docs/validacao/issue-022/local/regras-desligadas'
MIG='crates/persistence/migrations/0040_quotations.sql'
DOM='crates/domain/src/quotation.rs'
APP='crates/application/src/auth/organizations/quotations.rs'
P=('persistence',['cargo','test','--locked','-q','-p','canteiro-persistence','--','--ignored','quotations'])
A=('application',['cargo','test','--locked','-q','-p','canteiro-application','--','--ignored','--test-threads=1','quotations_tests'])
cases=[
('D01','atos de cotação fora de orçamento',MIG,"        IF scope_kind IS DISTINCT FROM 'budget' THEN","        IF FALSE THEN",P),
('D02','Conduzir cotação para quem não é orçamentista',MIG,"    IF 'manage_quotation' = ANY(NEW.actions) AND NEW.role <> 'budgeter' THEN","    IF FALSE THEN",P),
('D03','vínculo no orçamento para quem responde por fornecedor',MIG,"       AND canteiro.quotation_responder_on(NEW.tenant_id, NEW.scope_id, NEW.user_id) THEN","       AND FALSE THEN",P),
('D04','fornecedor lê proposta de outro',MIG,"    USING (canteiro.owner_context() OR canteiro.quotation_reader(budget_id) OR canteiro.quotation_own_invitation(invitation_id));","    USING (true);",P),
('D05','fornecedor lê preço interno oculto',MIG,"                       AND q.id = quotation_item_prices.request_id AND NOT q.hide_internal_prices)));","                       AND q.id = quotation_item_prices.request_id)));",P),
('D06','documento de proposta visível fora da cotação',MIG,"    USING (category <> 'proposta' OR canteiro.quotation_actor() IS NULL OR canteiro.quotation_reader(scope_id));","    USING (true);",P),
('D07','trilha de cotação visível a outro fornecedor',MIG,"    USING (action NOT LIKE 'quotation\\_%' OR canteiro.owner_context() OR canteiro.quotation_actor() IS NULL","    USING (true OR canteiro.owner_context() OR canteiro.quotation_actor() IS NULL",P),
('D08','chaves de operação de outro fornecedor',MIG,"    USING (act NOT LIKE 'quotation\\_supplier.%' OR canteiro.owner_context() OR canteiro.quotation_actor() IS NULL","    USING (true OR canteiro.owner_context() OR canteiro.quotation_actor() IS NULL",P),
('D09','quem propôs decide a escolha',MIG,"        IF actor = OLD.proposed_by OR canteiro.quotation_responder(q.id) OR q.state <> 'closed'","        IF canteiro.quotation_responder(q.id) OR q.state <> 'closed'",P),
('D10','alçada da escolha',MIG,"        holder := CASE WHEN NEW.state = 'approved' THEN canteiro.quotation_authority(NEW.tenant_id, NEW.decision_grant_id,\n                      NEW.decision_grant_version, actor, NEW.budget_id, NEW.amount) END;","        holder := CASE WHEN NEW.state = 'approved' THEN actor END;",P),
('D11','proposta depois do prazo',MIG,"        IF NEW.source = 'supplier' AND (actor <> i.responder_id OR clock_timestamp() >= q.deadline_at) THEN","        IF NEW.source = 'supplier' AND (actor <> i.responder_id) THEN",P),
('D12','proposta enviada alterada',MIG,"        PERFORM canteiro.quotation_refuse('Proposta enviada não muda; envie nova versão.');","        RETURN NEW;",P),
('D13','duas escolhas vivas na mesma cotação',MIG,"CREATE UNIQUE INDEX quotation_decisions_live ON canteiro.quotation_decisions(tenant_id, request_id) WHERE state IN ('pending','approved');","CREATE INDEX quotation_decisions_live ON canteiro.quotation_decisions(tenant_id, request_id) WHERE state IN ('pending','approved');",P),
('D14','aprovar com escopo revisto',MIG,"               OR canteiro.quotation_stale(q.tenant_id, q.id) OR p.valid_until < canteiro.quotation_today()","               OR p.valid_until < canteiro.quotation_today()",P),
('A01','omissão sem equalização entra na classificação (domínio)',DOM,"        let equalized_total = if equalized.len() == missing.len() {","        let equalized_total = if true {",A),
('A02','conteúdo das propostas antes do encerramento',APP,"    let sealed = matches!(state, RequestState::Draft | RequestState::Open);","    let sealed = false && matches!(state, RequestState::Draft | RequestState::Open);",A),
('A03','documento de proposta enviado por quem não conduz a cotação','crates/application/src/auth/organizations/documents.rs',"                if proposal {","                if false && proposal {",A),
('A05','proposta registrada com documento que não é de proposta',APP,"                    if !tx.quotation_document(tenant, budget, d).await? || !docs.insert(d) {","                    if !docs.insert(d) {",A),
('D15','convite de outro fornecedor visível',MIG,"    USING (canteiro.owner_context() OR canteiro.quotation_reader(budget_id) OR (responder_id = canteiro.quotation_actor() AND state <> 'withdrawn'));","    USING (true);",P),
('A04','verificação em duas etapas para decidir',APP,"            QuotationCommand::Decide { .. } if !actor.mfa => return Err(mfa_required()),","            QuotationCommand::Decide { .. } if false && !actor.mfa => return Err(mfa_required()),",A),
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
        lines=[l for l in out.splitlines() if l.startswith('test result') or 'panicked at' in l or l.strip().startswith('auth::') or 'quotations' in l and l.strip().startswith('test ') or l.startswith('error')]
        with open(f"{OUT}/{cid}.log",'w') as g:
            g.write(f"{cid}: {desc}\narquivo: {f}\ndesligado: {old!r}\nvirou: {new!r}\ncomando: {' '.join(cmd)}\nrc={p.returncode}\n\n"+"\n".join(lines)+"\n")
        summary.append(f"{cid} {'FALHOU (esperado)' if p.returncode!=0 else 'PASSOU (regra não coberta!)'} rc={p.returncode} {desc}")
    finally:
        # Restaura por cópia e marca a data atual: o cargo recompila com a regra ligada.
        shutil.copy(bak,path)
        os.remove(bak)
        os.utime(path,None)
with open(f"{OUT}/resumo{'-'+'-'.join(only) if only else ''}.txt",'w') as g:
    g.write("Regras desligadas uma de cada vez (issue 22), "+datetime.datetime.now(datetime.timezone.utc).isoformat()+"\n")
    for f in ['crates/persistence/src/quotations_database_tests.rs','crates/application/src/auth/organizations/quotations_tests.rs']:
        g.write(f"sha256 {hashlib.sha256(open(os.path.join(ROOT,f),'rb').read()).hexdigest()}  {f}\n")
    g.write("\n".join(summary)+"\n")
print("\n".join(summary))
