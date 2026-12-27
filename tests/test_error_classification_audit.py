# SPDX-License-Identifier: MIT OR Apache-2.0
"""STB-02 (ADR-109): fail() audit mirror.

`src/errors.rs` owns the prefix classification; this
test mirrors the rules over every literal
`fail("...")` site in `src/` and pins the audit-table
counts recorded in ADR-109 (SVC-01/ADR-111 adds two
`svc-stop-timeout` sites, service domain), so adding a
failure site
forces a deliberate classification review instead of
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
    ("net-", "device"), ("apic-", "device"),
    ("device-", "device"), ("virtio-", "device"),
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
        self.assertEqual(len(sites), 726)
        self.assertEqual(len({cls for _, cls in sites}), 145)
        self.assertEqual(
            Counter(domain_of(cls) for _, cls in sites),
            Counter({
                "kernel-invariant": 534,
                "resource": 105,
                "device": 56,
                "storage": 13,
                "process": 13,
                "service": 5,
            }))
        self.assertEqual(
            Counter(domain_of(cls) for cls in {c for _, c in sites}),
            Counter({
                "kernel-invariant": 102,
                "resource": 12,
                "device": 11,
                "storage": 9,
                "process": 7,
                "service": 4,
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
            "store-write-failed": "storage",
            "store-flush-uncertain": "storage",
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
        guest = (ROOT / "src/execution/unified_guest/mod.rs"
                 ).read_text(encoding="utf-8")
        self.assertNotIn('fail("console-echo"', console)
        # Only the wake state error still halts (below).
        self.assertEqual(console.count('fail("opcmd"'), 1)
        self.assertIn("[RT-CONTAINED] class=", guest)
        self.assertIn("contained_events", guest)
        # The wake/deliver state errors stay invariant
        # halts: containing them could wedge init.
        self.assertIn('fail("opcmd", init_id)', console)
        self.assertIn('fail("ipc-deliver"', guest)
        self.assertIn('fail("console-line"', console)

    def test_rt_fail_records_carry_domain(self):
        for relative in ("src/execution/mod.rs",
                         "src/boot/orchestrator/runtime.rs"):
            text = (ROOT / relative).read_text(encoding="utf-8")
            self.assertIn('" domain="', text, relative)
            self.assertIn("classify_fail_class(class)", text, relative)
        fixture = (ROOT / "scripts/test_storage_failures.py"
                   ).read_text(encoding="utf-8")
        self.assertIn("domain=storage detail=2", fixture)


if __name__ == "__main__":
    unittest.main()
