import json
def objs(path):
    t=open(path).read(); dec=json.JSONDecoder(); i=0; out=[]
    while i<len(t):
        while i<len(t) and t[i] in ' \n\r\t': i+=1
        if i>=len(t): break
        o,j=dec.raw_decode(t,i); out.append(o); i=j
    return out
def counts(tree):
    c={}
    for l in tree['levels']:
        for t in l['trades']:
            c[f"{l['name']}|{t['name']}"]=t['count']
            for k in t['categories']: c[f"{l['name']}|{t['name']}|{k['name']}"]=k['count']
    c['TOTAL']=tree['total']; return c
def trades(c):
    out={}
    for k,v in c.items():
        p=k.split('|')
        if len(p)==2: out[p[1]]=out.get(p[1],0)+v
    return out
