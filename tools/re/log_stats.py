"""Latency and usage statistics from the reference's own log (splog*.txt).

The reference logs "Snipper: ready [N ms]" for every snip (time from the snip
request to a ready snipping window), plus screen geometry, DPI and the output
destination. The log is user data: read it in place, never copy it here.

Usage: python3 -I log_stats.py <splog.txt> [<splog.1.txt> ...]
"""

import collections
import re
import sys


def pct(sorted_values, p):
    return sorted_values[min(len(sorted_values) - 1, int(p * len(sorted_values)))]


def main():
    text = ""
    for path in sys.argv[1:]:
        with open(path, "rb") as fh:
            text += fh.read().decode("utf-8", "replace")
    ready = sorted(int(x) for x in re.findall(r"Snipper: ready \[(\d+) ms\]", text))
    if ready:
        print(f"snip ready: n={len(ready)} p50={pct(ready, .5)} p90={pct(ready, .9)} "
              f"p99={pct(ready, .99)} min={ready[0]} max={ready[-1]} ms")
    preload = sorted(int(x) for x in re.findall(r"Preloaded \d+ files: (\d+) ms", text))
    if preload:
        print(f"dll preload: n={len(preload)} p50={pct(preload, .5)} p99={pct(preload, .99)} ms")
    stamps = re.findall(r"^\[(\d{4}-\d\d-\d\d \d\d:\d\d:\d\d)", text, re.M)
    if stamps:
        print(f"span: {stamps[0]} .. {stamps[-1]}")
    for label, rx in (("screens", r"Screens: (\d+)"),
                      ("dpi", r"DPI = (\d+) , DPR = (\S+)"),
                      ("desktop", r"Background size: QSize\((\d+, \d+)\)"),
                      ("destination", r"destination: ([a-z ]+)")):
        print(f"{label}: {collections.Counter(re.findall(rx, text)).most_common(6)}")


if __name__ == "__main__":
    main()
