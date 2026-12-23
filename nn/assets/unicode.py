"""Packs the Unicode tables of transcribe.cpp into unicode.bin.

usage: python unicode.py <src/arch/cohere_v2/unicode_data.inc> <unicode.bin>

unicode.bin holds, for each table in TABLES order, a little-endian u32 count and that many u32 values.
"""

import re
import struct
import sys

TABLES = [
    "kMajorStart", "kMajorClass", "kPySpace", "kPyDigit", "kCcc", "kNfkdIndex", "kNfkdData", "kCompose",
    "kFoldIndex", "kFoldData", "kGraphemeCat", "kInCBExtend", "kInCBLinker",
]

source = open(sys.argv[1], encoding="utf-8").read()
enum = re.search(r"enum GraphemeCat[^{]*\{([^}]*)\}", source).group(1)
categories = {name: index for index, name in enumerate(re.findall(r"\w+", enum))}
out = bytearray()
for table in TABLES:
    body = re.search(rf"constexpr \w+ {table}\[[^=]*=\s*(.*?);", source, re.S).group(1)
    if table == "kMajorClass":
        values = [ord(c) for c in "".join(re.findall(r'"([^"]*)"', body))]
    else:
        body = re.sub(r"\(?(\w+) << 8\)? \| (\w+)", lambda m: str(int(m[1].rstrip("u"), 0) << 8 | int(m[2].rstrip("u"), 0)), body)
        values = [categories[t] if t in categories else int(t.rstrip("u"), 0) for t in re.findall(r"\w+", body)]
    out += struct.pack(f"<I{len(values)}I", len(values), *values)
    print(table, len(values))
open(sys.argv[2], "wb").write(out)
