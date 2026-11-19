#!/usr/bin/env python3
"""treecounts.py OUT [TRADE]: per level/category/type counts from the first JSON object (bim.tree) of a cadaddy run output"""
import sys, json, os
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__))); from jsonl import objs
t = objs(sys.argv[1])[0]; trade = sys.argv[2] if len(sys.argv)>2 else None
for L in t['levels']:
    for T in L['trades']:
        if trade and T['name']!=trade: continue
        for C in T['categories']:
            types = ', '.join('%s:%d'%(ty['name'][:30],ty['count']) for ty in sorted(C.get('types',[]),key=lambda x:-x['count'])[:8])
            print(f"{L['name']}\t{T['name']}\t{C['name']}\t{C['count']}\t{types}")
