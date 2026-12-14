import random,statistics as st,os,subprocess as sp,json,hashlib,time
from pathlib import Path
d=Path(os.environ['D'])
assert os.sched_getaffinity(0)=={2}
rand=random.Random(17372)
cases={'constant':('(function f(a,b,c){return 1})',[1]*4),
       'observed':('(function f(a,b,c){return arguments.length*1000+(a|0)+10*(b|0)+100*(c|0)})',[0,1001,2021,3321]),
       'add':('(function add(x){return x+1})',[None,2,None,None])}
def run(engine,case,n,calls,rounds,profile=False):
 src,exp=cases[case]
 env=os.environ.copy()
 if profile:env['LD_PRELOAD']=str(d/'count.so')
 r=sp.run([d/engine,src,str(n),str(calls),str(rounds)],capture_output=True,text=True,env=env,timeout=6)
 print(json.dumps(dict(engine=engine,case=case,arity=n,src=src,calls=calls,rounds=rounds,profile=profile,rc=r.returncode,stdout=r.stdout,stderr=r.stderr)),file=log,flush=True)
 assert r.returncode==0 and (profile or not r.stderr),r
 rows=[x.split() for x in r.stdout.splitlines()]
 assert [int(x[0]) for x in rows]==list(range(-3,rounds))
 assert all(int(x[2])==exp[n]*calls for x in rows),r
 if profile:return list(map(int,r.stderr.split()))
 return st.median(int(x[1])/calls for x in rows[3:]),int(rows[-1][3]) if engine!='native' else None
with open(d/'raw.jsonl','w') as log:
 print('case argc before_ns current_ns native_ns change_pct low_pct high_pct before_budget current_budget before_alloc current_alloc before_bytes current_bytes')
 for case in cases:
  for n in range(4):
   if cases[case][1][n]==None:continue
   times={key:[] for key in ['before','current','native']}
   budgets={}
   for pair in range(5):
    order=list(times); rand.shuffle(order)
    for key in order:
     t,b=run(key,case,n,1500,7)
     times[key].append(t)
     assert budgets.setdefault(key,b)==b
   ratios=[(b/a-1)*100 for a,b in zip(times['before'],times['current'])]
   costs=[]
   if case=='constant':
    for key in ['before','current']:
     a,b=[run(key,case,n,m,3,True) for m in [500,1500]]
     costs.append([round((j-i)/6000,2) for i,j in zip(a,b)])
   print(case,n,*[round(st.median(i),1) for i in times.values()],*[round(f(ratios),1) for f in [st.median,min,max]],budgets['before'],budgets['current'],*[c[i] for i in [0,1] for c in costs],flush=True)
