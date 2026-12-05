import sys,re
sys.path.insert(0, __import__('os').path.dirname(__import__('os').path.abspath(__file__)))
import decstr
ROOT=decstr.ROOT
cache={}
def text(ea):
    p=decstr.idx[ea]
    if p not in cache:
        t=open(f"{ROOT}/re-cache/ida/decomp/part-{p}.c",encoding='utf-8').read()
        d={}
        for chunk in t.split('\n// ==== ')[1:]:
            d[int(chunk.split()[0],16)]='// ==== '+chunk
        cache[p]=d
    return cache[p].get(ea,'')
decstr.text=text
lo=int(sys.argv[1],16); hi=int(sys.argv[2],16)
pat=re.compile(sys.argv[3],re.I) if len(sys.argv)>3 else None
for ea in sorted(decstr.idx):
    if lo<=ea<hi:
        try:
            lines,out=decstr.run(ea)
        except Exception as e:
            continue
        for li,fn,sv in out:
            if pat is None or pat.search(sv):
                print(f'{ea:#x} L{li} {sv!r}')
