# Provas de regra desligada da correção da revisão da issue 21: cada regra nova é
# desligada sozinha, os testes rodam, e o arquivo é restaurado por cópia (data nova, para
# a compilação seguinte não reaproveitar o binário com a regra desligada).
import subprocess, shutil, os, sys, hashlib, datetime
ROOT='/home/user/canteiro-360'
OUT=ROOT+'/docs/validacao/issue-021/local/correcao/regras-desligadas'
MIG='crates/persistence/migrations/0039_budget_approval_review.sql'
PER='crates/persistence/src/budget_reviews.rs'
REV='crates/application/src/auth/organizations/budgets/review.rs'
INB='crates/application/src/auth/organizations/inbox.rs'
P=('persistence',['cargo','test','--locked','-q','-p','canteiro-persistence','--','--ignored','reviews'])
A=('application',['cargo','test','--locked','-q','-p','canteiro-application','--','--ignored','--test-threads=1','budget_reviews_tests'])
cases=[
('N01','I1: cabeçalho alterado não entra na lista',MIG,"    PERFORM canteiro.note_budget_scope_editor(NEW.tenant_id, NEW.id, NEW.updated_by, 'header');","    NULL;",P),
('N02','I1: quem alterou cabeçalho ou responsabilidade técnica não conta como autor',MIG,"            WHERE s.tenant_id = p_tenant AND s.budget_id = p_budget AND s.last_at >= r.created_at","            WHERE FALSE",P),
('N03','I2: quem alterou finaliza',MIG,"            IF actor = ANY(impeded) THEN\n                RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Quem alterou a revisão","            IF FALSE THEN\n                RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Quem alterou a revisão",P),
('N04','B1: desaprovar sem alçada para o total aprovado',MIG,"               AND g.id = NEW.grant_id AND g.max_amount >= ap.total) THEN","               AND g.id = NEW.grant_id) THEN",P),
('N05','B1: pessoa impedida desaprova',MIG,"        IF actor = ANY(impeded) OR holder = ANY(impeded) THEN\n            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Quem alterou ou finalizou a revisão, ou está ligado por delegação a essa pessoa, não a desaprova.';","        IF FALSE THEN\n            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Quem alterou ou finalizou a revisão, ou está ligado por delegação a essa pessoa, não a desaprova.';",P),
('N06','B1: uma pessoa desaprova o que duas aprovaram',MIG,"        IF canteiro.budget_independent_count(signer_ids, holder_ids) < needed THEN\n            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Faltam confirmações","        IF FALSE THEN\n            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Faltam confirmações",P),
('N07','B1: titular e delegado confirmam duas vezes',MIG,"                   AND (a.authority_holder = holder OR a.actor_id = actor)) THEN","                   AND a.actor_id = actor) THEN",P),
('N08','M1: desaprovar com outra revisão em preparação ou mais recente aprovada',MIG,"        IF EXISTS (SELECT 1 FROM canteiro.budget_revisions x WHERE x.tenant_id = NEW.tenant_id","        IF FALSE AND EXISTS (SELECT 1 FROM canteiro.budget_revisions x WHERE x.tenant_id = NEW.tenant_id",P),
('N09','M2: assinatura de membro inativo conta para aprovar',MIG,"                AND m.active AND (m.valid_until IS NULL OR m.valid_until > clock_timestamp())\n            WHERE a.tenant_id = NEW.tenant_id AND a.revision_id = NEW.revision_id","                AND TRUE\n            WHERE a.tenant_id = NEW.tenant_id AND a.revision_id = NEW.revision_id",P),
('N10','I3: total da fotografia',MIG,"       OR (snap#>>'{conteudo,servicos,total}')::numeric IS DISTINCT FROM revision_total\n","",P),
('N11','I3: responsável técnico da fotografia',MIG,"       OR snap#>>'{conteudo,responsavel,id}' IS DISTINCT FROM professional::text\n","",P),
('N12','I3: cronograma da fotografia',MIG,"       OR snap#>>'{conteudo,cronograma,inicio}' IS DISTINCT FROM sc.start_date::text\n","",P),
('N13','I3: revisão da fotografia',MIG,"       OR snap#>>'{conteudo,revisao,revisao_id}' IS DISTINCT FROM NEW.revision_id::text\n","",P),
('N14','I3: aprovações exigidas da fotografia',MIG,"       OR snap#>>'{aprovacao,aprovacoes_exigidas}' IS DISTINCT FROM needed::text THEN","       THEN",P),
('B01','I2 na aplicação: quem alterou finaliza',REV,"                if Box::pin(finalize_conflict(\n                    tx,","                if false && Box::pin(finalize_conflict(\n                    tx,",A),
('B02','M1 na aplicação: revisão antiga desaprovada',REV,"    review_rules::unapprove_allowed(r.sequence, &others)\n        .map_err(","    review_rules::unapprove_allowed(1, &[])\n        .map_err(",A),
('B03','B1 na aplicação: desaprovar sem segregação',REV,"            approvals_above_threshold: required,\n            segregate_proposer: segregates(rule),","            approvals_above_threshold: required,\n            segregate_proposer: false,",A),
('B04','B1 na aplicação: desaprovar com uma pessoa',REV,"    if u.authority.valid_with_mine < u.required {","    if false && u.authority.valid_with_mine < u.required {",A),
('B05','B1: pedido de confirmação não vai para a caixa de pendências',INB,"    excluded.truncate(50);\n    raise(\n        tx,\n        tenant,\n        &Duty {\n            duty_key: format!(\"budget_unapproval:{approval}:confirm\"),","    excluded.truncate(50);\n    let people = BTreeSet::<Uuid>::new();\n    raise(\n        tx,\n        tenant,\n        &Duty {\n            duty_key: format!(\"budget_unapproval:{approval}:confirm\"),",A),
('B06','I1 na aplicação: autores do cabeçalho fora do impedimento',PER,"unnest(canteiro.budget_revision_authors(r.tenant_id, r.budget_id, r.id))","unnest(ARRAY(SELECT e.user_id FROM canteiro.budget_revision_editors e WHERE e.tenant_id = r.tenant_id AND e.revision_id = r.id))",A),
]
only=sys.argv[1:]
summary=[]
for cid,desc,f,old,new,(pkg,cmd) in cases:
    if only and cid not in only: continue
    path=os.path.join(ROOT,f)
    src=open(path).read()
    if src.count(old)!=1:
        summary.append(f"{cid} ERRO: trecho não encontrado uma vez ({src.count(old)})"); print(summary[-1], flush=True); continue
    bak=OUT+'/'+os.path.basename(path)+'.original'
    shutil.copyfile(path,bak)
    try:
        open(path,'w').write(src.replace(old,new))
        env=dict(os.environ)
        env['CANTEIRO_TEST_DATABASE_URL']='postgres://canteiro_test_admin@127.0.0.1:5432/canteiro_test'
        p=subprocess.run(cmd,cwd=ROOT,env=env,capture_output=True,text=True,timeout=2400)
        out=p.stdout+p.stderr
        lines=[l for l in out.splitlines() if l.startswith('test result') or 'panicked at' in l or 'assertion' in l or l.strip().startswith('left') or l.strip().startswith('right') or l.strip().startswith('auth::') or l.strip().startswith('database_tests::') or l.startswith('error')]
        with open(f"{OUT}/{cid}.log",'w') as g:
            g.write(f"{cid}: {desc}\narquivo: {f}\ndesligado: {old!r}\nvirou: {new!r}\ncomando: {' '.join(cmd)}\nrc={p.returncode}\n\n"+"\n".join(l[:600] for l in lines)+"\n")
        summary.append(f"{cid} {'FALHOU (esperado)' if p.returncode!=0 else 'PASSOU (regra não coberta!)'} rc={p.returncode} {desc}")
        print(summary[-1], flush=True)
    finally:
        # Cópia, não movimento: o arquivo restaurado recebe a data atual.
        shutil.copyfile(bak,path)
        os.remove(bak)
        assert open(path).read()==src
with open(f"{OUT}/resumo{'-'+'-'.join(only) if only else ''}.txt",'w') as g:
    g.write("Regras desligadas uma de cada vez (correção da revisão da issue 21), "+datetime.datetime.now(datetime.timezone.utc).isoformat()+"\n")
    for f in ['crates/persistence/src/budget_reviews_database_tests.rs','crates/application/src/auth/organizations/budget_reviews_tests.rs']:
        g.write(f"sha256 {hashlib.sha256(open(os.path.join(ROOT,f),'rb').read()).hexdigest()}  {f}\n")
    g.write("\n".join(summary)+"\n")
print("\n".join(summary))
