# Usage: python3 -I decstr.py <ea> [<ea>...]  -- prints decompiled function with decoded ADV strings annotated
import sys,re,os,struct
sys.path.insert(0, __import__('os').path.dirname(__import__('os').path.abspath(__file__)))
from adv import decode
ROOT=os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))
f=open(os.environ.get('SNIPASTE_EXE', '/mnt/d/Tools/Snipaste/Snipaste.exe'),'rb').read()
pe=struct.unpack_from('<I',f,0x3c)[0]
nsec=struct.unpack_from('<H',f,pe+6)[0]
optsz=struct.unpack_from('<H',f,pe+20)[0]
base=struct.unpack_from('<Q',f,pe+24+24)[0]
secs=[]
off=pe+24+optsz
for i in range(nsec):
    name,vs,va,rs,ro=struct.unpack_from('<8sIIII',f,off+i*40)
    secs.append((va,vs,ro,rs))
def rd(ea,n):
    rva=ea-base
    for va,vs,ro,rs in secs:
        if va<=rva<va+max(vs,rs): return f[ro+rva-va:ro+rva-va+n]
idx={}
for line in open(ROOT+'/re-cache/ida/decomp/index.tsv'):
    ea,size,part,name=line.rstrip('\n').split('\t',3); idx[int(ea,16)]=part
def text(ea):
    t=open(f"{ROOT}/re-cache/ida/decomp/part-{idx[ea]}.c",encoding='utf-8').read()
    s=t.index(f"// ==== {ea:#x} "); e=t.find("\n// ==== ",s+1)
    return t[s:e if e!=-1 else None]
TS={'_BYTE':1,'char':1,'unsigned __int8':1,'__int8':1,'bool':1,'_BOOL1':1,'__int16':2,'_WORD':2,'unsigned __int16':2,'int':4,'_DWORD':4,'unsigned int':4,'__int32':4,'float':4,
    '__int64':8,'_QWORD':8,'unsigned __int64':8,'double':8,'__m128i':16,'__int128':16,'_OWORD':16,'__m256i':32,'__m128':16,'void *':8}
def tsize(t):
    t=t.strip()
    if t.endswith('*'): return 8
    return TS.get(t)
def parse_int(s):
    s=s.strip()
    m=re.match(r'^\(?(?:\(\w+\))?(-?(?:0x[0-9A-Fa-f]+|\d+))(?:u?i?64|uLL|LL|u|i64)?\)?$',s)
    if not m: return None
    return int(m.group(1),0)
def run(ea):
    T=text(ea)
    lines=T.split('\n')
    vars={}
    for l in lines:
        m=re.match(r'^\s+(.+?)\s+\*?(\w+)(\[\d+\])?(\[\d+\])?; // \[rsp\+([0-9A-F]+)h\]',l)
        if m:
            t=m.group(1); n=m.group(2)
            vars[n]=(int(m.group(5),16),t.strip())
    mem={}
    def put(o,v,sz):
        v&=(1<<(8*sz))-1
        for i in range(sz): mem[o+i]=(v>>(8*i))&0xff
    out=[]
    for li,l in enumerate(lines):
        s=l.strip()
        mm=re.match(r'^(.+?) = (?:\([^)]*\))?(sub_[0-9A-F]+\(.*)$',s)
        if mm: s='x = '+mm.group(2)
        m=re.match(r'^(\w+)(?:\.m(?:128|256)i_(i8|i16|i32|i64)\[(\d+)\])? = _mm_load_si128\(\(const __m128i \*\)&xmmword_([0-9A-F]+)\);',s)
        if m and m.group(1) in vars:
            o=vars[m.group(1)][0]
            b=rd(int(m.group(4),16),16)
            for i in range(16): mem[o+i]=b[i]
            continue
        m=re.match(r'^(\w+)\[(\d+)\] = _mm_load_si128\(\(const __m128i \*\)&xmmword_([0-9A-F]+)\);',s)
        if m and m.group(1) in vars:
            o=vars[m.group(1)][0]+16*int(m.group(2))
            b=rd(int(m.group(3),16),16)
            for i in range(16): mem[o+i]=b[i]
            continue
        m=re.match(r'^\*\((\w+(?: \w+)?) \*\)\(\(char \*\)&(\w+)(?:\.m(?:128|256)i_(i8|i16|i32|i64)\[(\d+)\])?(?:\[(\d+)\])? \+ (\d+)\) = (.+);$',s)
        if m and m.group(2) in vars:
            o=vars[m.group(2)][0]
            if m.group(3): o+=int(m.group(4))*{'i8':1,'i16':2,'i32':4,'i64':8}[m.group(3)]
            if m.group(5): o+=int(m.group(5))  # approx (byte arrays)
            o+=int(m.group(6))
            v=parse_int(m.group(7)); sz=tsize(m.group(1))
            if v is not None and sz: put(o,v,sz)
            continue
        m=re.match(r'^\*\((\w+(?: \w+)?) \*\)&?(\w+) = (.+);$',s)
        if m and m.group(2) in vars:
            v=parse_int(m.group(3)); sz=tsize(m.group(1))
            if v is not None and sz: put(vars[m.group(2)][0],v,sz)
            continue
        m=re.match(r'^\*\((\w+(?: \w+)?) \*\)&(\w+)\[(\d+)\] = (.+);$',s)
        if m and m.group(2) in vars:
            o=vars[m.group(2)][0]+int(m.group(3))*(tsize(vars[m.group(2)][1]) or 1)
            v=parse_int(m.group(4)); sz=tsize(m.group(1))
            if v is not None and sz: put(o,v,sz)
            continue
        m=re.match(r'^(\w+)\.m(?:128|256)i_(i8|i16|i32|i64|u64)\[(\d+)\] = (.+);$',s)
        if m and m.group(1) in vars:
            sz={'i8':1,'i16':2,'i32':4,'i64':8,'u64':8}[m.group(2)]
            o=vars[m.group(1)][0]+int(m.group(3))*sz
            v=parse_int(m.group(4))
            if v is not None: put(o,v,sz)
            continue
        m=re.match(r'^(LOBYTE|LOWORD|HIDWORD|LODWORD|BYTE1|BYTE2|BYTE3|BYTE4|BYTE5|BYTE6|BYTE7|HIWORD|WORD1|WORD2|HIBYTE)\((\w+)\) = (.+);$',s)
        if m and m.group(2) in vars:
            o=vars[m.group(2)][0]; k=m.group(1)
            d={'LOBYTE':(0,1),'BYTE1':(1,1),'BYTE2':(2,1),'BYTE3':(3,1),'BYTE4':(4,1),'BYTE5':(5,1),'BYTE6':(6,1),'BYTE7':(7,1),'LOWORD':(0,2),'WORD1':(2,2),'WORD2':(4,2),'LODWORD':(0,4),'HIDWORD':(4,4)}
            if k=='HIWORD': d['HIWORD']=((tsize(vars[m.group(2)][1]) or 4)-2,2)
            if k=='HIBYTE': d['HIBYTE']=((tsize(vars[m.group(2)][1]) or 4)-1,1)
            a,sz=d[k]; v=parse_int(m.group(3))
            if v is not None: put(o+a,v,sz)
            continue
        m=re.match(r'^(\w+)\[(\d+)\] = (.+);$',s)
        if m and m.group(1) in vars:
            el=tsize(vars[m.group(1)][1]) or 1
            o=vars[m.group(1)][0]+int(m.group(2))*el
            v=parse_int(m.group(3))
            if v is not None: put(o,v,el)
            continue
        m=re.match(r'^(\w+) = (.+);$',s)
        if m and m.group(1) in vars:
            sz=tsize(vars[m.group(1)][1]); v=parse_int(m.group(2))
            if sz and v is not None and sz<=8: put(vars[m.group(1)][0],v,sz)
            continue
        m=re.search(r'(sub_[0-9A-F]+)\(\(__int64\)&?(\w+)\)',s) or re.search(r'(sub_[0-9A-F]+)\(&?(\w+)\)',s)
        if m and m.group(2) in vars:
            o=vars[m.group(2)][0]
            N=None
            for l2 in lines[li+1:li+40]:
                m2=re.search(r'sub_14000F060\(&?\(?(?:\w+ \*\)?)?&?'+m.group(2)+r'\)?, 0, (0x[0-9A-F]+|\d+)u?\)',l2)
                if m2: N=int(m2.group(1),0); break
            cands=[N] if N else range(2,120)
            for n in cands:
                lo=(n+3)//4*4
                try:
                    ct=bytes(mem[o+i] for i in range(n))
                    L=[(mem[o+lo+12*j],int.from_bytes(bytes(mem[o+lo+12*j+4+q] for q in range(4)),'little'),int.from_bytes(bytes(mem[o+lo+12*j+8+q] for q in range(4)),'little')) for j in range(4)]
                except KeyError:
                    continue
                if any(u>4 or a>5 for k,u,a in L): continue
                r=decode(ct,L)
                if r.endswith(b'\0') and b'\0' not in r[:-1]:
                    try: out.append((li,m.group(1),r[:-1].decode('utf-8'))); break
                    except UnicodeDecodeError: pass
            else:
                out.append((li,m.group(1),'<??>'))
    return lines,out
if __name__=='__main__':
    for a in sys.argv[1:]:
        ea=int(a,16)
        lines,out=run(ea)
        for li,fn,sv in out: print(f'{ea:#x} L{li} {fn}: {sv!r}')

def annotated(ea, strip=True):
    lines,out=run(ea)
    ann={li:sv for li,fn,sv in out}
    res=[]
    skip=False
    for i,l in enumerate(lines):
        if strip and re.match(r'^\s+[\w\s\*]+?\**\w+(\[\d+\])*; // ',l): continue
        if strip and re.match(r'^\s+(\w+(\.m\d+i_\w+\[\d+\])?|LOBYTE\(\w+\)|HIDWORD\(\w+\)|LODWORD\(\w+\)|BYTE\d\(\w+\)|LOWORD\(\w+\)) = (-?\d+|0x[0-9A-F]+u?(LL|i64)?|_mm_load_si128\(.*\));$',l): continue
        if strip and 'sub_14000F060' in l: continue
        if i in ann: l=l+'    /* STR: '+repr(ann[i])+' */'
        res.append(l)
    return '\n'.join(res)
