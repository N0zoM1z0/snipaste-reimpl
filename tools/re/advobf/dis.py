import sys,struct,capstone
sys.path.insert(0, __import__('os').path.dirname(__import__('os').path.abspath(__file__)))
import decstr
inv=None
ea=int(sys.argv[1],16); n=int(sys.argv[2])
code=decstr.rd(ea,n)
md=capstone.Cs(capstone.CS_ARCH_X86,capstone.CS_MODE_64)
import json
names={}
try:
    inv=json.load(open(decstr.ROOT+'/re-cache/ida/inventory.json'))
    names={f['ea']:(f['demangled'] or f['name']) for f in inv['functions']}
    imps={}
    for i in inv.get('imports',[]):
        if isinstance(i,dict): imps[i.get('ea')]=i.get('name')
    names.update({k:v for k,v in imps.items() if k})
except Exception as e: pass
for ins in md.disasm(code,ea):
    extra=''
    for tok in ins.op_str.replace('[',' ').replace(']',' ').replace(',',' ').split():
        if tok.startswith('0x'):
            v=int(tok,16)
            if v in names: extra+=' ; '+str(names[v])[:80]
    if 'rip' in ins.op_str:
        try:
            disp=int(ins.op_str.split('rip')[1].split(']')[0].replace(' ',''),16) if '+' in ins.op_str.split('rip')[1] or '-' in ins.op_str.split('rip')[1] else 0
            t=ins.address+ins.size+disp
            extra+=f' ; ->{t:#x} {names.get(t,"")}'
        except Exception: pass
    print(f'{ins.address:#x}: {ins.mnemonic} {ins.op_str}{extra}')
