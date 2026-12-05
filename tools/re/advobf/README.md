# ADVobfuscator string decoder

Offline decoder for the reference's encrypted string literals (settings
keys, menu texts, log formats, magics). Each literal is a small struct of
four layers {key byte, key-update op, byte op} plus the ciphertext, built on
the stack before a call to a decoder stub; `adv.py` reverses the layers,
`decstr.py` finds the structs in a decompiled function and annotates the
calls with the plain text.

```text
python3 -I tools/re/advobf/decstr.py <ea> [<ea>...]   # decoded strings of functions
python3 -I tools/re/advobf/scan.py <regex>            # functions whose decoded strings match
```

Inputs (read only): the offline decompilation in `re-cache/ida/` and the
reference executable (`SNIPASTE_EXE`, default `/mnt/d/Tools/Snipaste/Snipaste.exe`).
`dis.py` needs `capstone`.
