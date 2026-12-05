"""Dump a Qt .qm translation file as tab-separated lines:
context, source text, translation, [comment] (Python reprs).

Usage: python3 -I qm_dump.py <file.qm> > out.tsv

The source texts of Snipaste's own catalogs are its English UI strings, so a
dump of any catalog (zh_cn.qm has the most entries) is the UI string inventory.
"""
import struct, sys
MAGIC = bytes([0x3C,0xB8,0x64,0x18,0xCA,0xEF,0x9C,0x95,0xCD,0x21,0x1C,0xBF,0x60,0xA1,0xBD,0xDD])
def parse(path):
    d = open(path,'rb').read()
    assert d[:16] == MAGIC, "bad magic"
    i = 16; msgs = None
    while i < len(d):
        tag = d[i]; ln = struct.unpack('>I', d[i+1:i+5])[0]; blk = d[i+5:i+5+ln]; i += 5+ln
        if tag == 0x69: msgs = blk
    out = []
    if msgs is None:  # catalog that only lists dependencies
        return out
    j = 0; cur = {}
    while j < len(msgs):
        t = msgs[j]; j += 1
        if t == 1:  # end
            out.append(cur); cur = {}
        elif t == 3:  # translation utf16
            ln = struct.unpack('>I', msgs[j:j+4])[0]; j += 4
            if ln == 0xFFFFFFFF: cur.setdefault('tr', []).append(None)
            else: cur.setdefault('tr', []).append(msgs[j:j+ln].decode('utf-16-be', 'replace')); j += ln
        elif t in (6,7,8):
            ln = struct.unpack('>I', msgs[j:j+4])[0]; j += 4
            cur[{6:'src',7:'ctx',8:'cmt'}[t]] = msgs[j:j+ln].decode('utf-8','replace'); j += ln
        elif t == 5: j += 4  # obsolete hash
        elif t == 2: pass
        else: raise ValueError(f"tag {t} at {j}")
    return out
def main():
    for m in parse(sys.argv[1]):
        tr = (m.get('tr') or [''])[0] or ''
        print(f"{m.get('ctx','')}\t{m.get('src','')!r}\t{tr!r}" + (f"\t#{m['cmt']!r}" if m.get('cmt') else ''))


if __name__ == '__main__':
    main()
