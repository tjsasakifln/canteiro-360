# Provas de regra desligada da issue 23 (contratos). Cada caso desliga uma linha que decide,
# roda os testes que a cobrem, registra o resultado e restaura o arquivo por cópia, com data
# nova para o cargo recompilar. Uso: python3 ruleoff.py [IDs...]
import subprocess, shutil, os, sys, hashlib, datetime
ROOT='/home/user/canteiro-360'
OUT=ROOT+'/docs/validacao/issue-023/local/regras-desligadas'
MIG='crates/persistence/migrations/0042_contracts.sql'
APP='crates/application/src/auth/organizations/contracts.rs'
HIS='crates/application/src/auth/organizations/history.rs'
TESTS=['crates/application/src/auth/organizations/contracts_tests.rs',HIS]
AT=['cargo','test','--locked','-q','-p','canteiro-application','--','--ignored','--test-threads=1','contracts_tests']
HU=['cargo','test','--locked','-q','-p','canteiro-application','--lib','history::unit']
def off(msg):
    # A recusa vira uma expressão sem efeito: a instrução passa a ser aceita.
    return ("PERFORM canteiro.contract_refuse('"+msg, "PERFORM length('"+msg)
cases=[
('D01','criar contrato exige Gerir contrato na referência (banco)',MIG,*off('Criar o contrato exige'),[AT]),
('D02','só gestor ativo altera o rascunho (banco)',MIG,*off('Só gestor ativo do contrato, com Gerir contrato vigente, altera o rascunho.'),[AT]),
('D03','formalizar exige o ato, alçada e segregação (banco)',MIG,*off('Formalizar exige'),[AT]),
('D04','contrato formalizado não é editado (banco)',MIG,*off('O contrato formalizado não é editado'),[AT]),
('D05','situação muda só por evento do gestor (banco)',MIG,*off('A situação de execução muda só'),[AT]),
('D06','gestor indicado precisa ter Gerir contrato (banco)',MIG,*off('O gestor precisa ter Gerir contrato vigente'),[AT]),
('D07','contrato não fica sem gestor (banco)',MIG,*off('O contrato não fica sem gestor'),[AT]),
('D08','obras e bases só mudam no rascunho (banco)',MIG,*off('Obras e bases do contrato só mudam no rascunho'),[AT]),
('D10','leitura do contrato só com Consultar na referência (banco)',MIG,"CREATE POLICY contract_reader ON canteiro.contracts AS RESTRICTIVE FOR SELECT\n    USING (canteiro.owner_context() OR canteiro.budget_grant(id, 'view'));","CREATE POLICY contract_reader ON canteiro.contracts AS RESTRICTIVE FOR SELECT\n    USING (true);",[AT]),
('A01','formalizar exige segundo fator (aplicação)',APP,"ContractCommand::Formalize { .. } if !actor.mfa =>","ContractCommand::Formalize { .. } if false && !actor.mfa =>",[AT]),
('A02','e-mail da outra parte só para quem consulta o cadastro (aplicação)',APP,"email: if caps.view { p.email.clone() } else { None },","email: if true { p.email.clone() } else { None },",[AT]),
('A03','e-mail de gestores só para gestores, administrador com 2FA ou a própria pessoa (aplicação)',APP,"if see_people || user == actor.id {","if true {",[AT]),
('A04','outra parte só escolhida por quem consulta o cadastro (aplicação)',APP,"            if !registry {\n                return Err(registry_denied());","            if false {\n                return Err(registry_denied());",[AT]),
('H01','toda ação de contrato classificada no histórico',HIS,"    (\"contract_formalized\", \"Contrato formalizado\"),\n","",[HU]),
]
only=sys.argv[1:]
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
            lines=[l for l in out.splitlines() if l.startswith('test result') or 'panicked at' in l or l.startswith('error') or 'left:' in l or 'right:' in l or 'FAILED' in l or 'devia recusar' in l]
            text+=f"\ncomando: {' '.join(cmd)}\nrc={p.returncode}\n"+"\n".join(lines[:40])+"\n"
            rcs.append(p.returncode)
        open(f"{OUT}/{cid}.log",'w').write(text)
        ok=any(r!=0 for r in rcs)
        summary.append(f"{cid} {'FALHOU (esperado)' if ok else 'PASSOU (regra não coberta!)'} rc={rcs} {desc}")
    finally:
        shutil.copy(bak,path)
        os.remove(bak)
        os.utime(path,None)
with open(f"{OUT}/resumo{'-'+'-'.join(only) if only else ''}.txt",'w') as g:
    g.write("Regras desligadas uma de cada vez (issue 23), "+datetime.datetime.now(datetime.timezone.utc).isoformat()+"\n")
    for f in TESTS:
        g.write(f"sha256 {hashlib.sha256(open(os.path.join(ROOT,f),'rb').read()).hexdigest()}  {f}\n")
    g.write("\n".join(summary)+"\n")
print("\n".join(summary))
