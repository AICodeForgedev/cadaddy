"""dump.py MODEL OUT.json NAME=FINDJSON ...: props + bbox + layer of every element found (one-two CLI runs, new build).
e.g. dump.py m.cdy out.json 'joist={"where":{"atom":"joist"}}' 'device={"kind":"device"}'"""
import sys, json, subprocess, re, os
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__))); from jsonl import objs
CLI=os.environ['CLI']
M,OUT=sys.argv[1],sys.argv[2]; sets=[(a.split('=',1)[0],json.loads(a.split('=',1)[1])) for a in sys.argv[3:]]; T=OUT+'.tmp'
pat=re.compile(r'Handle = (\w+).*?Lower bound X=([-\d.]+)\s+Y=([-\d.]+)\s+Z=([-\d.]+)\s+Upper bound X=([-\d.]+)\s+Y=([-\d.]+)\s+Z=([-\d.]+)',re.S)
lay=re.compile(r'Layer: "([^"]*)"\s+Space:[^\n]*\n\s+Handle = (\w+)')
def run(cmds):
    open(T+'.cmds','w').write('\n'.join(cmds)+'\n')
    r=subprocess.run([CLI,'run',M,'--cmd-file',T+'.cmds'],capture_output=True,text=True)
    open(T+'.out','w').write(r.stdout); return objs(T+'.out')
F=run(['bim.props.find '+json.dumps(dict(q,limit=400000)) for n,q in sets])
cmds=[];order=[]
for (n,q),f in zip(sets,F):
    h=f['handles']; print(n,len(h),flush=True)
    for i in range(0,len(h),400):
        cmds+=['bim.props.get '+json.dumps({'handles':h[i:i+400]}),'list '+json.dumps({'handles':h[i:i+400]})]; order+=[('get',n),('list',n)]
out={}
for (t,k),o in zip(order,run(cmds)):
    if t=='get':
        for e in o['elements']:
            out.setdefault(e['handle'],{'qk':k}).update({kk:(v.get('value') if isinstance(v,dict) else v) for kk,v in e['props'].items()})
    else:
        m=o.get('message','')
        for g in pat.findall(m): out.setdefault(g[0],{'qk':k})['bb']=[float(v) for v in g[1:]]
        for L,h in lay.findall(m): out.setdefault(h,{'qk':k})['layer']=L
json.dump(out,open(OUT,'w')); print('done',len(out))
