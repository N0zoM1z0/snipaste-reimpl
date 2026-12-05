"""Offline queries over the IDA inventory (re-cache/ida/inventory.json) and,
when present, the decompilation (re-cache/ida/decomp/).

Usage:
  python3 -I tools/ida/query.py str <regex>         strings matching, with referencing functions
  python3 -I tools/ida/query.py vft <regex>         vftables of classes matching
  python3 -I tools/ida/query.py fn <ea|regex>       function name lookup
  python3 -I tools/ida/query.py dec <ea> [<ea>...]  print decompiled functions
  python3 -I tools/ida/query.py grep <regex>        functions whose decompilation matches
"""

import json
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
INV = os.path.join(ROOT, "re-cache", "ida", "inventory.json")
DEC = os.path.join(ROOT, "re-cache", "ida", "decomp")


def inventory():
    with open(INV, encoding="utf-8") as fh:
        return json.load(fh)


def func_names(inv):
    return {f["ea"]: f["demangled"] or f["name"] for f in inv["functions"]}


def decomp_index():
    idx = {}
    with open(os.path.join(DEC, "index.tsv"), encoding="utf-8") as fh:
        for line in fh:
            ea, size, part, name = line.rstrip("\n").split("\t", 3)
            idx[int(ea, 16)] = (part, name)
    return idx


def decompiled(ea):
    part, _ = decomp_index()[ea]
    text = open(os.path.join(DEC, f"part-{part}.c"), encoding="utf-8").read()
    start = text.index(f"// ==== {ea:#x} ")
    end = text.find("\n// ==== ", start + 1)
    return text[start : end if end != -1 else None]


def all_decompiled():
    for name in sorted(os.listdir(DEC)):
        if not name.endswith(".c"):
            continue
        text = open(os.path.join(DEC, name), encoding="utf-8").read()
        for chunk in text.split("\n// ==== ")[1:]:
            head = chunk.split("\n", 1)[0]
            yield int(head.split()[0], 16), head, chunk


def main():
    cmd, args = sys.argv[1], sys.argv[2:]
    if cmd == "dec":
        for a in args:
            print(decompiled(int(a, 16)))
        return
    if cmd == "grep":
        rx = re.compile(args[0])
        for ea, head, chunk in all_decompiled():
            if rx.search(chunk):
                print(f"{ea:#x} {head.split(' ', 1)[1] if ' ' in head else ''}")
        return
    inv = inventory()
    names = func_names(inv)
    if cmd == "str":
        rx = re.compile(args[0])
        for s in inv["strings"]:
            if rx.search(s["text"]):
                refs = ", ".join(f"{f:#x}" + (f" {names[f]}" if not names.get(f, "sub_").startswith("sub_") else "") for f in s["funcs"])
                print(f"{s['ea']:#x} {s['text'][:120]!r} <- {refs}")
    elif cmd == "vft":
        rx = re.compile(args[0])
        for v in inv["vftables"]:
            if rx.search(v["demangled"]):
                print(f"{v['ea']:#x} {v['demangled']}")
                for i, e in enumerate(v["entries"]):
                    print(f"    [{i}] {e:#x} {names.get(e, '')}")
    elif cmd == "fn":
        a = args[0]
        if re.fullmatch(r"0x[0-9a-fA-F]+", a):
            print(names.get(int(a, 16)))
        else:
            rx = re.compile(a)
            for ea, n in names.items():
                if rx.search(n):
                    print(f"{ea:#x} {n}")


if __name__ == "__main__":
    main()
