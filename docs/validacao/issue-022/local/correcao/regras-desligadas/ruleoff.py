# Provas de regra desligada da correção das revisões 021-fix e 022.
# Uso: python3 ruleoff.py <issue22|issue21> [IDs...]
import subprocess, shutil, os, sys, hashlib, datetime
ROOT='/home/user/canteiro-360'
MIG='crates/persistence/migrations/0041_quotation_seal_review.sql'
APP='crates/application/src/auth/organizations/quotations.rs'
HIS='crates/application/src/auth/organizations/history.rs'
PAR='crates/application/src/auth/organizations/parties.rs'
PQ=['cargo','test','--locked','-q','-p','canteiro-persistence','--','--ignored','quotations']
AQ=['cargo','test','--locked','-q','-p','canteiro-application','--','--ignored','--test-threads=1','quotations_tests']
HU=['cargo','test','--locked','-q','-p','canteiro-application','--lib','history::unit']
PR=['cargo','test','--locked','-q','-p','canteiro-persistence','--','--ignored','segregation_snapshot']
AR=['cargo','test','--locked','-q','-p','canteiro-application','--','--ignored','--test-threads=1','header_change_between']
sets={
'issue22':(ROOT+'/docs/validacao/issue-022/local/correcao/regras-desligadas',
  ['crates/persistence/src/quotations_database_tests.rs','crates/application/src/auth/organizations/quotations_tests.rs',HIS],[
('E01','lacre das propostas até o encerramento (banco)',MIG,"           OR submitted_by = canteiro.quotation_actor() OR canteiro.quotation_unsealed(tenant_id, request_id));","           OR true);",[PQ]),
('E02','lacre dos documentos de proposta (banco)',MIG,"           OR created_by = canteiro.quotation_actor() OR canteiro.quotation_document_unsealed(tenant_id, id));","           OR true);",[PQ]),
('E03','encerramento só na transição de aberta para em análise (banco)',MIG,"       OR (NEW.closed_at IS DISTINCT FROM OLD.closed_at AND NOT (OLD.state = 'open' AND NEW.state = 'closed')) THEN","       OR FALSE THEN",[PQ]),
('E04','encerramento antecipado só com todos respondidos (banco)',MIG,"           OR (clock_timestamp() < OLD.deadline_at AND canteiro.quotation_unanswered(NEW.tenant_id, NEW.id)) THEN","           OR FALSE THEN",[PQ]),
('E05','fornecedor apto em cada leitura do convite (banco)',MIG,"           OR (responder_id = canteiro.quotation_actor() AND state <> 'withdrawn' AND canteiro.quotation_supplier_ok(budget_id)));","           OR (responder_id = canteiro.quotation_actor() AND state <> 'withdrawn'));",[PQ]),
('E06','quem responde não vira administrador (banco)',MIG,"        IF NEW.role = 'administrator' AND OLD.role IS DISTINCT FROM 'administrator'","        IF FALSE",[PQ]),
('E07','quem responde não recebe permissão de cadastros (banco)',MIG,"    ELSIF NEW.revoked_at IS NULL AND (TG_OP = 'INSERT' OR OLD.revoked_at IS NOT NULL)","    ELSIF FALSE",[PQ]),
('E08','quem responde não vira gestor do orçamento (banco)',MIG,"        IF NEW.inactivated_at IS NULL AND canteiro.quotation_responder_on(NEW.tenant_id, NEW.budget_id, NEW.user_id) THEN","        IF FALSE THEN",[PQ]),
('E09','quem criou, equalizou ou confirmou não decide (banco)',MIG,"        involved := canteiro.quotation_involved(NEW.tenant_id, q.id, OLD.proposed_by);","        involved := ARRAY[OLD.proposed_by];",[PQ]),
('A06','lacre na leitura de quem conduz e de quem aprova (aplicação)',APP,"    let sealed = buyer && request.closed_at.is_none();","    let sealed = false && buyer && request.closed_at.is_none();",[AQ]),
('A07','proposta de convite declinado ou retirado fora do quadro (aplicação)',APP,"                        .is_some_and(|i| i.state == \"invited\")\n            })","                        .is_some()\n            })",[AQ]),
('A08','registro por quem conduz só antes do prazo (aplicação)',APP,"                    .is_some_and(|d| d <= now_before_record)","                    .is_some_and(|d| d <= now_before_record && false)",[AQ]),
('A09','quem conduz não substitui proposta do fornecedor (aplicação)',APP,"                if vigente.is_some_and(|p| p.source == \"supplier\") {","                if false && vigente.is_some_and(|p| p.source == \"supplier\") {",[AQ]),
('A10','quem criou, equalizou ou confirmou não decide (aplicação)',APP,"                involved.extend(acted.iter().copied());","                let _ = &acted;",[AQ]),
('A11','nova rodada não anula escolha aprovada com o escopo igual (aplicação)',APP,"                if !l.stale && l.decisions.iter().any(|d| d.state == \"approved\") {","                if false && !l.stale && l.decisions.iter().any(|d| d.state == \"approved\") {",[AQ]),
('A12','permissão de cadastros recusada com motivo a quem responde (aplicação)',PAR,"                if *granted && tx.quotation_responder_live(tenant, user).await? {","                if false && *granted && tx.quotation_responder_live(tenant, user).await? {",[AQ]),
('H01','toda ação de cotação classificada no histórico',HIS,"    (\"quotation_declined\", \"Fornecedor declinou do convite\"),\n","",[HU]),
('H02','motivo de cotação oculto a quem não registrou',HIS,"        } else if event.action.starts_with(\"quotation_\")\n            && !reader.full","        } else if event.action.starts_with(\"quotation_\")\n            && false\n            && !reader.full",[HU]),
]),
'issue21':(ROOT+'/docs/validacao/issue-021/local/correcao2/regras-desligadas',
  ['crates/persistence/src/budget_reviews_database_tests.rs','crates/application/src/auth/organizations/budget_reviews_tests.rs',HIS],[
('B05','cabeçalho conta desde a aprovação anterior, não desde a criação (banco e aplicação)',MIG,"'-infinity'::timestamptz)\n","'-infinity'::timestamptz) AND s.last_at >= r.created_at\n",[PR,AR]),
('B06','lista de autores do cabeçalho só para quem lê o orçamento (banco)',MIG,"    USING (canteiro.owner_context() OR (tenant_id, budget_id) IN (SELECT b.tenant_id, b.id FROM canteiro.budgets b));","    USING (true);",[PR]),
('H03','confirmação de desaprovação classificada e mascarada no histórico',HIS,"    (\n        \"budget_revision_unapproval_signed\",","    (\n        \"budget_revision_unapproval_signed_x\",",[HU]),
]),
}
which=sys.argv[1]; only=sys.argv[2:]
OUT,tests,cases=sets[which]
summary=[]
for cid,desc,f,old,new,cmds in cases:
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
        rcs=[]; text=f"{cid}: {desc}\narquivo: {f}\ndesligado: {old!r}\nvirou: {new!r}\n"
        for cmd in cmds:
            p=subprocess.run(cmd,cwd=ROOT,env=env,capture_output=True,text=True,timeout=3600)
            out=p.stdout+p.stderr
            lines=[l for l in out.splitlines() if l.startswith('test result') or 'panicked at' in l or l.startswith('error') or 'left:' in l or 'right:' in l or 'FAILED' in l]
            text+=f"\ncomando: {' '.join(cmd)}\nrc={p.returncode}\n"+"\n".join(lines[:40])+"\n"
            rcs.append(p.returncode)
        open(f"{OUT}/{cid}.log",'w').write(text)
        ok=any(r!=0 for r in rcs)
        summary.append(f"{cid} {'FALHOU (esperado)' if ok else 'PASSOU (regra não coberta!)'} rc={rcs} {desc}")
    finally:
        # Restaura por cópia e marca a data atual: o cargo recompila com a regra ligada.
        shutil.copy(bak,path)
        os.remove(bak)
        os.utime(path,None)
with open(f"{OUT}/resumo{'-'+'-'.join(only) if only else ''}.txt",'w') as g:
    g.write(f"Regras desligadas uma de cada vez ({which}), "+datetime.datetime.now(datetime.timezone.utc).isoformat()+"\n")
    for f in tests:
        g.write(f"sha256 {hashlib.sha256(open(os.path.join(ROOT,f),'rb').read()).hexdigest()}  {f}\n")
    g.write("\n".join(summary)+"\n")
print("\n".join(summary))
