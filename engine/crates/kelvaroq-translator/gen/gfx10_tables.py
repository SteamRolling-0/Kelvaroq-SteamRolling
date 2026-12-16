# Copyright (C) 2026 the Kelvaroq contributors.
# SPDX-License-Identifier: GPL-3.0-or-later
"""Writes the tables of `kelvaroq_translator::gfx10` (src/gfx10/isa/*.rs) from AMD's machine-readable
ISA description.

Usage: python -I gfx10_tables.py --isa <AMD's archive (.zip) or the folder of its XML files>
                                 [--out <folder>] [--check]

Reads amdgpu_isa_rdna2.xml, and amdgpu_isa_rdna1.xml and amdgpu_isa_cdna1.xml for the lines of
gfx10_deviations.tsv that cite them. Writes, in <folder> (by default the crate's src/gfx10/isa):
- scalar.rs, vector.rs, memory.rs: each encoding's named opcodes, with the register operands' widths
  of the scalar and vector ALU ones, and the widths of what the memory ones return and move;
- values.rs: the predefined operand values the SP3 text names.
--check compares with the files in place instead of writing, and fails on a difference.

Standard library only; the output depends on the inputs alone (no date, no path, no ordering left
to chance), so two runs give the same bytes.
"""

import argparse
import hashlib
import os
import sys
import zipfile
import xml.etree.ElementTree as ET

HERE = os.path.dirname(os.path.abspath(__file__))
DEVIATIONS = os.path.join(HERE, "gfx10_deviations.tsv")
DEFAULT_OUT = os.path.join(HERE, "..", "src", "gfx10", "isa")
SCRIPT = "crates/kelvaroq-translator/gen/gfx10_tables.py"

RDNA2 = "amdgpu_isa_rdna2.xml"
CITED = {"xml rdna1": "amdgpu_isa_rdna1.xml", "xml cdna1": "amdgpu_isa_cdna1.xml"}

TABLES = [
    ("SOP2", 128, ("ENC_SOP2",), "scalar"),
    ("SOPK", 32, ("ENC_SOPK", "SOPK_INST_LITERAL"), "scalar"),
    ("SOP1", 256, ("ENC_SOP1",), "scalar"),
    ("SOPC", 128, ("ENC_SOPC",), "scalar"),
    ("SOPP", 128, ("ENC_SOPP",), "scalar"),
    ("SMEM", 256, ("ENC_SMEM",), "scalar"),
    ("VOP2", 64, ("ENC_VOP2", "VOP2_INST_LITERAL"), "vector"),
    ("VOP1", 256, ("ENC_VOP1",), "vector"),
    ("VOPC", 256, ("ENC_VOPC",), "vector"),
    ("VOP3", 1024, (), "vector"),
    ("VOP3P", 128, ("ENC_VOP3P",), "vector"),
    ("VINTRP", 4, ("ENC_VINTRP",), "vector"),
    ("DS", 256, ("ENC_DS",), "memory"),
    ("MUBUF", 256, ("ENC_MUBUF",), "memory"),
    ("MTBUF", 16, ("ENC_MTBUF",), "memory"),
    ("MIMG", 256, ("ENC_MIMG",), "memory"),
    ("FLAT", 128, ("ENC_FLAT",), "memory"),
    ("GLOBAL", 128, ("ENC_FLAT_GLBL",), "memory"),
    ("SCRATCH", 128, ("ENC_FLAT_SCRATCH",), "memory"),
]
SIZES = {t[0]: t[1] for t in TABLES}
LITERAL_ONLY = ("SOPK_INST_LITERAL", "VOP2_INST_LITERAL")
VOP3_OWN = ("ENC_VOP3", "VOP3_SDST_ENC")
ALU = ("SOP2", "SOP1", "SOPC", "VOP2", "VOP1", "VOPC", "VOP3", "VOP3P")

MEMORY = {
    "ENC_SMEM": ("SDATA", "SDATA"),
    "ENC_DS": ("VDST", "DATA0"),
    "ENC_MUBUF": ("VDATA", "VDATA"),
    "ENC_MTBUF": ("VDATA", "VDATA"),
    "ENC_FLAT": ("VDST", "DATA"),
    "ENC_FLAT_GLBL": ("VDST", "DATA"),
    "ENC_FLAT_SCRATCH": ("VDST", "DATA"),
}
MEMORY_TABLES = ("SMEM", "DS", "MUBUF", "MTBUF", "FLAT", "GLOBAL", "SCRATCH")

SLOTS = {"SDST": 0, "VDST": 0, "SSRC0": 1, "SRC0": 1, "SSRC1": 2, "VSRC1": 2, "SRC1": 2, "SRC2": 3}
SOURCES = ("SSRC0", "SSRC1", "SRC0", "SRC1", "SRC2", "VSRC1")
SHAPED = ("ENC_SOP1", "ENC_SOP2", "ENC_SOPC", "ENC_VOP1", "ENC_VOP2", "ENC_VOPC", "ENC_VOP3",
          "VOP3_SDST_ENC", "ENC_VOP3P", "VOP2_INST_LITERAL")

HWREGS = ("HW_REG_MODE", "HW_REG_SHADER_FLAT_SCRATCH_LO", "HW_REG_SHADER_FLAT_SCRATCH_HI",
          "HW_REG_POPS_PACKER")
MESSAGES = ("MSG_GS", "MSG_GS_DONE", "MSG_ORDERED_PS_DONE", "MSG_GS_ALLOC_REQ")
GS_OPS = ("GS_OP_NOP", "GS_OP_CUT", "GS_OP_EMIT", "GS_OP_EMIT_CUT")
UNNAMED_TARGETS = ("pos4",)

MIT = """Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE."""

SUBJECTS = {
    "scalar": "GFX10 scalar opcode tables (SOP2, SOPK, SOP1, SOPC, SOPP, SMEM)",
    "vector": "GFX10 vector ALU opcode tables (VOP2, VOP1, VOPC, VOP3, VOP3P, VINTRP)",
    "memory": "GFX10 memory opcode tables (DS, MUBUF, MTBUF, MIMG, FLAT, GLOBAL, SCRATCH)",
    "values": "GFX10 predefined operand values named by the SP3 text",
}


class Failure(Exception):
    pass


def read_sources(isa):
    """The XML files by name, as bytes, from AMD's archive or from a folder."""
    wanted = [RDNA2] + sorted(set(CITED.values()))
    out = {}
    if os.path.isdir(isa):
        for name in wanted:
            with open(os.path.join(isa, name), "rb") as f:
                out[name] = f.read()
    else:
        with zipfile.ZipFile(isa) as z:
            for name in wanted:
                out[name] = z.read(name)
    return out


class Description:
    """One XML file: the name of each table's opcodes, and the register operands of each name."""

    def __init__(self, data, label):
        root = ET.fromstring(data)
        document = root.find("Document")
        if document.findtext("License") != "MIT":
            raise Failure("%s: not under the MIT licence" % label)
        self.label = label
        self.release = document.findtext("ReleaseDate")
        self.schema = document.findtext("SchemaVersion")
        isa = root.find("ISA")
        self.names = {t[0]: {} for t in TABLES}
        self.shapes = {}
        self.sources = {}
        self.carry_out = set()
        self.moves = {}
        own = {}
        by_encoding = {}
        for table, _, encodings, _ in TABLES:
            for encoding in encodings:
                by_encoding[encoding] = table
        for instruction in isa.find("Instructions"):
            name = instruction.findtext("InstructionName").lower()
            for form in instruction.iter("InstructionEncoding"):
                encoding = form.findtext("EncodingName")
                condition = form.findtext("EncodingCondition")
                opcode = int(form.findtext("Opcode"))
                if encoding in LITERAL_ONLY and condition != "default":
                    continue
                if encoding in by_encoding:
                    self.put(self.names[by_encoding[encoding]], opcode, name)
                if encoding in VOP3_OWN:
                    self.put(own, opcode, name)
                if encoding == "VOP3_SDST_ENC":
                    self.carry_out.add(name)
                if encoding in SHAPED and condition == "default":
                    self.shape(name, encoding, form)
                if encoding in MEMORY and condition == "default":
                    self.move(name, encoding, form)
        vop3 = self.names["VOP3"]
        for opcode in range(SIZES["VOP3"]):
            if opcode < 0x100:
                name = self.names["VOPC"].get(opcode)
            elif opcode < 0x140:
                name = self.names["VOP2"].get(opcode - 0x100)
            elif 0x180 <= opcode < 0x200:
                name = self.names["VOP1"].get(opcode - 0x180)
            else:
                name = own.get(opcode)
            if name is not None:
                vop3[opcode] = name
        for table, size, _, _ in TABLES:
            for opcode in self.names[table]:
                if opcode >= size:
                    raise Failure("%s: %s opcode %#x past its field" % (label, table, opcode))
        self.values = {}
        for kind in isa.find("OperandTypes"):
            self.values[kind.findtext("OperandTypeName")] = [
                (int(v.findtext("Value")), v.findtext("Name"))
                for v in kind.iter("PredefinedValue")
            ]

    def put(self, table, opcode, name):
        if table.get(opcode, name) != name:
            raise Failure("%s: two names at one opcode: %s, %s" % (self.label, table[opcode], name))
        table[opcode] = name

    def shape(self, name, encoding, form):
        widths = self.shapes.setdefault(name, [0, 0, 0, 0])
        count = 0
        for operand in form.iter("Operand"):
            field = operand.findtext("FieldName")
            if field in SOURCES and operand.get("Input") == "true":
                count += 1
            if field not in SLOTS or (encoding == "VOP3_SDST_ENC" and field == "SDST"):
                continue
            slot = SLOTS[field]
            dwords = (int(operand.findtext("OperandSize")) + 31) // 32
            if widths[slot] not in (0, dwords):
                raise Failure("%s: %s %s is %d and %d dwords wide"
                              % (self.label, name, field, widths[slot], dwords))
            widths[slot] = dwords
        if encoding in ("ENC_VOP3", "VOP3_SDST_ENC", "ENC_VOP3P"):
            if self.sources.get(name, count) != count:
                raise Failure("%s: %s has two source counts" % (self.label, name))
            self.sources[name] = count


    def move(self, name, encoding, form):
        widths = [0, 0]
        for operand in form.iter("Operand"):
            field = operand.findtext("FieldName")
            for slot, wanted in enumerate(MEMORY[encoding]):
                if field == wanted:
                    widths[slot] = (int(operand.findtext("OperandSize")) + 31) // 32
        if self.moves.setdefault(name, widths) != widths:
            raise Failure("%s: %s moves two widths" % (self.label, name))


def parse_operands(text, line):
    widths = [0, 0, 0, 0]
    count = 0
    for item in text.split():
        field, _, bits = item.partition(":")
        if field not in SLOTS or not bits.isdigit():
            raise Failure("line %d: bad operand %r" % (line, item))
        widths[SLOTS[field]] = (int(bits) + 31) // 32
        if field in SOURCES:
            count += 1
    return widths, count


def read_deviations(path):
    rows = []
    seen = set()
    with open(path, encoding="utf-8") as f:
        for number, raw in enumerate(f, 1):
            text = raw.rstrip("\n")
            if not text or text.startswith("#"):
                continue
            cells = text.split("\t")
            if len(cells) not in (4, 5):
                raise Failure("line %d: %d columns" % (number, len(cells)))
            table, opcode, name, source = cells[:4]
            operands = cells[4] if len(cells) == 5 else ""
            if table not in SIZES:
                raise Failure("line %d: no table %s" % (number, table))
            code = int(opcode, 16)
            if not opcode.startswith("0x") or code >= SIZES[table]:
                raise Failure("line %d: opcode %s" % (number, opcode))
            if (table, code) in seen:
                raise Failure("line %d: %s %s twice" % (number, table, opcode))
            seen.add((table, code))
            if name != "-" and (name != name.lower() or not name.replace("_", "").isalnum()):
                raise Failure("line %d: name %r" % (number, name))
            cited = source in CITED
            if not (cited or source == "engine"
                    or (source.startswith("guide ") and " p. " in source)):
                raise Failure("line %d: source %r" % (number, source))
            if operands and (cited or table not in ALU or name == "-"):
                raise Failure("line %d: operands where the source or the table gives none" % number)
            rows.append((number, table, code, None if name == "-" else name, source, operands))
    return rows


def build(sources, deviations_path):
    rdna2 = Description(sources[RDNA2], RDNA2)
    cited = {key: Description(sources[name], name) for key, name in CITED.items()}
    rows = read_deviations(deviations_path)
    tables = {}
    for table, _, _, _ in TABLES:
        tables[table] = {code: (name, rdna2, None) for code, name in rdna2.names[table].items()}
    for number, table, code, name, source, operands in rows:
        current = tables[table].get(code, (None,))[0]
        if current == name:
            raise Failure("line %d: %s %#x is already %s in %s"
                          % (number, table, code, name or "unnamed", RDNA2))
        if source in CITED:
            other = cited[source]
            if name is None or other.names[table].get(code) != name:
                raise Failure("line %d: %s has no %s at %s %#x"
                              % (number, CITED[source], name, table, code))
            tables[table][code] = (name, other, None)
        elif name is None:
            del tables[table][code]
        else:
            tables[table][code] = (name, None, parse_operands(operands, number) if operands else None)
    for table, low in (("VOP3", 0x140), ("VOP3P", 0)):
        for code, (name, origin, given) in tables[table].items():
            own = code >= 0x200 or low <= code < 0x180
            count = origin.sources.get(name, 0) if origin is not None else (given or (0, 0))[1]
            if own and count == 0:
                raise Failure("%s %#x %s: no source count" % (table, code, name))
    return rdna2, cited, rows, tables


def entry(table, code, name, origin, given):
    if table in MEMORY_TABLES:
        returned, data = origin.moves.get(name, (0, 0)) if origin is not None else (0, 0)
        return "mem(%s, %s, %d, %d)," % (hexcode(table, code), quote(name), returned, data)
    if table not in ALU:
        return "op(%s, %s)," % (hexcode(table, code), quote(name))
    widths, sources, carry_out = [0, 0, 0, 0], 0, False
    if origin is not None:
        widths = origin.shapes.get(name, widths)
        sources = origin.sources.get(name, 0) if table in ("VOP3", "VOP3P") else 0
        carry_out = table == "VOP3" and name in origin.carry_out
    elif given is not None:
        widths, sources = given
        if table not in ("VOP3", "VOP3P"):
            sources = 0
    return "alu(%s, %s, [%s], %d, %s)," % (
        hexcode(table, code), quote(name), ", ".join(str(w) for w in widths), sources,
        "true" if carry_out else "false")


def hexcode(table, code):
    return "0x%0*X" % (3 if SIZES[table] > 256 else 2, code)


def quote(text):
    return '"%s"' % text


def header(subject, digests, deviations_digest, description):
    lines = [
        "// Kelvaroq: %s" % subject,
        "// Copyright (c) 2026 Advanced Micro Devices, Inc., or its affiliates.",
        "// SPDX-License-Identifier: MIT",
        "//",
    ]
    lines += [("// " + line).rstrip() for line in MIT.split("\n")]
    lines += [
        "//",
        "// Generated from AMD's machine-readable ISA description (AMD Public Use, MIT, schema %s,"
        % description.schema,
        "// released %s) by %s; do not edit by hand." % (description.release, SCRIPT),
        "// SHA-256 of the files read:",
    ]
    for name, digest in digests:
        lines.append("//   %s %s" % (digest, name))
    lines += [
        "//   %s gen/gfx10_deviations.tsv" % deviations_digest,
        "// Regenerate: python -I %s --isa <AMD's archive>" % SCRIPT,
        "",
    ]
    return lines


def render(sources, deviations_path):
    rdna2, cited, rows, tables = build(sources, deviations_path)
    digests = [(name, hashlib.sha256(sources[name]).hexdigest()) for name in sorted(sources)]
    with open(deviations_path, "rb") as f:
        deviations_digest = hashlib.sha256(f.read()).hexdigest()
    files = {}
    for part in ("scalar", "vector", "memory"):
        lines = header(SUBJECTS[part], digests, deviations_digest, rdna2)
        lines.append("//! %s, by opcode." % SUBJECTS[part].replace("GFX10", "The GFX10", 1))
        lines.append("")
        lines.append({"scalar": "use super::{Opcode, alu, mem, op};",
                      "vector": "use super::{Opcode, alu, op};",
                      "memory": "use super::{Opcode, mem, op};"}[part])
        for table, _, _, file in TABLES:
            if file != part:
                continue
            named = tables[table]
            lines.append("")
            lines.append("/// %s: %d named opcodes." % (table, len(named)))
            lines.append("pub(super) const %s: &[Opcode] = &[" % table)
            for code in sorted(named):
                name, origin, given = named[code]
                lines.append("    " + entry(table, code, name, origin, given))
            lines.append("];")
        files[part + ".rs"] = lines
    files["values.rs"] = values(rdna2, digests, deviations_digest)
    return {name: "\n".join(lines) + "\n" for name, lines in files.items()}, rows


def pick(values, kind, names):
    found = dict((name, value) for value, name in values[kind])
    missing = [name for name in names if name not in found]
    if missing:
        raise Failure("%s lacks %s" % (kind, ", ".join(missing)))
    return [(found[name], name) for name in names]


def values(rdna2, digests, deviations_digest):
    v = rdna2.values
    lines = header(SUBJECTS["values"], digests, deviations_digest, rdna2)
    lines += [
        "//! The predefined operand values of AMD's description that the SP3 text prints by name.",
        "",
        "/// Operand codes 0 to 254 (OPR_SRC), lowercase; empty where the description names none.",
    ]
    codes = [""] * 255
    for value, name in v["OPR_SRC"]:
        if value < 255:
            codes[value] = name.lower()
    lines.append("pub(crate) const OPERAND_CODES: [&str; 255] = [")
    lines += ["    %s," % quote(name) for name in codes]
    lines.append("];")
    for const, kind, names, what in (
        ("HARDWARE_REGISTERS", "OPR_HWREG", HWREGS, "Hardware registers named in `hwreg(...)`"),
        ("MESSAGES", "OPR_SENDMSG", MESSAGES, "Messages named in `sendmsg(...)`"),
        ("GS_OPERATIONS", "OPR_SENDMSG", GS_OPS, "Geometry operations named in `sendmsg(...)`"),
    ):
        lines += ["", "/// %s (%s)." % (what, kind),
                  "pub(crate) const %s: &[(u16, &str)] = &[" % const]
        for value, name in pick(v, kind, names):
            lines.append("    (%d, %s)," % (value, quote(name)))
        lines.append("];")
    lines += ["", "/// Export targets (OPR_TGT).", "pub(crate) const EXPORT_TARGETS: &[(u16, &str)] = &["]
    for value, name in sorted(v["OPR_TGT"]):
        if name not in UNNAMED_TARGETS:
            lines.append("    (%d, %s)," % (value, quote(name)))
    lines.append("];")
    return lines


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--isa", required=True)
    parser.add_argument("--out", default=DEFAULT_OUT)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    try:
        files, rows = render(read_sources(args.isa), DEVIATIONS)
    except Failure as e:
        sys.exit("gfx10_tables: %s" % e)
    differ = []
    for name in sorted(files):
        path = os.path.join(args.out, name)
        data = files[name].encode("utf-8")
        if args.check:
            try:
                with open(path, "rb") as f:
                    same = f.read() == data
            except FileNotFoundError:
                same = False
            if not same:
                differ.append(name)
        else:
            os.makedirs(args.out, exist_ok=True)
            with open(path, "wb") as f:
                f.write(data)
    counts = {}
    for row in rows:
        key = row[4].split(" p. ")[0]
        counts[key] = counts.get(key, 0) + 1
    print("gfx10_tables: %d departures applied (%s)"
          % (len(rows), ", ".join("%s %d" % kv for kv in sorted(counts.items()))))
    if differ:
        sys.exit("gfx10_tables: differs from the files in place: %s" % ", ".join(differ))


if __name__ == "__main__":
    main()
