"""Headless IDAPython: decompile every non-library function with Hex-Rays.

Usage (through scripts/ida-headless.sh): decompile_all.py <out_dir>
Writes <out_dir>/part-NNN.c (500 functions each) and <out_dir>/index.tsv
(ea, size, part, name). Raw output: keep it in re-cache/.
"""

import os
import traceback

import ida_auto
import ida_funcs
import ida_hexrays
import ida_name
import ida_pro
import idautils
import idc

PER_PART = 500


def run():
    ida_auto.auto_wait()
    out_dir = idc.ARGV[1]
    os.makedirs(out_dir, exist_ok=True)
    if not ida_hexrays.init_hexrays_plugin():
        raise RuntimeError("Hex-Rays not available")
    funcs = []
    for ea in idautils.Functions():
        f = ida_funcs.get_func(ea)
        if f.flags & (ida_funcs.FUNC_LIB | ida_funcs.FUNC_THUNK) or f.end_ea - f.start_ea < 8:
            continue
        funcs.append((ea, f.end_ea - f.start_ea))
    index = open(os.path.join(out_dir, "index.tsv"), "w", encoding="utf-8")
    part = None
    for n, (ea, size) in enumerate(funcs):
        if n % PER_PART == 0:
            if part:
                part.close()
            ida_hexrays.clear_cached_cfuncs()
            part = open(os.path.join(out_dir, f"part-{n // PER_PART:03d}.c"), "w", encoding="utf-8")
        name = ida_funcs.get_func_name(ea) or ""
        dem = ida_name.demangle_name(name, 0) or name
        index.write(f"{ea:#x}\t{size}\t{n // PER_PART:03d}\t{dem}\n")
        part.write(f"// ==== {ea:#x} {dem}\n")
        try:
            part.write(str(ida_hexrays.decompile(ea)) + "\n\n")
        except Exception as exc:  # noqa: BLE001
            part.write(f"// decompilation failed: {exc}\n\n")
    if part:
        part.close()
    index.close()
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
