import re,subprocess,os
root='.'
files=subprocess.check_output(['git','ls-files','*.md','*.rs','*.sh','*.py','justfile','*.toml'],text=True).split()
files=[f for f in files if not f.startswith(('vendor/','TESTS.md','target/')) and f!='TESTS.md']
pk={'studio-engine':'apps/studio/engine-assembly','studio':'apps/studio','studio-assembly':'apps/studio/desktop-assembly','studio-sandbox-assembly':'apps/studio/sandbox-assembly','engine':'apps/studio/engine','dmx-outlet':'features/lighting/dmx-out/dmx-outlet'}
def mods(d):
    p=os.path.join(d,'src/tests')
    return {n[:-3] if n.endswith('.rs') else n for n in os.listdir(p)} if os.path.isdir(p) else set()
M={k:mods(v) for k,v in pk.items()}
def cmd(line):
    m=re.search(r'-p (studio-engine|studio|studio-assembly|studio-sandbox-assembly|engine|dmx-outlet)\b',line)
    if not m or '--test ' not in line: return line
    k=m.group(1)
    def r(mm):
        name,filt=mm.group(1),mm.group(3)
        if name not in M[k]: return mm.group(0)
        return f'--lib {name}::{filt or ""}'
    return re.sub(r'--test (\w+)( (?!-)(\w+))?',r,line)
def paths(s):
    for k,d in pk.items():
        for n in M[k]:
            if n in ('common','tests','toys'): pass
            s=re.sub(re.escape(d)+r'/tests/'+re.escape(n)+r'(?=[./`:\s)])',d+'/src/tests/'+n,s)
    s=s.replace('apps/studio/tests/agents/mcp.rs` (in the `two_processes` binary)','apps/studio/tests/integration/agents/mcp.rs` (in the `integration` program)')
    s=s.replace('apps/studio/tests/agents/mcp.rs','apps/studio/tests/integration/agents/mcp.rs')
    return s
for f in files:
    try: t=open(f).read()
    except Exception: continue
    n='\n'.join(cmd(l) for l in t.split('\n'))
    n=paths(n)
    if n!=t: open(f,'w').write(n); print(f)
