# SPDX-License-Identifier: BSD-3-Clause
# Run at the repo root with KIT, WEBKIT_SOURCE and NATIVE_JSC set.
import csv,sys,os,subprocess
sys.path.insert(0,'tools/parity')
from replay262 import sources
rows=[r for r in csv.DictReader(open(os.environ['KIT']+'/backlog.tsv'),delimiter='\t') if r['agent']=='06']
assert len(rows)==173
sta,assertion,*scripts=sources(os.environ['WEBKIT_SOURCE'],['harness/sta.js','harness/assert.js']+[r['path'] for r in rows])
def run(exe,code):
    try:
        p=subprocess.run([exe,'-e',code],capture_output=True,timeout=4)
        return p.returncode,p.stdout,p.stderr
    except subprocess.TimeoutExpired:
        return 124,b'',b'timeout'
for exe in [os.environ['NATIVE_JSC'],sys.argv[1]]:
    assert run(exe,sta+b'\n'+assertion+b'\nassert.sameValue(1,1)')[0]==0
    assert run(exe,sta+b'\n'+assertion+b'\nassert.sameValue(1,2)')[0]!=0
writer=csv.writer(sys.stdout,delimiter='\t',lineterminator='\n')
writer.writerow(['path','mode','native','candidate','exact','diagnostic'])
for row,script in zip(rows,scripts):
    code=(b'"use strict";\n' if row['mode']=='onlyStrict' else b'')+sta+b'\n'+assertion+b'\n'+script+b'\n'
    ref=run(os.environ['NATIVE_JSC'],code)
    out=run(sys.argv[1],code)
    writer.writerow([row['path'],row['mode'],ref[0],out[0],int(ref==out),' '.join((out[2] or out[1]).decode(errors='replace').split())[:140] or '-'])
