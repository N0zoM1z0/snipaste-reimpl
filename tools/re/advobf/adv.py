import sys
def ror(b,n): n%=8; return ((b>>n)|(b<<(8-n)))&0xff
def rol(b,n): n%=8; return ((b<<n)|(b>>(8-n)))&0xff
def alg(t,b,k):
    if t==1:
        return (b-k)&0xff
    if t==2: return b^k
    if t==3: return ror(b,k&7) if k<0x80 else rol(b,(256-k)%8)
    if t==4:
        v4=k&7; r=0
        for i in range(8):
            s=v4-i
            if i>v4: s+=8
            r|=((b>>i)&1)<<s
        return r
    return b
def upd(t,k):
    if t==0: return k
    if t==1: return (k+1)&0xff
    if t==2: return (~k)&0xff
    if t==3:
        r=0
        for i in range(8): r|=((k>>i)&1)<<(7-i)
        return r
    if t==4: return ror(k,4)
def decode(ct, layers):
    # layers: list of (key, updtype, algtype) in struct order (layer0..layer3); decode from last to first
    b=list(ct)
    for key,ut,at in reversed(layers):
        k=key
        for i in range(len(b)):
            b[i]=alg(at,b[i],k); k=upd(ut,k)
    return bytes(b)
if __name__=='__main__':
    ct=bytes.fromhex(sys.argv[1])
    L=[tuple(int(x,0) for x in l.split(',')) for l in sys.argv[2:]]
    r=decode(ct,L)
    print(repr(r.split(b'\0')[0].decode('utf-8','replace')), r)
