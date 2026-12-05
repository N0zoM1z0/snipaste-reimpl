"""Extract the Qt resource trees (rcc) compiled into a PE image.

Finds every call to Qt6Core's qRegisterResourceData(version, tree, names, data),
recovers its arguments from the RIP-relative LEA instructions that precede the
call, walks the resource tree and writes each file under OUT_DIR/<tree-index>/.

Usage: python3 -I rcc_extract.py <image.exe> <out_dir>

Output stays in re-cache/ (gitignored): it is vendor content.
"""

import os
import struct
import sys
import zlib

import capstone
import pefile

REGISTER = b"?qRegisterResourceData@@YA_NHPEBE00@Z"


def load(path):
    pe = pefile.PE(path, fast_load=False)
    image = pe.get_memory_mapped_image()
    return pe, image, pe.OPTIONAL_HEADER.ImageBase


def iat_slot(pe, name):
    for d in pe.DIRECTORY_ENTRY_IMPORT:
        for imp in d.imports:
            if imp.name == name:
                return imp.address  # VA of the IAT slot
    raise SystemExit(f"import {name!r} not found")


def register_calls(pe, image, base, slot):
    md = capstone.Cs(capstone.CS_ARCH_X86, capstone.CS_MODE_64)
    md.detail = True
    for s in pe.sections:
        if not s.Characteristics & 0x20000000:  # executable
            continue
        code = image[s.VirtualAddress : s.VirtualAddress + s.Misc_VirtualSize]
        start = base + s.VirtualAddress
        # `call qword ptr [rip+disp32]` = FF 15 disp32
        pos = code.find(b"\xff\x15")
        while pos != -1:
            disp = struct.unpack_from("<i", code, pos + 2)[0]
            if start + pos + 6 + disp == slot:
                yield start + pos, code[max(0, pos - 64) : pos], start + max(0, pos - 64)
            pos = code.find(b"\xff\x15", pos + 1)


def args_before(md_code, addr):
    md = capstone.Cs(capstone.CS_ARCH_X86, capstone.CS_MODE_64)
    regs = {}
    # Disassemble from several offsets; keep the decoding that ends at the call.
    for skip in range(0, 32):
        found = {}
        ins = list(md.disasm(md_code[skip:], addr + skip))
        if not ins or ins[-1].address + ins[-1].size != addr + len(md_code):
            continue
        for i in ins:
            if i.mnemonic == "lea" and "rip" in i.op_str:
                reg, rest = i.op_str.split(",", 1)
                disp = int(rest.split("rip")[1].strip(" +]"), 16) if "+" in rest else 0
                if "-" in rest.split("rip")[1]:
                    disp = -int(rest.split("rip")[1].strip(" -]"), 16)
                found[reg.strip()] = i.address + i.size + disp
            elif i.mnemonic == "mov" and i.op_str.startswith("ecx,"):
                try:
                    found["ecx"] = int(i.op_str.split(",")[1], 0)
                except ValueError:
                    pass
        if {"rdx", "r8", "r9"} <= found.keys():
            regs = found
            break
    return regs


def read_name(image, base, names, off):
    p = names - base + off
    ln = struct.unpack_from(">H", image, p)[0]
    return image[p + 6 : p + 6 + 2 * ln].decode("utf-16-be")


def walk(image, base, version, tree, names, data, out):
    node_size = 14 if version == 1 else 22

    def node(i):
        return tree - base + i * node_size

    files = []

    def rec(i, path):
        p = node(i)
        name_off, flags = struct.unpack_from(">IH", image, p)
        name = read_name(image, base, names, name_off) if i else ""
        full = f"{path}/{name}" if name else path
        if flags & 2:  # directory
            count, first = struct.unpack_from(">II", image, p + 6)
            for c in range(first, first + count):
                rec(c, full)
        else:
            country, lang, data_off = struct.unpack_from(">HHI", image, p + 6)
            q = data - base + data_off
            size = struct.unpack_from(">I", image, q)[0]
            blob = bytes(image[q + 4 : q + 4 + size])
            if flags & 1:  # zlib, 4-byte big-endian uncompressed size first
                blob = zlib.decompress(blob[4:])
            elif flags & 4:
                blob = b"zstd:" + blob  # not expected here; kept raw
            files.append((full, lang, country, blob))

    rec(0, "")
    for full, lang, country, blob in files:
        rel = full.lstrip("/")
        if lang > 1 or country:  # 0/1 = any / C locale
            rel += f".lang{lang}_{country}"
        dst = os.path.join(out, rel)
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        with open(dst, "wb") as f:
            f.write(blob)
    return files


def main():
    image_path, out_dir = sys.argv[1], sys.argv[2]
    pe, image, base = load(image_path)
    slot = iat_slot(pe, REGISTER)
    trees = set()
    for call, code, code_va in register_calls(pe, image, base, slot):
        regs = args_before(code, code_va)
        if not regs:
            print(f"skip call at {call:#x}: arguments not recovered", file=sys.stderr)
            continue
        trees.add((regs.get("ecx", 3), regs["rdx"], regs["r8"], regs["r9"]))
    for n, (version, tree, names, data) in enumerate(sorted(trees, key=lambda t: t[1])):
        out = os.path.join(out_dir, str(n))
        files = walk(image, base, version, tree, names, data, out)
        print(f"tree {n}: version {version} struct {tree:#x} names {names:#x} data {data:#x}: {len(files)} files")
        for full, lang, country, blob in files:
            tag = f" [lang {lang} country {country}]" if lang > 1 or country else ""
            print(f"  {full}{tag} {len(blob)}")


if __name__ == "__main__":
    main()
