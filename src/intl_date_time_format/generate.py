# SPDX-License-Identifier: BSD-3-Clause
"""Run here with NATIVE_JSC set, using the versions verified by ../intl/services/generate.py.
Patterns and names are Unicode data (../interpreter/object/intl/LICENSE-UNICODE).
"""
import ctypes as c
from itertools import product
import json
import os
from pathlib import Path
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "intl/services"))
from pinned import load_icu
from intervals import generate

icu=load_icu()
icu.udatpg_open_78.restype=c.c_void_p
icu.udat_open_78.restype=c.c_void_p
ids=['en-US','en-GB','de-DE','fr-FR','ar-EG','en-US-u-ca-iso8601']
patterns={}

def best(key):
    raw=key.encode('utf-16-le')
    status=c.c_int()
    n=icu.udatpg_getBestPatternWithOptions_78(generator,raw,len(key),1<<11,
                                              buf,len(buf),c.byref(status))
    if status.value>0:
        raise ValueError(key)
    return bytes(buf)[:2*n].decode('utf-16-le')

def style(time,date):
    status=c.c_int()
    fmt=c.c_void_p(icu.udat_open_78(time,date,locale.encode(),None,0,None,-1,c.byref(status)))
    n=icu.udat_toPattern_78(fmt,0,buf,len(buf),c.byref(status))
    icu.udat_close_78(fmt)
    if status.value>0:
        raise ValueError((time,date))
    return bytes(buf)[:2*n].decode('utf-16-le')

for locale in ids:
    status=c.c_int()
    generator=c.c_void_p(icu.udatpg_open_78(locale.encode(),c.byref(status)))
    if status.value>0:
        raise ValueError(locale)
    buf=(c.c_uint16*256)()
    for fields in [
        (['','EEE','EEEE','EEEEE'],['','GGG','GGGG','GGGGG'],['','y','yy'],
         ['M'*n for n in range(6)],['','d','dd']),
        (['','h','hh','H','HH','j','jj'],['','B','BBBB','BBBBB'],['','m','mm'],
         ['','s','ss'],['','S','SS','SSS'])
    ]:
        for parts in product(*fields):
            key=''.join(parts)
            if key:
                patterns.setdefault(key,[]).append(best(key))
    for i,label in enumerate(['full','long','medium','short']):
        patterns.setdefault('date-'+label,[]).append(style(-1,i))
        patterns.setdefault('time-'+label,[]).append(style(i,-1))
    icu.udatpg_close_78(generator)
with open('patterns.tsv','w') as f:
    for key,values in sorted(patterns.items()):
        assert len(values)==len(ids)
        print(key,*[v.replace('\u202f',' ').replace('\u2009',' ') for v in values],sep='\t',file=f)

js='const ids='+json.dumps(ids[:5])+';'+Path('names.js').read_text()
Path('names.tsv').write_bytes(subprocess.check_output([os.environ['NATIVE_JSC'],'-e',js]))

js='const ids='+json.dumps(ids)+';'+Path('numbers.js').read_text()
Path('numbers.tsv').write_bytes(subprocess.check_output([os.environ['NATIVE_JSC'],'-e',js]))

generate(ids,patterns)

js='const ids='+json.dumps(ids[:5])+';'+Path('zone_names.js').read_text()
rows=subprocess.check_output([os.environ['NATIVE_JSC'],'-e',js],text=True).splitlines()
Path("zone_names.tsv").write_text("\n".join(sorted(rows))+"\n")
