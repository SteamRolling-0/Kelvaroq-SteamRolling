# Copyright (C) 2026 the Kelvaroq contributors.
# SPDX-License-Identifier: GPL-3.0-or-later
"""Writes src/xma-tables.hex, the XMA2 decoder's tables, from FFmpeg's libavcodec/wmaprodata.h.

Usage: python -I xma_tables_from_ffmpeg.py <wmaprodata.h> [--out <file>] [--check]

Reads only wmaprodata.h (LGPL-2.1-or-later), in the form it has had since 2022: each prefix code
given as (symbol, length) pairs in code order, the code words being the canonical ones that order
and those lengths define. Writes the 8596-byte table file src/xma/facts.rs reads, little-endian:
- the magic KVXMTBL1 and the 28 critical band edges in Hz (critical_freq);
- seven prefix codes, each a u16 symbol count then, per symbol in symbol order, a u32 code word and
  a u8 length: scale factor differences (scale_table), scale factor runs (scale_rl_table),
  coefficient tables 0 (coef0_lens, coef0_syms) and 1 (coef1_table), four-value vectors (vec4_lens,
  vec4_syms), two-value vectors (vec2_table) and single values (vec1_table);
- the u16 skip column then the u16 level column of the symbols from 2 on of the scale factor runs
  (scale_rl_run, scale_rl_level) and of coefficient tables 0 and 1 (coef0_run, coef0_level,
  coef1_run, coef1_level);
- the u16 four-value vectors, then the u8 two-value vectors, four bits per value, first value in
  the top bits.
The vector codes number their symbols by increasing vector value, the escape symbol last.
--check compares with the file in place instead of writing, and fails on a difference.

Standard library only; the output depends on the input alone, so two runs give the same bytes.
"""

import argparse
import os
import re
import struct
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
DEFAULT_OUT = os.path.join(HERE, "..", "src", "xma-tables.hex")
SCRIPT = "gen/xma_tables_from_ffmpeg.py"
MAGIC = b"KVXMTBL1"
FILE_BYTES = 8596
BAND_EDGES = 28
RUN_LEVEL_FIRST = 2

HEADER = [
    "# XMA2 frame decoding tables (band edges, prefix codes, run-level and vector tables), as hex bytes.",
    f"# Generated from FFmpeg libavcodec/wmaprodata.h (LGPL-2.1-or-later) by {SCRIPT}.",
    "# Layout, little-endian (8596 bytes): magic KVXMTBL1; 28 u16 band edges in Hz; seven prefix codes, each a",
    "# u16 entry count then (u32 code, u8 length) per symbol: scale factor differences (121), scale factor runs",
    "# (120), coefficient tables 0 (272) and 1 (244), four-value vectors (127), two-value vectors (137), single",
    "# values (101); u16 skip then u16 level columns for the symbols from 2 of scale factor runs (118 each),",
    "# coefficient table 0 (270 each) and coefficient table 1 (242 each); u16 four-value vectors (126); u8",
    "# two-value vectors (136).",
]

ARRAY = re.compile(
    r"static\s+const\s+(?:\w+\s+)+?(\w+)\s*((?:\[[^\]]*\])+)\s*=\s*\{(.*?)\}\s*;", re.S
)
DEFINE = re.compile(r"^\s*#\s*define\s+(\w+)\s+(\d+)\s*$", re.M)
NUMBER = re.compile(r"-?(?:0[xX][0-9a-fA-F]+|\d+(?:\.\d*)?(?:[eE][-+]?\d+)?)[fF]?")


def fail(message):
    sys.exit(f"xma_tables_from_ffmpeg: {message}")


def strip_c_comments(text):
    out, at, n = [], 0, len(text)
    while at < n:
        if text.startswith("/*", at):
            end = text.find("*/", at + 2)
            if end < 0:
                fail("unterminated comment")
            at = end + 2
            out.append(" ")
        elif text.startswith("//", at):
            end = text.find("\n", at)
            at = n if end < 0 else end
        else:
            out.append(text[at])
            at += 1
    return "".join(out)


def parse_header(path):
    with open(path, encoding="utf-8") as f:
        text = strip_c_comments(f.read())
    defines = {name: int(value) for name, value in DEFINE.findall(text)}
    arrays = {}
    for name, _, body in ARRAY.findall(text):
        if name in arrays:
            fail(f"{name} is defined twice")
        arrays[name] = NUMBER.findall(body)
    return defines, arrays


def whole(name, token):
    if token.lower().lstrip("-").startswith("0x"):
        return int(token, 16)
    value = float(token.rstrip("fF"))
    if value != int(value):
        fail(f"{name}: {token} is not a whole number")
    return int(value)


def table(arrays, name, count):
    if name not in arrays:
        fail(f"{name} not found")
    values = [whole(name, token) for token in arrays[name]]
    if len(values) != count:
        fail(f"{name} holds {len(values)} values, {count} expected")
    return values


def pairs(arrays, name, count):
    flat = table(arrays, name, 2 * count)
    return [(flat[2 * k], flat[2 * k + 1]) for k in range(count)]


def canonical_code(entries, count):
    symbols = sorted(symbol for symbol, _ in entries)
    if symbols != list(range(count)):
        fail("a code does not list each of its symbols once")
    words = [None] * count
    at = 0
    for symbol, length in entries:
        if not 1 <= length <= 32 or at & ((1 << (32 - length)) - 1):
            fail(f"symbol {symbol}: length {length} does not fit the code")
        words[symbol] = (at >> (32 - length), length)
        at += 1 << (32 - length)
    if at != 1 << 32:
        fail("a code is not complete")
    return words


def vector_code(entries, count, width):
    escape = [length for symbol, length in entries if symbol == 0]
    vectors = sorted(symbol - 1 for symbol, _ in entries if symbol != 0)
    if len(escape) != 1 or len(vectors) != count - 1 or len(set(vectors)) != count - 1:
        fail("a vector code needs one escape and distinct vectors")
    if any(not 0 <= v < 1 << (4 * width) for v in vectors):
        fail("a vector value does not fit its nibbles")
    index = {v: k for k, v in enumerate(vectors)}
    renumbered = [(count - 1 if s == 0 else index[s - 1], length) for s, length in entries]
    return canonical_code(renumbered, count), vectors


def build(path):
    defines, arrays = parse_header(path)

    def size(name):
        if name not in defines:
            fail(f"#define {name} not found")
        return defines[name]

    n_scale = size("HUFF_SCALE_SIZE")
    n_scale_rl = size("HUFF_SCALE_RL_SIZE")
    n_coef0 = size("HUFF_COEF0_SIZE")
    n_coef1 = size("HUFF_COEF1_SIZE")
    n_vec4 = size("HUFF_VEC4_SIZE")
    n_vec2 = size("HUFF_VEC2_SIZE")
    n_vec1 = size("HUFF_VEC1_SIZE")

    bands = table(arrays, "critical_freq", BAND_EDGES)
    if bands != sorted(bands) or not all(0 < b < 1 << 16 for b in bands):
        fail("unexpected band edges")

    coef0 = list(zip(table(arrays, "coef0_syms", n_coef0), table(arrays, "coef0_lens", n_coef0)))
    vec4, vec4_values = vector_code(
        list(zip(table(arrays, "vec4_syms", n_vec4), table(arrays, "vec4_lens", n_vec4))), n_vec4, 4
    )
    vec2, vec2_values = vector_code(pairs(arrays, "vec2_table", n_vec2), n_vec2, 2)
    codes = [
        canonical_code(pairs(arrays, "scale_table", n_scale), n_scale),
        canonical_code(pairs(arrays, "scale_rl_table", n_scale_rl), n_scale_rl),
        canonical_code(coef0, n_coef0),
        canonical_code(pairs(arrays, "coef1_table", n_coef1), n_coef1),
        vec4,
        vec2,
        canonical_code(pairs(arrays, "vec1_table", n_vec1), n_vec1),
    ]
    columns = []
    for prefix, count in (("scale_rl", n_scale_rl), ("coef0", n_coef0), ("coef1", n_coef1)):
        for part in ("run", "level"):
            column = table(arrays, f"{prefix}_{part}", count)[RUN_LEVEL_FIRST:]
            if any(not 0 <= v < 1 << 16 for v in column):
                fail(f"{prefix}_{part}: a value does not fit 16 bits")
            columns.append(column)

    out = bytearray(MAGIC)
    out += struct.pack(f"<{BAND_EDGES}H", *bands)
    for words in codes:
        out += struct.pack("<H", len(words))
        for word, length in words:
            out += struct.pack("<IB", word, length)
    for column in columns:
        out += struct.pack(f"<{len(column)}H", *column)
    out += struct.pack(f"<{len(vec4_values)}H", *vec4_values)
    out += bytes(vec2_values)
    if len(out) != FILE_BYTES:
        fail(f"{len(out)} bytes instead of {FILE_BYTES}")
    return bytes(out)


def render(data):
    lines = HEADER + [data[at:at + 32].hex() for at in range(0, len(data), 32)]
    return "\n".join(lines) + "\n"


def main(argv):
    parser = argparse.ArgumentParser(description="Write src/xma-tables.hex from FFmpeg's wmaprodata.h.")
    parser.add_argument("header", help="path of libavcodec/wmaprodata.h")
    parser.add_argument("--out", default=DEFAULT_OUT, help="the table file (default: the crate's)")
    parser.add_argument("--check", action="store_true", help="compare with the file instead of writing")
    args = parser.parse_args(argv)
    text = render(build(args.header))
    if args.check:
        with open(args.out, encoding="utf-8", newline="") as f:
            if f.read() != text:
                fail(f"{args.out} differs from what the tables give")
        print(f"{args.out}: up to date")
        return
    with open(args.out, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    print(f"{args.out}: {FILE_BYTES} bytes")


if __name__ == "__main__":
    main(sys.argv[1:])
