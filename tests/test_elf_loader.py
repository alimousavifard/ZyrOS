#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""NV-04 ELF loader mutation suite (ADR-089).

Extracts the embedded ELF image bytes from src/process.rs and
replays them through an independent Python implementation of
the documented validation classes, then applies fuzz-style
mutations: every class the Rust parser rejects must reject
here with the same class name, so the fixture, the host model
and this checker cannot drift apart silently.
"""

import re
import struct
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CODE_VA = 0x400000
DATA_VA = 0x401000
GUARD_VA = 0x402000


def embedded_image(name):
    source = (ROOT / "src/process.rs").read_text()
    match = re.search(
        rf"pub static {name}: \[u8; (\d+)\] = \[(.*?)\];",
        source, re.S)
    assert match, f"{name} not found in src/process.rs"
    data = bytes(int(token, 16)
                 for token in re.findall(r"0x[0-9a-f]{2}", match.group(2)))
    assert len(data) == int(match.group(1)), f"{name} length drift"
    return data


def validate(data):
    """Mirror of parse_elf classes; returns entry or raises
    ValueError(class_name)."""
    def reject(cls):
        raise ValueError(cls)

    if len(data) < 64 or len(data) > 8192:
        reject("size")
    if data[0:4] != b"\x7fELF":
        reject("magic")
    if data[4] != 2:
        reject("class")
    if data[5] != 1:
        reject("data")
    if data[6] != 1 or data[7] != 0 \
            or struct.unpack_from("<I", data, 20)[0] != 1 \
            or struct.unpack_from("<I", data, 48)[0] != 0:
        reject("version")
    if struct.unpack_from("<H", data, 16)[0] != 2:
        reject("type")
    if struct.unpack_from("<H", data, 18)[0] != 62:
        reject("machine")
    entry, phoff = struct.unpack_from("<QQ", data, 24)
    ehsize, phentsize, phnum = struct.unpack_from("<HHH", data, 52)
    if ehsize != 64 or phentsize != 56 or phnum == 0 or phnum > 8:
        reject("phdr")
    if phoff < 64 or phoff + phnum * 56 > len(data):
        reject("phdr")
    segments = []
    mem_total = 0
    for index in range(phnum):
        base = phoff + index * 56
        p_type, flags = struct.unpack_from("<II", data, base)
        if p_type == 0:
            continue
        if p_type != 1:
            reject("phdr-type")
        if len(segments) >= 4:
            reject("segments")
        offset, vaddr = struct.unpack_from("<QQ", data, base + 8)
        filesz, memsz, align = struct.unpack_from("<QQQ", data, base + 32)
        if flags & ~0x7 or not flags & 0x4:
            reject("segment")
        if flags & 0x3 == 0x3:
            reject("wx")
        if memsz == 0 or filesz > memsz:
            reject("segment")
        if offset + filesz > len(data) or vaddr + memsz > 1 << 64:
            reject("segment")
        if align > 4096 or (align > 1 and align & (align - 1)):
            reject("segment")
        if align > 1 and vaddr % align != offset % align:
            reject("segment")
        mem_total += memsz
        if mem_total > 8192:
            reject("segment")
        segments.append((offset, vaddr, filesz, memsz, flags))
    if not segments:
        reject("phdr-type")
    for i, a in enumerate(segments):
        for b in segments[i + 1:]:
            if a[1] < b[1] + b[3] and b[1] < a[1] + a[3]:
                reject("overlap")
    for _offset, vaddr, _filesz, memsz, flags in segments:
        in_code = CODE_VA <= vaddr and vaddr + memsz <= DATA_VA
        in_data = DATA_VA + 16 <= vaddr and vaddr + memsz <= GUARD_VA
        placed = in_code if flags & 1 else \
            in_data if flags & 2 else in_code or in_data
        if not placed:
            reject("placement")
    if not any(flags & 1 and vaddr <= entry < vaddr + filesz
               for _o, vaddr, filesz, _m, flags in segments):
        reject("entry")
    return entry


class ElfLoaderTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.good = embedded_image("ELF_WORKLOAD_IMAGE")
        cls.bad = embedded_image("ELF_MALFORMED_IMAGE")

    def test_embedded_workload_validates(self):
        self.assertEqual(validate(self.good), CODE_VA + 0xB0)
        self.assertEqual(self.good[0x210:0x217], b"elf-ok\n")

    def test_malformed_twin_is_wx(self):
        with self.assertRaisesRegex(ValueError, "^wx$"):
            validate(self.bad)
        # The twin differs only in the text segment flags.
        diff = [i for i, (a, b) in enumerate(zip(self.good, self.bad))
                if a != b]
        self.assertEqual(diff, [68])

    def test_mutations_reject_with_exact_classes(self):
        cases = [
            (0, b"\x00", "magic"),
            (4, b"\x01", "class"),
            (5, b"\x02", "data"),
            (6, b"\x02", "version"),
            (7, b"\x03", "version"),
            (16, struct.pack("<H", 3), "type"),
            (18, struct.pack("<H", 0x28), "machine"),
            (52, struct.pack("<H", 63), "phdr"),
            (54, struct.pack("<H", 55), "phdr"),
            (56, struct.pack("<H", 9), "phdr"),
            (32, b"\xff\xff", "phdr"),
            (64, struct.pack("<I", 3), "phdr-type"),
            (64, struct.pack("<I", 2), "phdr-type"),
            (68, struct.pack("<I", 7), "wx"),
            (68, struct.pack("<I", 1), "segment"),
            (96, b"\xff\x0f", "segment"),
            (104, b"\x00\x00", "segment"),
            (72, b"\xff\xff", "segment"),
            (112, b"\x03\x00", "segment"),
            (128, b"\x01", "segment"),
            (136, b"\x00\x32\x40", "placement"),
            (80, b"\x00\x20\x40", "placement"),
            (24, b"\x00\x12\x40", "entry"),
            (24, b"\x00\x00\x50", "entry"),
        ]
        for offset, patch, cls in cases:
            mutated = bytearray(self.good)
            mutated[offset:offset + len(patch)] = patch
            with self.subTest(offset=offset, cls=cls):
                with self.assertRaisesRegex(ValueError, f"^{cls}$"):
                    validate(bytes(mutated))
        with self.assertRaisesRegex(ValueError, "^size$"):
            validate(self.good[:32])
        with self.assertRaisesRegex(ValueError, "^size$"):
            validate(bytes(8193))
        # Overlap: data segment moved into the text range.
        mutated = bytearray(self.good)
        struct.pack_into("<Q", mutated, 128, 0x100)
        struct.pack_into("<Q", mutated, 136, CODE_VA + 0x100)
        struct.pack_into("<I", mutated, 124, 4)
        with self.assertRaisesRegex(ValueError, "^overlap$"):
            validate(bytes(mutated))
        # vaddr + memsz overflow.
        mutated = bytearray(self.good)
        struct.pack_into("<Q", mutated, 136, (1 << 64) - 1)
        with self.assertRaisesRegex(ValueError, "^segment$"):
            validate(bytes(mutated))


if __name__ == "__main__":
    unittest.main()
