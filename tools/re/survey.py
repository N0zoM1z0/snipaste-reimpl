"""String-level survey of Snipaste.exe, written to an output directory:

  settings-keys.txt  "Group/key" literals (QSettings keys used with a group)
  bare-keys.txt      lower_snake_case literals that look like setting names
  rtti-classes.txt   MSVC RTTI type names (one class per line, demangled lightly)
  imports.txt        imported DLLs and functions
  utf16be.txt        UTF-16BE strings (Qt resource names and QStringLiterals)

Usage: python3 -I survey.py <Snipaste.exe> <out_dir>
"""

import os
import re
import sys

import pefile

GROUPS = (
    "General", "Hotkey", "Hotkey2", "Interface", "Snip", "Paste", "Output", "Update", "Misc",
    "Internal", "Annotate", "OCR", "Log", "Startup", "Tray", "Notification", "Clipboard",
)


def ascii_strings(data, minlen=4):
    for m in re.finditer(rb"[\x20-\x7e]{%d,}" % minlen, data):
        yield m.group().decode("ascii")


def utf16be_strings(data, minlen=3):
    for m in re.finditer(rb"(?:\x00[\x20-\x7e]){%d,}" % minlen, data):
        yield m.group().decode("utf-16-be")


def main():
    exe, out = sys.argv[1], sys.argv[2]
    os.makedirs(out, exist_ok=True)
    data = open(exe, "rb").read()
    strs = list(ascii_strings(data))

    key_re = re.compile(r"^(%s)/[A-Za-z_0-9/]+$" % "|".join(GROUPS))
    keys = sorted({s for s in strs if key_re.match(s)})
    with open(os.path.join(out, "settings-keys.txt"), "w") as fh:
        fh.write("\n".join(keys) + "\n")

    bare = sorted({s for s in strs if re.fullmatch(r"[a-z][a-z0-9]*(_[a-z0-9]+)+", s) and len(s) <= 48})
    with open(os.path.join(out, "bare-keys.txt"), "w") as fh:
        fh.write("\n".join(bare) + "\n")

    rtti = set()
    for m in re.finditer(rb"\.\?A[VU]([A-Za-z0-9_@?$]+?)@@", data):
        name = m.group(1).decode()
        if name.startswith(("std@", "?$")):
            continue
        parts = name.split("@")
        rtti.add("::".join(reversed(parts)))
    with open(os.path.join(out, "rtti-classes.txt"), "w") as fh:
        fh.write("\n".join(sorted(rtti)) + "\n")

    pe = pefile.PE(data=data)
    with open(os.path.join(out, "imports.txt"), "w") as fh:
        for d in pe.DIRECTORY_ENTRY_IMPORT:
            names = [i.name.decode() if i.name else f"#{i.ordinal}" for i in d.imports]
            fh.write(f"{d.dll.decode()} ({len(names)})\n")
            for n in names:
                fh.write(f"    {n}\n")

    with open(os.path.join(out, "utf16be.txt"), "w") as fh:
        fh.write("\n".join(utf16be_strings(data)) + "\n")

    print(f"{len(keys)} group keys, {len(bare)} bare keys, {len(rtti)} RTTI classes")


if __name__ == "__main__":
    main()
