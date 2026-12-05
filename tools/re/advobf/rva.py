import os,sys,struct
f=open(os.environ.get('SNIPASTE_EXE', '/mnt/d/Tools/Snipaste/Snipaste.exe'),'rb').read()
pe=struct.unpack_from('<I',f,0x3c)[0]
nsec=struct.unpack_from('<H',f,pe+6)[0]
optsz=struct.unpack_from('<H',f,pe+20)[0]
base=struct.unpack_from('<Q',f,pe+24+24)[0]
secs=[]
off=pe+24+optsz
for i in range(nsec):
    name,vs,va,rs,ro=struct.unpack_from('<8sIIII',f,off+i*40)
    secs.append((va,vs,ro,rs,name))
def read(ea,n):
    rva=ea-base
    for va,vs,ro,rs,name in secs:
        if va<=rva<va+max(vs,rs):
            return f[ro+rva-va:ro+rva-va+n]
mode=sys.argv[1]
ea=int(sys.argv[2],16); n=int(sys.argv[3]) if len(sys.argv)>3 else 64
b=read(ea,n)
if mode=='hex': print(b.hex(' '))
elif mode=='s': print(repr(b.split(b'\0')[0].decode('utf-8','replace')))
elif mode=='i32': print(struct.unpack('<%di'%(n//4),b))
elif mode=='d': print(struct.unpack('<%dd'%(n//8),b))
elif mode=='f': print(struct.unpack('<%df'%(n//4),b))
