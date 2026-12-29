import hashlib, os, shutil, subprocess, sys, json, datetime
root='/home/user/canteiro-360'
out=root+'/docs/validacao/issue-024/local/regras-desligadas'
os.makedirs(out, exist_ok=True)
MIG='crates/persistence/migrations/0045_contract_services.sql'
DOM='crates/domain/src/contract_services.rs'
APP='crates/application/src/auth/organizations/contracts.rs'
dom=['cargo','test','--locked','-p','canteiro-domain','--lib','contract_services']
def app(f): return ['cargo','test','--locked','-p','canteiro-application','--lib','--','--ignored','--test-threads=1',f]
T1='contract_services_snapshot'; T2='contract_services_database'
P=[
 ('C1','Incidência truncada em 2 casas (cálculos 5.1)',DOM,'.truncate(2)?;','.truncate(6)?;',dom),
 ('C2','A própria incidência não entra na base',DOM,'if r.included.contains(&r.id) || r.excluded.contains(&r.id) {','if false {',dom),
 ('C3','Inclusões sem ciclo (ordem topológica)',DOM,'            return Err(ServiceError::Cycle);','            break;',dom),
 ('C4','Rateio soma exatamente 100%',DOM,'if total != whole(100) {','if total.is_zero() {',dom),
 ('C5','Dimensões somam só na mesma unidade',DOM,'let e = out.entry(u.symbol()).or_insert(ExactDecimal::ZERO);','let e = out.entry("").or_insert(ExactDecimal::ZERO);',dom),
 ('C6','Preço digitado exige justificativa (servidor)',DOM,'Some("manual") => !noted,','Some("manual") => false,',dom),
 ('S1','Banco: item com preço só pela fotografia',MIG,"            PERFORM canteiro.contract_refuse('Item contratado com preço vem só da base incluída no rascunho; não é digitado.');","            NULL;",app(T2)),
 ('S2','Banco: sem unidade, preço ou origem não formaliza',MIG,"AND NOT EXISTS (SELECT 1 FROM s WHERE s.kind = 'priced' AND (s.unit IS NULL OR s.unit_price IS NULL\n            OR s.source_origin IS NULL OR (s.source_origin = 'manual' AND s.origin_note IS NULL)))","AND true",app(T2)),
 ('S3','Banco: ciclo de incidências recusado',MIG,"IF NEW.entry_kind = 'incidence' AND canteiro.contract_incidence_cycle(i.tenant_id, i.contract_id, i.id, NEW.service_id) THEN","IF false THEN",app(T2)),
 ('S4','Banco: leitura só com Consultar no contrato',MIG,"CREATE POLICY contract_reader ON canteiro.contract_services AS RESTRICTIVE FOR SELECT\n    USING (canteiro.owner_context() OR canteiro.budget_grant(contract_id, 'view'));","CREATE POLICY contract_reader ON canteiro.contract_services AS RESTRICTIVE FOR SELECT\n    USING (true);",app(T2)),
 ('S5','Banco: conferência só a quem tem vínculo',MIG,"FROM (SELECT canteiro.contract_caller(p_tenant, p_contract) AS ok) s\n$$;\nREVOKE ALL ON FUNCTION canteiro.contract_service_checks","FROM (SELECT true AS ok) s\n$$;\nREVOKE ALL ON FUNCTION canteiro.contract_service_checks",app(T2)),
 ('S6','Banco: revisão marcada como vinculada na formalização',MIG,"WHERE r.tenant_id = NEW.tenant_id AND NOT r.contract_linked AND r.id IN (","WHERE r.tenant_id = NEW.tenant_id AND false AND r.id IN (",app(T1)),
 ('S7','Servidor: serviços só mudam no rascunho',APP,"            draft_only()?;\n            return self\n                .contract_services_apply","            return self\n                .contract_services_apply",app(T1)),
]
only=sys.argv[1:]
env=dict(os.environ, CANTEIRO_TEST_DATABASE_URL='postgres://canteiro_test_admin@127.0.0.1:5432/canteiro_test')
log=open(out+'/registro.txt','a')
for pid,desc,f,old,new,cmd in P:
    if only and pid not in only: continue
    path=os.path.join(root,f); bak='/tmp/claude-0/s/186163064272/scratchpad/proofs/'+pid+'.bak'
    shutil.copy2(path,bak)
    orig=open(path).read(); assert orig.count(old)==1,(pid,orig.count(old))
    open(path,'w').write(orig.replace(old,new))
    hd=hashlib.sha256(open(path,'rb').read()).hexdigest()
    r=subprocess.run(cmd,cwd=root,env=env,capture_output=True,text=True,timeout=1800)
    txt=r.stdout+r.stderr
    res=[l for l in txt.splitlines() if l.startswith('test result') or 'panicked at' in l or l.startswith('error')][:4]
    shutil.copy(bak,path)  # restauração por cópia (nova data de modificação)
    ho=hashlib.sha256(open(path,'rb').read()).hexdigest()
    assert ho==hashlib.sha256(orig.encode()).hexdigest()
    line=f"{pid} | {desc} | {f} | desligado sha256={hd} | restaurado sha256={ho} | saída={r.returncode} | {datetime.datetime.now(datetime.UTC).isoformat()}\n  " + "\n  ".join(res)+"\n"
    log.write(line); log.flush(); print(line)
