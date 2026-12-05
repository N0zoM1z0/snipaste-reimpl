"""Headless IDAPython: dump functions, strings (with referencing functions),
imports and MSVC vftables of the analysed image to one JSON file.

Usage (through scripts/ida-headless.sh): inventory.py <out.json>
"""

import json
import os
import traceback

import ida_auto
import ida_bytes
import ida_funcs
import ida_nalt
import ida_name
import ida_pro
import ida_segment
import idautils
import idc


def demangle(name):
    if not name:
        return ""
    return ida_name.demangle_name(name, 0) or name


def func_of(ea):
    f = ida_funcs.get_func(ea)
    return f.start_ea if f else None


def run():
    ida_auto.auto_wait()
    out_path = idc.ARGV[1]
    os.makedirs(os.path.dirname(out_path) or ".", exist_ok=True)

    functions = []
    for ea in idautils.Functions():
        f = ida_funcs.get_func(ea)
        name = ida_funcs.get_func_name(ea) or ""
        functions.append({
            "ea": ea, "size": f.end_ea - f.start_ea, "name": name,
            "demangled": demangle(name),
            "lib": bool(f.flags & ida_funcs.FUNC_LIB),
            "thunk": bool(f.flags & ida_funcs.FUNC_THUNK),
        })

    strings = []
    sc = idautils.Strings(default_setup=False)
    sc.setup(strtypes=[ida_nalt.STRTYPE_C, ida_nalt.STRTYPE_C_16], minlen=4)
    for s in sc:
        refs = sorted({func_of(x.frm) for x in idautils.XrefsTo(s.ea) if func_of(x.frm) is not None})
        try:
            text = str(s)
        except Exception:  # noqa: BLE001
            continue
        strings.append({"ea": s.ea, "type": s.strtype, "text": text, "funcs": refs[:16]})

    imports = []
    for i in range(ida_nalt.get_import_module_qty()):
        mod = ida_nalt.get_import_module_name(i) or ""
        def cb(ea, name, ordinal, mod=mod):
            imports.append({"module": mod, "ea": ea, "name": name or f"#{ordinal}",
                            "demangled": demangle(name or "")})
            return True
        ida_nalt.enum_import_names(i, cb)

    vftables = []
    for ea, name in idautils.Names():
        if name.startswith("??_7"):
            entries = []
            p = ea
            while True:
                v = ida_bytes.get_qword(p)
                seg = ida_segment.getseg(v)
                if not seg or not (seg.perm & ida_segment.SEGPERM_EXEC):
                    break
                entries.append(v)
                p += 8
                if p != ea and ida_name.get_name(p):
                    break
            vftables.append({"ea": ea, "name": name, "demangled": demangle(name), "entries": entries})

    with open(out_path, "w", encoding="utf-8") as fh:
        json.dump({"input": ida_nalt.get_root_filename(), "functions": functions,
                   "strings": strings, "imports": imports, "vftables": vftables}, fh)
    return 0


def main():
    rc = 1
    try:
        rc = run()
    except Exception:  # noqa: BLE001
        traceback.print_exc()
    finally:
        ida_pro.qexit(rc)


if __name__ == "__main__":
    main()
