# SPDX-License-Identifier: MIT OR Apache-2.0
"""STB-02 (ADR-109): fail() audit mirror.

`src/errors.rs` owns the prefix classification; this
test mirrors the rules over every literal
`fail("...")` site in `src/` and pins the audit-table
counts recorded in ADR-109 (SVC-01/ADR-111 adds two
`svc-stop-timeout` sites, service domain; REC-01/
ADR-115 contains svc-stalled, store-submit/flush,
console-line, net-recv-park and one kill site, and
adds io-wake/io-block invariant sites; USR-01/ADR-116
adds the init-elf boot-load invariant sites and
removes the init-blob ones, +4 sites, same class
count; D-01/ADR-119 adds one node-device invariant
site, +1 site/class; AGT-01/ADR-120 adds agent-def
(x2) and agent-status invariant sites, +3 sites,
+2 classes; STO-01/ADR-124 adds io-owner/io-block/
io-wake sites on the format/absent paths, +3 sites,
same class count; FIX-AGT-03/ADR-125 adds one
agent-status invariant site in confirmation
resolution, +1 site, same class count; ADR-134 adds
two apic-firmware-timer refusal sites, +1 device
class; STO-07/ADR-140 adds io-owner/io-block/io-wake
plus install-format-step/bounds sites, +5 sites,
+2 storage classes; STO-08/ADR-141 adds one store-read
site on the data-partition mount scan, +1 site, same
class count; STO-15/ADR-148 adds ahci-store-read and
ahci-store-boot-append device sites, +2 sites,
+2 device classes; STO-16/ADR-149 generalizes that
install-state function over AHCI/NVMe with the class
passed in, so the two literal sites become dynamic
(ahci-/nvme- prefixes classify them), -2 literal
sites/classes; STO-17/ADR-150 adds io-owner/io-block/
io-wake plus gpt-repair-step/bounds sites, +5 sites,
+2 storage classes; STO-19/ADR-152 adds io-owner/
io-block plus store-big-alloc sites, +3 sites,
+1 storage class; VFS-01/ADR-154 adds one
store-big-alloc site on the path putbig, +1 site,
same class count; IPC-01/ADR-162 adds one
state invariant site on delegation grant apply,
+1 site, same class count), so adding a failure site forces a deliberate classification review instead of
silently growing an unclassified halt. The Rust host
tests pin the same representative classes against the
real implementation.
"""
import re
import unittest
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# Mirror of PREFIX_RULES in src/errors.rs, same order.
PREFIX_RULES = [
    ("store-", "storage"), ("storage-", "storage"),
    ("install-format-", "storage"), ("gpt-repair-", "storage"),
    ("net-", "device"), ("apic-", "device"),
    ("device-", "device"), ("virtio-", "device"),
    ("ahci-", "device"), ("nvme-", "device"),
    ("svc-", "service"), ("service-", "service"),
    ("child-", "process"), ("spawn-", "process"),
    ("process-", "process"), ("kill", "process"),
    ("capacity", "resource"), ("retained-capacity", "resource"),
    ("exhaustion", "resource"), ("quota-", "resource"),
    ("console-", "resource"), ("opcmd", "resource"),
    ("arena-claim", "resource"), ("frame-claim", "resource"),
    ("stack-claim", "resource"), ("table-claim", "resource"),
    ("tcb-alloc", "resource"), ("heap-alloc", "resource"),
    ("alloc", "resource"),
]


def domain_of(class_name):
    for prefix, domain in PREFIX_RULES:
        if class_name.startswith(prefix):
            return domain
    return "kernel-invariant"


def literal_fail_sites():
    sites = []
    for path in sorted((ROOT / "src").rglob("*.rs")):
        if path.name == "errors.rs":
            continue
        text = path.read_text(encoding="utf-8")
        for match in re.finditer(r'\bfail\(\s*"([a-z0-9-]+)"', text):
            sites.append((path.relative_to(ROOT).as_posix(),
                          match.group(1)))
    return sites


class AuditTests(unittest.TestCase):
    def test_audit_table_counts(self):
        sites = literal_fail_sites()
        self.assertEqual(len(sites), 755)
        self.assertEqual(len({cls for _, cls in sites}), 149)
        self.assertEqual(
            Counter(domain_of(cls) for _, cls in sites),
            Counter({
                "kernel-invariant": 560,
                "resource": 104,
                "device": 57,
                "storage": 18,
                "process": 12,
                "service": 4,
            }))
        self.assertEqual(
            Counter(domain_of(cls) for cls in {c for _, c in sites}),
            Counter({
                "kernel-invariant": 105,
                "resource": 11,
                "device": 11,
                "storage": 12,
                "process": 7,
                "service": 3,
            }))

    def test_representative_classes_match_rust_table(self):
        cases = {
            "child-state": "process",
            "spawn-service": "process",
            "svc-heartbeat": "service",
            "console-echo": "resource",
            "opcmd": "resource",
            "net-dma-claim": "device",
            "apic-alias": "device",
            "apic-firmware-timer": "device",
            "store-write-failed": "storage",
            "store-flush-uncertain": "storage",
            "install-format-bounds": "storage",
            "state": "kernel-invariant",
            "accounting": "kernel-invariant",
            "ipc-deliver": "kernel-invariant",
            "progress-watchdog": "kernel-invariant",
            "bogus": "kernel-invariant",
            "": "kernel-invariant",
        }
        for class_name, domain in cases.items():
            self.assertEqual(domain_of(class_name), domain, class_name)

    def test_contained_sites_no_longer_halt(self):
        console = (ROOT / "src/execution/unified_guest/console.rs"
                   ).read_text(encoding="utf-8")
        # ARCH-01: guest code is split across submodules;
        # audit the whole unified_guest directory.
        guest = "\n".join(
            path.read_text(encoding="utf-8")
            for path in sorted(
                (ROOT / "src/execution/unified_guest").glob("*.rs")))
        self.assertNotIn('fail("console-echo"', console)
        # Only the wake state error still halts (below).
        self.assertEqual(console.count('fail("opcmd"'), 1)
        self.assertIn("[RT-CONTAINED] class=", guest)
        self.assertIn("contained_events", guest)
        # The wake/deliver state errors stay invariant
        # halts: containing them could wedge init.
        self.assertIn('fail("opcmd", init_id)', console)
        self.assertIn('fail("ipc-deliver"', guest)
        # REC-01: console-line, net-recv-park and the
        # stall/storage halts are contained now.
        self.assertNotIn('fail("console-line"', console)
        self.assertNotIn('fail("svc-stalled"', guest)
        self.assertNotIn('fail("net-recv-park"', guest)
        io = (ROOT / "src/execution/unified_guest/io.rs"
              ).read_text(encoding="utf-8")
        self.assertNotIn('fail("store-', io)
        self.assertIn("contain_io_failure", io)
        self.assertIn("svc_auto_restart_check", guest)

    def test_rt_fail_records_carry_domain(self):
        for relative in ("src/execution/mod.rs",
                         "src/boot/orchestrator/runtime.rs"):
            text = (ROOT / relative).read_text(encoding="utf-8")
            self.assertIn('" domain="', text, relative)
            self.assertIn("classify_fail_class(class)", text, relative)
        fixture = (ROOT / "scripts/test_storage_failures.py"
                   ).read_text(encoding="utf-8")
        self.assertIn("domain=storage ", fixture)
        self.assertIn("action=readonly-recovery detail=2", fixture)


if __name__ == "__main__":
    unittest.main()
