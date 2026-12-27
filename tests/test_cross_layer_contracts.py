# SPDX-License-Identifier: MIT OR Apache-2.0
"""TEST-03 (ADR-114): cross-layer contract source audit.

Each layer of the node pins its own numbers in its own
host tests, but the contracts *between* layers live in
two places at once: the ABI crate and the process
model, the supervisor table and init's assembly blob,
the quota model and the syscall boundary, the storage
mount classification and the boot append, the SDK
wrappers and the frozen numbers. This test parses the
real constants on both sides of each boundary and
compares them semantically, so a drift on either side
fails here instead of in a QEMU boot.
"""
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def read(rel):
    return (ROOT / rel).read_text(encoding="utf-8")


def segment(text, start, end):
    """The slice of text from marker start to marker end."""
    begin = text.index(start)
    return text[begin:text.index(end, begin)]


def abi_consts():
    """Every numeric constant in the ABI numbers module,
    evaluated (plain, hex and shift forms only)."""
    numbers = read("crates/zyros-abi/src/numbers.rs")
    consts = {}
    for name, expr in re.findall(
            r"pub const (\w+): (?:u64|i64|usize|u16|u32) = ([^;]+);",
            numbers):
        expr = expr.strip()
        if "<<" in expr:
            base, shift = expr.split("<<")
            consts[name] = int(base.strip(), 0) << int(shift.strip(), 0)
        else:
            consts[name] = int(expr, 0)
    return consts


def service_table():
    """(id, name) pairs from SERVICE_TABLE, in table order."""
    process = read("src/process.rs")
    table = segment(process, "pub const SERVICE_TABLE", "\n];")
    return [(int(svc_id), name) for svc_id, name in
            re.findall(r'id: (\d+),\s*\n\s*name: "(\w+)"', table)]


def reply_slots():
    """Operator reply (offset, text) slots the kernel
    writes into init's data page, in slot order."""
    guest = read("src/execution/unified_guest/mod.rs")
    block = segment(guest, "for (offset, text) in [", "] {")
    # Comments sit between some offsets and their text;
    # no reply text contains a comment marker.
    block = re.sub(r"//[^\n]*", "", block)
    slots = []
    for offset, text in re.findall(
            r'\(\s*(\d+)(?:u64)?,\s*b"((?:[^"\\]|\\.)*)"\s*\.as_slice\(\)\s*,?\s*\)',
            block):
        decoded = bytes(text, "utf-8").decode("unicode_escape")
        slots.append((int(offset), decoded))
    return slots


def handler_reply_index(programs, label):
    """The reply-slot index init loads in a handler."""
    start = programs.index(label + ":")
    match = re.search(r"mov al, (\d+)", programs[start:start + 500])
    assert match, f"no reply index in {label}"
    return int(match.group(1))


class KernelInitContractTests(unittest.TestCase):
    def test_node_line_bytes_single_source(self):
        abi = abi_consts()
        self.assertEqual(abi["NODE_LINE_BYTES"], 256)
        process = read("src/process.rs")
        # The model re-exports the ABI constant; no second
        # literal definition may drift from it.
        self.assertIn(
            "pub const NODE_LINE_BYTES: usize = abi::NODE_LINE_BYTES;",
            process)
        self.assertNotRegex(
            process, r"pub const NODE_LINE_BYTES: usize = \d+;")
        # Both kernel cap checks use the constant: the
        # SYS_NODE buffer cap must equal it exactly and a
        # SYS_WRITE may carry at most one whole node line.
        syscall = read("src/execution/unified_guest/syscall.rs")
        self.assertIn("frame.rsi != NODE_LINE_BYTES as u64", syscall)
        self.assertIn("len > NODE_LINE_BYTES as u64", syscall)
        user_memory = read("src/execution/unified_guest/user_memory.rs")
        self.assertIn("let cap = NODE_LINE_BYTES as u64;", user_memory)

    def test_init_accepts_variable_length_node_line(self):
        abi = abi_consts()
        programs = read("src/execution/programs.rs")
        # The old fixed-length health check is gone.
        self.assertNotIn("cmp rax, 127", programs)
        block = segment(programs, "zyros_init_blob_op_node_line:",
                        "zyros_init_blob_op_spawn:")
        # Init passes the ABI cap (assembly literal, pinned
        # to the parsed constant) and accepts any positive
        # length up to it: signed errno or over-cap faults,
        # every in-between length is written whole.
        cap = int(re.search(r"mov esi, (\d+)", block).group(1))
        self.assertEqual(cap, abi["NODE_LINE_BYTES"])
        bound = int(re.search(r"cmp rax, (\d+)", block).group(1))
        self.assertEqual(bound, abi["NODE_LINE_BYTES"])
        self.assertIn("test rax, rax", block)
        self.assertIn("jle zyros_init_blob_bad", block)
        self.assertIn("ja zyros_init_blob_bad", block)

    def test_init_errno_literals_match_abi(self):
        abi = abi_consts()
        programs = read("src/execution/programs.rs")
        compared = {int(value) for value in
                    re.findall(r"cmp rax, (-\d+)", programs)}
        # Exactly the errnos init distinguishes, each the
        # negation of the frozen ABI value.
        expected = {-abi[name] for name in (
            "EPERM", "ENOENT", "ECHILD", "EAGAIN", "ENOMEM",
            "EFAULT", "EINVAL", "EPIPE", "ENOSYS")}
        self.assertEqual(compared, expected)

    def test_init_syscall_placeholders_bind_abi(self):
        programs = read("src/execution/programs.rs")
        placeholders = set(re.findall(r"\{(SYS_\w+)\}", programs))
        bindings = dict(re.findall(
            r"(\w+) = const zyros_abi::(\w+),", programs))
        # Every syscall number init assembles comes from
        # the ABI crate under its own name, never a literal.
        self.assertEqual(placeholders, set(bindings))
        for name, bound in bindings.items():
            self.assertEqual(name, bound)
            self.assertIn(name, abi_consts())


class SupervisorInitContractTests(unittest.TestCase):
    def test_status_line_names_match_service_table(self):
        table = service_table()
        self.assertEqual([svc_id for svc_id, _ in table],
                         list(range(1, len(table) + 1)))
        process = read("src/process.rs")
        status = segment(process, "pub fn format_status_line",
                         "pub struct OperatorState")
        names = re.findall(r'b"(\w+)"',
                           re.search(r"const NAMES[^=]*= \[([^\]]*)\]",
                                     status).group(1))
        # Short operator names are the table names minus
        # the svc suffix, in table order.
        self.assertEqual(names, [name.removesuffix("svc")
                                 for _, name in table])
        # The operator parser accepts exactly those names
        # for exactly those service ids.
        parsed = {(op, name): (variant, int(svc_id)) for op, name, variant, svc_id
                  in re.findall(
                      r'b"svc (start|stop|restart) (\w+)" => '
                      r"svc_command\(ServiceControlOp::(\w+), (\d+)\)",
                      process)}
        for svc_id, name in table:
            short = name.removesuffix("svc")
            for op in ("start", "stop", "restart"):
                self.assertEqual(parsed[(op, short)],
                                 (op.capitalize(), svc_id))

    def test_svc_operator_codes_match_init_dispatch(self):
        process = read("src/process.rs")
        code = segment(process, "Self::SvcControl { op, service } => {",
                       "Self::NetStopped")
        bases = {int(svc): int(base) for svc, base in
                 re.findall(r"(\d+) => (\d+),",
                            segment(code, "let base = match service {",
                                    "};"))}
        op_offsets = {op: int(offset) for op, offset in re.findall(
            r"ServiceControlOp::(\w+) => (\d+),", code)}
        self.assertEqual(op_offsets,
                         {"Start": 0, "Stop": 1, "Restart": 2})
        programs = read("src/execution/programs.rs")
        svc_ids = [int(value) for value in re.search(
            r"zyros_init_blob_svc_ids:\s*\.byte ([\d, ]+)",
            programs).group(1).split(",")]
        # Init decodes sel = (code - 14) / 3 over its own
        # id order; the kernel base for each service must
        # land on that same block.
        self.assertEqual(sorted(svc_ids),
                         [svc_id for svc_id, _ in service_table()])
        for index, svc_id in enumerate(svc_ids):
            self.assertEqual(bases[svc_id], 14 + 3 * index, svc_id)
        # Init's execution table is sel-major, op-minor in
        # start/stop/restart order; unreachable entries
        # (validation-only stop/restart) dispatch to bad.
        handlers = re.findall(
            r"\.word zyros_init_blob_(\w+) - zyros_init_blob_svc_table",
            segment(programs, "zyros_init_blob_svc_table:",
                    "zyros_init_blob_svc_ids:"))
        short = {svc_id: name.removesuffix("svc")
                 for svc_id, name in service_table()}
        self.assertEqual(len(handlers), 3 * len(svc_ids))
        for index, svc_id in enumerate(svc_ids):
            for op_index, op in enumerate(("start", "stop", "restart")):
                handler = handlers[3 * index + op_index]
                self.assertIn(
                    handler,
                    ("bad", f"op_svc_{op}_{short[svc_id]}"),
                    f"svc {svc_id} {op}")
        # The svc code range init accepts is exactly the
        # kernel's 14..=14+3*services-1, with NetStopped
        # one past the end on both sides.
        top = 14 + 3 * len(svc_ids) - 1
        self.assertIn(f"cmp rax, {top}", programs)
        net_stopped = int(re.search(r"Self::NetStopped => (\d+),",
                                    process).group(1))
        self.assertEqual(net_stopped, top + 1)
        self.assertIn(f"cmp rax, {net_stopped}", programs)

    def test_reply_slots_match_init_lengths_and_handlers(self):
        slots = reply_slots()
        # 128-byte slots from +1024; init addresses them
        # as index << 7 + 1024, so the shift must be the
        # slot size the kernel writes.
        for index, (offset, _text) in enumerate(slots):
            self.assertEqual(offset, 1024 + 128 * index)
        programs = read("src/execution/programs.rs")
        reply = segment(programs, "zyros_init_blob_reply:",
                        "zyros_init_blob_reply_lens:")
        shift = int(re.search(r"shl rax, (\d+)", reply).group(1))
        self.assertEqual(1 << shift, 128)
        self.assertIn("lea rdi, [r12 + rax + 1024]", reply)
        # Init's exact-length table covers every slot the
        # kernel writes, byte for byte.
        lens_block = programs[programs.index(
            "zyros_init_blob_reply_lens:"):]
        lens = []
        for line in lens_block.splitlines()[1:]:
            match = re.match(r"\s*\.byte ([\d, ]+)$", line)
            if not match:
                break
            lens.extend(int(value) for value in
                        match.group(1).split(","))
        self.assertEqual(lens, [len(text) for _offset, text in slots])
        # The svc/note/net handlers select the slot whose
        # text says what the handler did.
        expected = {
            "zyros_init_blob_op_svc_stop_net": "svc stop net: stopped\n",
            "zyros_init_blob_op_svc_start_net": "svc start net: running\n",
            "zyros_init_blob_op_svc_restart_net":
                "svc restart net: running\n",
            "zyros_init_blob_op_svc_error": "svc: error\n",
            "zyros_init_blob_op_svc_ok": "svc: ok\n",
            "zyros_init_blob_note_refused": "note: refused\n",
            "zyros_init_blob_note_busy": "note: busy\n",
            "zyros_init_blob_op_net_stopped": "net: stopped\n",
        }
        for label, text in expected.items():
            index = handler_reply_index(programs, label)
            self.assertEqual(slots[index][1], text, label)


class QuotaUserspaceContractTests(unittest.TestCase):
    def test_quota_refusals_are_eagain_at_every_boundary(self):
        syscall = read("src/execution/unified_guest/syscall.rs")
        boundaries = {
            # Storage write quota, charged before device I/O.
            "quota-storage": segment(syscall, "admit_storage_write",
                                     "io::start"),
            # Net TX packet quota, transmits nothing.
            "quota-net": segment(syscall, "admit_net_tx",
                                 "frame.rax = match net_tx"),
            # Child quota, before any frame claim.
            "quota-child": segment(syscall, "child_admissible",
                                   "} else if frame.rdx != 0"),
        }
        for quota_class, block in boundaries.items():
            self.assertIn(f"class={quota_class}", block)
            self.assertIn("frame.rax = (-EAGAIN) as u64;", block)
        # Storage read quota is the same class and errno.
        read_block = segment(syscall, "admit_storage_read",
                             "context.store.reads += 1")
        self.assertIn("class=quota-storage", read_block)
        self.assertIn("frame.rax = (-EAGAIN) as u64;", read_block)
        # The class strings are the quota model's own.
        quotas = read("src/quotas.rs")
        for quota_class in boundaries:
            self.assertIn(f'=> "{quota_class}"', quotas)

    def test_init_maps_quota_eagain_to_note_busy(self):
        abi = abi_consts()
        programs = read("src/execution/programs.rs")
        block = segment(programs, "zyros_init_blob_note_error:",
                        "zyros_init_blob_note_refused:")
        mapping = {int(errno): label for errno, label in re.findall(
            r"cmp rax, (-\d+)\s*\n\s*je zyros_init_blob_(\w+)", block)}
        # Recovery-mount refusal (-EPERM) and storage
        # quota refusal (-EAGAIN) are distinct operator
        # replies; init keeps serving after both.
        self.assertEqual(mapping[-abi["EPERM"]], "note_refused")
        self.assertEqual(mapping[-abi["EAGAIN"]], "note_busy")
        slots = reply_slots()
        busy = handler_reply_index(programs, "zyros_init_blob_note_busy")
        self.assertEqual(slots[busy][1], "note: busy\n")
        refused = handler_reply_index(
            programs, "zyros_init_blob_note_refused")
        self.assertEqual(slots[refused][1], "note: refused\n")

    def test_overall_log_quota_serial_boundary(self):
        # The overall log counter lives in the serial
        # layer as atomics (not the host quota model), so
        # its reach/refuse/recover shape is pinned here:
        # epoch change resets usage, at-limit records are
        # dropped and counted, Error records are exempt.
        serial = read("src/arch/x86_64/serial.rs")
        admit = segment(serial, "fn admit_log_record()",
                        "pub fn write_str")
        self.assertIn("LOG_EPOCH", admit)
        self.assertIn("LOG_USED.store(0", admit)
        self.assertIn(">= LOG_RECORDS_PER_WINDOW", admit)
        self.assertIn("LOG_QUOTA_DROPS.fetch_add(1", admit)
        self.assertIn("level != Level::Error", serial)


class StorageNodeContractTests(unittest.TestCase):
    def test_mount_states_and_writable_set(self):
        storage = read("src/storage.rs")
        enum_block = segment(storage, "pub enum MountState {",
                             "impl MountState")
        variants = re.findall(r"^\s{4}(\w+),$", enum_block, re.M)
        self.assertEqual(variants, [
            "Fresh", "Healthy", "Degraded", "Corrupt",
            "UnsupportedVersion", "ReadOnly"])
        writable = segment(storage, "pub const fn writable(self)",
                           "}\n}")
        writable_set = set(re.findall(r"Self::(\w+)", writable))
        # Only these mounts may append or mint identity;
        # every recovery state is read-only.
        self.assertEqual(writable_set, {"Fresh", "Healthy", "Degraded"})
        self.assertEqual(set(variants) - writable_set,
                         {"Corrupt", "UnsupportedVersion", "ReadOnly"})

    def test_identity_and_boot_append_only_on_writable(self):
        storage = read("src/storage.rs")
        # Identity generation is guarded by writability
        # inside the model, and note appends refuse on a
        # recovery mount before constructing a record.
        self.assertIn("if record.node_id == 0 && self.writable() {",
                      storage)
        note = segment(storage, "pub fn note_record",
                       "pub fn commit_append")
        self.assertIn("if !self.writable() || !note_is_valid(note) {",
                      note)
        # The one boot-append call site sits inside the
        # writable guard, and the generated flag the node
        # reports is the same conjunction.
        guest = read("src/execution/unified_guest/mod.rs")
        self.assertIn(
            "let node_id_generated = store_state.writable() "
            "&& !store_state.has_node_id();", guest)
        boot = segment(guest, "if store_state.writable() {",
                       "serial::write_str(\"[RT-STORE-BASE]")
        self.assertIn("boot_record_with_identity", boot)
        self.assertIn("store_append", boot)
        self.assertEqual(guest.count("boot_record_with_identity"), 1)

    def test_recovery_write_refused_eperm_before_quota(self):
        syscall = read("src/execution/unified_guest/syscall.rs")
        # The recovery refusal is decided (and classed by
        # mount state, -EPERM) before the storage quota is
        # charged, so a read-only mount never reports the
        # quota errno and never consumes quota.
        recovery = segment(syscall, "context.store.note_record(note)",
                           "admit_storage_write")
        self.assertIn("result=refused mount=", recovery)
        self.assertIn("frame.rax = (-EPERM) as u64;", recovery)
        self.assertNotIn("EAGAIN", recovery)


class SdkAbiContractTests(unittest.TestCase):
    def test_abi_compat_gate_pins_the_same_numbers(self):
        abi = abi_consts()
        compat = read("crates/zyros-abi/tests/abi_compat.rs")
        table = re.findall(r'\("(\w+)", (SYS_\w+), (\d+)\)', compat)
        self.assertTrue(table)
        for _name, number, frozen in table:
            self.assertEqual(abi[number], int(frozen), number)
        # Every ABI syscall number is in the frozen table.
        syscalls = {name for name in abi if name.startswith("SYS_")}
        self.assertEqual(syscalls, {number for _n, number, _f in table})
        version = re.search(
            r"\(ABI_VERSION_MAJOR, ABI_VERSION_MINOR\), \((\d+), (\d+)\)",
            compat)
        self.assertEqual((int(version.group(1)), int(version.group(2))),
                         (abi["ABI_VERSION_MAJOR"], abi["ABI_VERSION_MINOR"]))
        self.assertIn("(NODE_LINE_BYTES, NODE_OP_HEALTH, NODE_OP_STATUS)",
                      compat)
        self.assertIn(f"({abi['NODE_LINE_BYTES']}, "
                      f"{abi['NODE_OP_HEALTH']}, {abi['NODE_OP_STATUS']})",
                      compat)

    def test_sdk_wrappers_use_abi_constants_not_literals(self):
        sdk = read("crates/zyros-abi/src/sdk.rs")
        # Wrappers see the numbers through the crate
        # re-export chain, and every gate's number is a
        # named SYS_* constant from numbers.rs.
        self.assertIn("use crate::*;", sdk)
        self.assertIn("pub use numbers::*;",
                      read("crates/zyros-abi/src/lib.rs"))
        abi = abi_consts()
        numbers = re.findall(r"(?<!fn )raw_syscall\(\s*([A-Za-z_]\w*|\d+)",
                             sdk)
        self.assertTrue(numbers)
        for number in numbers:
            self.assertIn(number, abi, number)
            self.assertTrue(number.startswith("SYS_"), number)

    def test_abi_version_matches_documentation(self):
        abi = abi_consts()
        docs = read("docs/ABI_SDK.md")
        match = re.search(r"frozen at ABI v(\d+)\.(\d+)", docs)
        self.assertIsNotNone(match)
        self.assertEqual((int(match.group(1)), int(match.group(2))),
                         (abi["ABI_VERSION_MAJOR"], abi["ABI_VERSION_MINOR"]))


if __name__ == "__main__":
    unittest.main()
