# Provas de regra desligada da correção da revisão (issues 22 e 23). Cada caso desliga uma
# linha que decide, roda os testes que a cobrem, guarda o resultado e o SHA-256 do arquivo
# desligado, e restaura o arquivo por cópia, com data nova para o cargo recompilar.
# Uso: python3 ruleoff.py <saida> [IDs...]
import subprocess, shutil, os, sys, hashlib, datetime
ROOT='/home/user/canteiro-360'
M43='crates/persistence/migrations/0043_contract_quotation_review.sql'
M44='crates/persistence/migrations/0044_quotation_scope_signature.sql'
MIGRS='crates/persistence/src/migration.rs'
APP='crates/application/src/auth/organizations/contracts.rs'
QAPP='crates/application/src/auth/organizations/quotations.rs'
REV='crates/application/src/auth/organizations/budgets/review.rs'
HIS='crates/application/src/auth/organizations/history.rs'
QPER='crates/persistence/src/quotations.rs'
TESTS=['crates/application/src/auth/organizations/contracts_review_tests.rs',
       'crates/application/src/auth/organizations/contracts_tests.rs',
       'crates/application/src/auth/organizations/quotations_tests.rs']
def t(f):
    return ['cargo','test','--locked','-q','-p','canteiro-application','--','--ignored','--test-threads=1',f]
REVIEW=t('contracts_review_tests')
CT=t('contracts_tests::contract_draft_values')
QREC=t('quotations_tests::buyer_records_a_received_proposal')
CT2=t('contracts_tests::contract_supplier_choice')
CONTRACT=[
('R01','opções de base só para gestor do contrato (banco, I1)',M43,"      AND canteiro.contract_manager(p_contract)","      AND true",[REVIEW]),
('R02','conferência do contrato só para quem tem vínculo (banco, I1)',M43,"    SELECT s.ok AND canteiro.contract_ready(p_tenant, p_contract), s.ok AND canteiro.contract_bases_current(p_tenant, p_contract),\n        s.ok AND EXISTS","    SELECT canteiro.contract_ready(p_tenant, p_contract), canteiro.contract_bases_current(p_tenant, p_contract),\n        EXISTS",[REVIEW]),
('R03','pessoas da escolha só para quem gere ou formaliza (banco, I1)',M43,"    WHERE canteiro.contract_actor_on(p_tenant, p_contract)","    WHERE true",[CT2]),
('R04','contrato operável só responde a quem tem vínculo (banco, I1)',M43,"    SELECT canteiro.contract_caller(p_tenant, p_contract)\n       AND EXISTS (SELECT 1 FROM canteiro.contracts c WHERE c.tenant_id = p_tenant AND c.id = p_contract AND c.state = 'formalized')","    SELECT true\n       AND EXISTS (SELECT 1 FROM canteiro.contracts c WHERE c.tenant_id = p_tenant AND c.id = p_contract AND c.state = 'formalized')",[CT]),
('R05','funções internas sem execução pelo papel de execução (I1)',MIGRS,"canteiro.contract_choices_fit(uuid, uuid, text, uuid) FROM {role};","canteiro.contract_choices_fit(uuid, uuid, text, uuid) FROM {role}; GRANT EXECUTE ON FUNCTION canteiro.contract_refuse(text), canteiro.contract_manager(uuid), canteiro.contract_base_amount(uuid, text, uuid, uuid, uuid) TO {role};",[REVIEW]),
('R06','alçada do vínculo e da origem (banco, I2 e M5)',M43,"PERFORM canteiro.contract_refuse('A alçada do vínculo usado","PERFORM length('A alçada do vínculo usado",[REVIEW]),
('R07','quem participou não formaliza (banco, I2)',M43,"PERFORM canteiro.contract_refuse('Quem editou, gere ou enviou o contrato, propôs","PERFORM length('Quem editou, gere ou enviou o contrato, propôs",[REVIEW]),
('R08','ligação por delegação impede formalizar (banco, I2)',M43,"PERFORM canteiro.contract_refuse('Quem está ligado por delegação","PERFORM length('Quem está ligado por delegação",[REVIEW]),
('R09','quem registrou a assinatura não formaliza (banco, M2)',M43,"                || canteiro.contract_signers(NEW.tenant_id, NEW.id)\n","",[REVIEW]),
('R10','base de contrato formalizado não é desfeita (banco, I3)',M43,"WHERE w.tenant_id = NEW.tenant_id AND w.base_id = base AND c.state = 'formalized') THEN","WHERE w.tenant_id = NEW.tenant_id AND w.base_id = base AND c.state = 'formalized' AND false) THEN",[REVIEW]),
('R11','desaprovação recusada antes do ato (aplicação, I3)',REV,"    if action == ReviewAction::Unapprove && tx.contract_base_locked(tenant, b.id, r.id).await? {","    if false && action == ReviewAction::Unapprove && tx.contract_base_locked(tenant, b.id, r.id).await? {",[REVIEW]),
('R12','limite de 99.999 códigos por ano (banco, I7)',M43,"            WHERE canteiro.contract_sequences.last < 99999","            WHERE true",[REVIEW]),
('R13','administrador só indica gestor sem gestor efetivo (aplicação, I4)',APP,"        can_add_manager: add_manager && instrument != InstrumentState::Discarded,","        can_add_manager: true,",[REVIEW]),
('R14','motivos só para quem gere ou formaliza na ficha (aplicação, M1)',APP,"    let see_reasons = full || me.manage || me.formalize;","    let see_reasons = true;",[REVIEW]),
('R15','motivos de contrato para quem gere ou formaliza no histórico (aplicação, M1)',HIS,"        event.action.starts_with(\"contract_\")\n            && event","        false\n            && event",[REVIEW]),
('R16','teto do valor com mensagem própria (aplicação, M3)',APP,"    if whole.chars().all(|c| c.is_ascii_digit()) && whole.trim_start_matches('0').len() > 18 {","    if false {",[REVIEW]),
('R17','motivo da devolução e autoria do envio fixos no rascunho (banco, M4)',M43,"PERFORM canteiro.contract_refuse('Motivo da devolução e autoria","PERFORM length('Motivo da devolução e autoria",[REVIEW]),
]
QUOTE=[
('Q01','proposta registrada não conta como resposta (banco, I-1)',M43,"                      AND x.source = 'supplier'))","                      ))",[QREC]),
('Q02','quem registrou proposta está envolvido (banco, I-2)',M43,"        UNION SELECT r.submitted_by FROM canteiro.quotation_receipts(p_request) r WHERE r.source = 'buyer'\n","",[REVIEW]),
('Q03','restrição de promoção termina no encerramento (banco, I-3)',M43,"          AND i.state = 'invited' AND q.state IN ('draft','open'))","          AND i.state = 'invited' AND q.state IN ('draft','open','closed'))",[REVIEW]),
('Q04','nova rodada sem mudança de conteúdo não anula a escolha (aplicação, I-4)',QAPP,"                if approved.is_some()\n                    && tx\n                        .quotation_scope_signature","                if false\n                    && tx\n                        .quotation_scope_signature",[REVIEW]),
('Q05','anulação no banco só com conteúdo diferente (banco, I-4)',M44,"                              AND canteiro.quotation_scope_signature(q.tenant_id, q.id, n.revision_id)\n                                  <> canteiro.quotation_scope_signature(q.tenant_id, q.id, NULL)","",[REVIEW]),
('Q06','datas de abertura e encerramento só pelo banco (banco, m1)',M43,"        PERFORM canteiro.quotation_refuse('Abertura e encerramento só são gravados","        PERFORM length('Abertura e encerramento só são gravados",[REVIEW]),
('Q07','convite recusado na nova rodada não aborta a transação (persistência)',QPER,"        let end = if result == Saved::Done {","        let end = if true {",[REVIEW]),
]
out=sys.argv[1]; only=sys.argv[2:]
cases=CONTRACT if 'issue-023' in out else QUOTE
summary=[]; disabled=[]
for cid,desc,f,old,new,cmds in cases:
    if only and cid not in only: continue
    path=os.path.join(ROOT,f)
    src=open(path).read()
    if src.count(old)!=1:
        summary.append(f"{cid} ERRO: trecho não encontrado uma vez ({src.count(old)})"); continue
    bak=path+'.bak-ruleoff'
    shutil.copy(path,bak)
    try:
        changed=src.replace(old,new)
        open(path,'w').write(changed)
        sha=hashlib.sha256(changed.encode()).hexdigest()
        disabled.append(f"{cid} desligado sha256 {sha}  {f}")
        env=dict(os.environ)
        env['CANTEIRO_TEST_DATABASE_URL']='postgres://canteiro_test_admin@127.0.0.1:5432/canteiro_test'
        rcs=[]; text=f"{cid}: {desc}\narquivo: {f}\nsha256 do arquivo desligado: {sha}\ndesligado: {old!r}\nvirou: {new!r}\n"
        for cmd in cmds:
            p=subprocess.run(cmd,cwd=ROOT,env=env,capture_output=True,text=True,timeout=3600)
            o=p.stdout+p.stderr
            lines=[l for l in o.splitlines() if l.startswith('test result') or 'panicked at' in l or l.startswith('error') or 'left:' in l or 'right:' in l or 'FAILED' in l or 'devia recusar' in l or ': 4' in l]
            text+=f"\ncomando: {' '.join(cmd)}\nrc={p.returncode}\n"+"\n".join(lines[:40])+"\n"
            rcs.append(p.returncode)
        open(f"{out}/{cid}.log",'w').write(text)
        ok=any(r!=0 for r in rcs)
        summary.append(f"{cid} {'FALHOU (esperado)' if ok else 'PASSOU (regra não coberta!)'} rc={rcs} {desc}")
    finally:
        shutil.copy(bak,path)
        os.remove(bak)
        os.utime(path,None)
with open(f"{out}/resumo{'-'+'-'.join(only) if only else ''}.txt",'w') as g:
    g.write("Regras desligadas uma de cada vez, "+datetime.datetime.now(datetime.timezone.utc).isoformat()+"\n")
    for f in TESTS:
        g.write(f"sha256 final {hashlib.sha256(open(os.path.join(ROOT,f),'rb').read()).hexdigest()}  {f}\n")
    for f in sorted({c[2] for c in cases}):
        g.write(f"sha256 final {hashlib.sha256(open(os.path.join(ROOT,f),'rb').read()).hexdigest()}  {f}\n")
    g.write("\n".join(disabled)+"\n")
    g.write("\n".join(summary)+"\n")
print("\n".join(summary))
