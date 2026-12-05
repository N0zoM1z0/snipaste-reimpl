"""Inventory of a reference install: one row per file with size, SHA-256,
PE kind and version resource. Prints a Markdown table.

Usage: python3 -I inventory.py <install_dir> [--pe-only]
"""

import hashlib
import os
import sys

import pefile


def pe_info(path):
    try:
        pe = pefile.PE(path, fast_load=True)
    except pefile.PEFormatError:
        return None
    pe.parse_data_directories(directories=[pefile.DIRECTORY_ENTRY["IMAGE_DIRECTORY_ENTRY_RESOURCE"]])
    machine = {0x8664: "x64", 0x14C: "x86", 0xAA64: "arm64"}.get(pe.FILE_HEADER.Machine, hex(pe.FILE_HEADER.Machine))
    kind = "DLL" if pe.FILE_HEADER.Characteristics & 0x2000 else "EXE"
    version = ""
    for fi in getattr(pe, "FileInfo", []) or []:
        for entry in fi:
            for st in getattr(entry, "StringTable", []):
                v = st.entries.get(b"FileVersion") or st.entries.get(b"ProductVersion")
                if v:
                    version = v.decode(errors="replace").strip()
    return f"{kind} {machine}", version


def main():
    root = sys.argv[1]
    pe_only = "--pe-only" in sys.argv
    print("| File | Kind | Version | Bytes | SHA-256 |")
    print("| --- | --- | --- | ---: | --- |")
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames.sort()
        for name in sorted(filenames):
            path = os.path.join(dirpath, name)
            rel = os.path.relpath(path, root).replace(os.sep, "/")
            if rel.startswith(("history/", "crashes/", "splog")) or rel == "config.ini":
                continue  # user data
            info = pe_info(path)
            if pe_only and not info:
                continue
            kind, version = info or ("data", "")
            with open(path, "rb") as fh:
                digest = hashlib.sha256(fh.read()).hexdigest()
            print(f"| `{rel}` | {kind} | {version} | {os.path.getsize(path):,} | `{digest}` |")


if __name__ == "__main__":
    main()
