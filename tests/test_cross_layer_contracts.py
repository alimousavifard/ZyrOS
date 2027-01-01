# SPDX-License-Identifier: MIT OR Apache-2.0
"""TEST-03 (ADR-114): cross-layer contract source audit.

Each layer of the node pins its own numbers in its own
host tests, but the contracts *between* layers live in
two places at once: the ABI crate and the process
model, the supervisor table and the Rust init program
(USR-01: `userspace/init`, replacing the blob),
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
    # ARCH-01: service table lives in the supervisor submodule.
    process = read("src/process/supervisor.rs")
    table = segment(process, "pub const SERVICE_TABLE", "\n];")
    return [(int(svc_id), name) for svc_id, name in
            re.findall(r'id: (\d+),\s*\n\s*name: "(\w+)"', table)]


def init_source():
    """The Rust init program (USR-01)."""
    return read("userspace/init/src/main.rs")


def init_reply_texts():
    """Operator reply constants in init, name -> text."""
    texts = {}
    for name, text in re.findall(
            r'const ((?:REPLY|TEMPLATE)_\w+|BANNER|CONSOLE_OK): &\[u8\] =\s*'
            r'b"((?:[^"\\]|\\.)*)";', init_source()):
        texts[name] = bytes(text, "utf-8").decode("unicode_escape")
    return texts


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
        init = init_source()
        # Init's reply buffer is exactly the ABI cap, and
        # the node-line handler accepts any positive
        # variable length up to it: a negative errno or
        # an over-cap length faults, every in-between
        # length is written whole (FIX-05).
        buffer = int(re.search(
            r"static mut OUT: \[u8; (\d+)\]", init).group(1))
        self.assertEqual(buffer, abi["NODE_LINE_BYTES"])
        block = segment(init, "fn node_line_reply", "fn kill_command")
        self.assertIn("sdk::node_line(out(), selector)", block)
        bound = re.search(r"\(1\.\.=(\d+)\)\.contains\(&len\)", block)
        self.assertEqual(int(bound.group(1)), abi["NODE_LINE_BYTES"])
        self.assertIn("write_exact(&out()[..len])", block)
        # The SDK wrapper passes the buffer length as the
        # cap argument, so buffer size and cap cannot
        # drift apart.
        sdk = read("crates/zyros-abi/src/sdk.rs")
        wrapper = segment(sdk, "pub fn node_line", "pub fn svc_control")
        self.assertIn("buffer.len() as u64", wrapper)
        self.assertIn("SYS_NODE", wrapper)

    def test_init_errno_literals_match_abi(self):
        abi = abi_consts()
        init = init_source()
        # Errnos init distinguishes through the typed SDK
        # (Error(NAME) patterns), each a frozen ABI name.
        distinguished = set(re.findall(r"Error\(([A-Z]+)\)", init))
        # The two raw-gate probes compare against the ABI
        # constants by name, never literals.
        probed = set(re.findall(r"-zyros_abi::([A-Z]+)", init))
        self.assertEqual(probed, {"EFAULT", "ENOSYS", "EPERM"})
        expected = {"EPERM", "ENOENT", "ECHILD", "EAGAIN",
                    "ENOMEM", "EINVAL", "EPIPE", "ENOSPC", "EBUSY",
                    "EEXIST", "ENOTDIR", "EISDIR", "ENOTEMPTY", "EACCES"}
        self.assertEqual(distinguished, expected)
        for name in distinguished | probed:
            self.assertIn(name, abi)
        # Kill probes pin -ESRCH/-EPERM as signed literals
        # in kill_exact calls; they must be the negations
        # of the frozen values.
        self.assertIn(f"kill_exact(999, {-abi['ESRCH']});", init)
        self.assertIn(f"kill_exact(1, {-abi['EPERM']});", init)

    def test_init_syscalls_go_through_sdk_wrappers(self):
        abi = abi_consts()
        init = init_source()
        sdk = read("crates/zyros-abi/src/sdk.rs")
        wrappers = set(re.findall(r"pub (?:unsafe )?fn (\w+)\(", sdk))
        called = set(re.findall(r"sdk::(\w+)\(", init))
        # Every SDK call init makes is a real wrapper,
        # and the init-only set is actually exercised.
        self.assertLessEqual(called, wrappers)
        self.assertLessEqual(
            {"spawn", "wait", "svc_status", "opcmd", "kill",
             "power", "store_write_note", "store_read_note",
             "store_fs_put", "store_fs_get", "store_fs_list",
             "store_fs_delete", "node_line", "svc_control",
             "net_status", "init_boot_flags"}, called)
        # Raw gates are only the two deliberate probes
        # (bad-pointer write, unknown number) and the
        # net-recv grant probe, each naming its number
        # from the ABI crate or the literal unknown 99.
        raw = re.findall(r"raw_syscall\(\s*([\w:]+|\d+)", init)
        self.assertEqual(
            sorted(raw),
            ["99", "zyros_abi::SYS_NET_RECV", "zyros_abi::SYS_WRITE"])
        for name in raw:
            if name.startswith("zyros_abi::"):
                self.assertIn(name.removeprefix("zyros_abi::"), abi)

    def test_init_boot_flags_slot_contract(self):
        abi = abi_consts()
        self.assertEqual(
            (abi["INIT_BOOT_FLAGS_OFFSET"], abi["INIT_BOOT_FLAG_DEMO"]),
            (48, 1))
        # The kernel publishes the flags word in init's
        # data page, demo bit from the scenario; init
        # reads exactly that slot through the SDK.
        guest = read("src/execution/unified_guest/production.rs")
        self.assertIn("INIT_BOOT_FLAGS_OFFSET,", guest)
        self.assertIn(
            "if validation { INIT_BOOT_FLAG_DEMO } else { 0 }", guest)
        init = init_source()
        self.assertIn(
            "sdk::init_boot_flags() & INIT_BOOT_FLAG_DEMO != 0", init)
        sdk = read("crates/zyros-abi/src/sdk.rs")
        self.assertIn(
            "(DATA_VA + INIT_BOOT_FLAGS_OFFSET) as *const u64", sdk)
        # The process model re-exports the ABI constants;
        # no second literal definition may drift.
        process = read("src/process.rs")
        self.assertIn(
            "pub const INIT_BOOT_FLAGS_OFFSET: u64 = "
            "abi::INIT_BOOT_FLAGS_OFFSET;", process)
        self.assertNotRegex(
            process, r"pub const INIT_BOOT_FLAGS_OFFSET: u64 = \d+;")

    def test_init_image_loaded_at_boot_not_spawnable(self):
        process = read("src/process.rs")
        image = int(re.search(
            r"pub const IMAGE_INIT: u64 = (\d+);", process).group(1))
        self.assertEqual(image, 13)
        # Absent from the spawnable set: spawn(13) is
        # -ENOENT, init can never spawn a second init.
        check = segment(read("src/process/spawn.rs"),
                        "pub fn check_spawn",
                        "pub fn commit_spawn")
        self.assertNotIn("IMAGE_INIT", check)
        # The guest resolves image 13 to the embedded
        # Rust init ELF and loads it through parse_elf
        # under the per-process frame quota at boot.
        guest_mod = read("src/execution/mod.rs")
        self.assertIn("IMAGE_INIT => Some(INIT_ELF)", guest_mod)
        guest = read("src/execution/unified_guest/production.rs")
        self.assertIn("image_elf_bytes(IMAGE_INIT)", guest)
        self.assertIn("init_elf.child_frames() > PROCESS_FRAME_QUOTA",
                      guest)


class SupervisorInitContractTests(unittest.TestCase):
    def test_status_line_names_match_service_table(self):
        table = service_table()
        self.assertEqual([svc_id for svc_id, _ in table],
                         list(range(1, len(table) + 1)))
        process = read("src/process/operator.rs")
        status = segment(process, "pub fn format_status_line",
                         "pub struct OperatorState")
        # REL-02: status names come from the central
        # registry short_name, no duplicate NAMES table.
        self.assertIn("SERVICE_TABLE[index].short_name", status)
        self.assertNotIn("const NAMES", status)
        supervisor = read("src/process/supervisor.rs")
        names = re.findall(r'short_name: "(\w+)"', supervisor)
        self.assertEqual(names, [name.removesuffix("svc")
                                 for _, name in table])
        # Ack tags live in the registry too (net/kill).
        self.assertEqual(re.findall(r"ack_tag: (0x[0-9a-f]+|0),", supervisor),
                         ["0", "0", "0", "0xd0", "0xc0"])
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
        process = read("src/process/operator.rs")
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
        init = init_source()
        # Init decodes codes 14..=28 over its own service
        # order (SVC_CODE_ORDER, named constants resolved
        # through init's SVC_* definitions); the kernel
        # base for each service must land on that block.
        svc_ids = {name: int(value) for name, value in re.findall(
            r"const (SVC_\w+): u64 = (\d+);", init)}
        order = [svc_ids[name] for name in re.search(
            r"const SVC_CODE_ORDER: \[u64; 5\] = \[([^\]]*)\];",
            init).group(1).replace(" ", "").split(",")]
        self.assertEqual(sorted(order),
                         [svc_id for svc_id, _ in service_table()])
        for index, svc_id in enumerate(order):
            self.assertEqual(bases[svc_id], 14 + 3 * index, svc_id)
        # Init's execution dispatch is (service, op) arms
        # in start/stop/restart terms; the unreachable
        # fault/once stop/restart arms are absent and
        # fall through to the exactness fault, exactly
        # the blob's bad entries.
        block = segment(init, "fn svc_command", "fn power_command")
        arms = {(svc_ids[svc], op) for svc, op in re.findall(
            r"\((SVC_\w+), SVC_CONTROL_(\w+)\) =>", block)}
        expected = {(svc_id, op) for svc_id in order
                    for op in ("START", "STOP", "RESTART")}
        expected -= {(svc_ids["SVC_FAULT"], "STOP"),
                     (svc_ids["SVC_FAULT"], "RESTART"),
                     (svc_ids["SVC_ONCE"], "STOP"),
                     (svc_ids["SVC_ONCE"], "RESTART")}
        self.assertEqual(arms, expected)
        # The svc code range init accepts is exactly the
        # kernel's 14..=14+3*services-1, with NetStopped
        # one past the end on both sides.
        top = 14 + 3 * len(order) - 1
        self.assertIn(f"14..={top} => svc_command", init)
        net_stopped = int(re.search(r"Self::NetStopped => (\d+),",
                                    process).group(1))
        self.assertEqual(net_stopped, top + 1)
        self.assertIn(f"{net_stopped} => reply(REPLY_NET_STOPPED)", init)

    def test_reply_texts_exact_and_handlers_select_them(self):
        # USR-01: reply texts are init's own rodata
        # constants, byte-exact with the blob-era
        # kernel-written slots. The kernel no longer
        # writes reply strings into init's data page.
        guest = read("src/execution/unified_guest/production.rs")
        for text in ("unknown command", "note: refused",
                     "svc stop net: stopped", "net: stopped"):
            self.assertNotIn(text, guest)
        texts = init_reply_texts()
        self.assertEqual(texts, {
            "REPLY_UNKNOWN": "unknown command\n",
            "REPLY_HELP": "commands: help health status device agent fabric spawn kill "
                          "svc net ping udp tcp dhcp dns read write fs format "
                          "reboot shutdown\n",
            "REPLY_SPAWN_ERROR": "spawn: error\n",
            "REPLY_SPAWN_EXIT": "spawn: exit=42\n",
            "REPLY_KILL": "kill: status=265 restarted=1\n",
            "REPLY_NOTE_STORED": "note: stored\n",
            "REPLY_NOTE_EMPTY": "note: empty\n",
            "REPLY_KILL_NET": "kill net: status=265 restarted=1\n",
            "REPLY_UDP_WAITING": "udp: waiting port=7777 echoes=4\n",
            "REPLY_SVC_STOP_NET": "svc stop net: stopped\n",
            "REPLY_SVC_START_NET": "svc start net: running\n",
            "REPLY_SVC_RESTART_NET": "svc restart net: running\n",
            "REPLY_SVC_ERROR": "svc: error\n",
            "REPLY_NOTE_REFUSED": "note: refused\n",
            "REPLY_SVC_OK": "svc: ok\n",
            "REPLY_NOTE_BUSY": "note: busy\n",
            "REPLY_NOTE_ERROR": "note: error\n",
            "REPLY_NET_STOPPED": "net: stopped\n",
            "REPLY_FS_STORED": "fs: stored\n",
            "REPLY_FS_REMOVED": "fs: removed\n",
            "REPLY_FS_EMPTY": "fs: empty\n",
            "REPLY_FS_MISSING": "fs: missing\n",
            "REPLY_FS_REFUSED": "fs: refused\n",
            "REPLY_FS_BUSY": "fs: busy\n",
            "REPLY_FS_FULL": "fs: full\n",
            "REPLY_FS_ERROR": "fs: error\n",
            "REPLY_FS_EXISTS": "fs: exists\n",
            "REPLY_FS_NOT_DIR": "fs: not-dir\n",
            "REPLY_FS_IS_DIR": "fs: is-dir\n",
            "REPLY_FS_NOT_EMPTY": "fs: not-empty\n",
            "REPLY_FS_RENAMED": "fs: renamed\n",
            "REPLY_FS_OK": "fs: ok\n",
            "REPLY_FS_DENIED": "fs: denied\n",
            "REPLY_USER_DISABLED": "user: disabled\n",
            "REPLY_USER_EXISTS": "user: exists\n",
            "REPLY_USER_MISSING": "user: missing\n",
            "REPLY_USER_DENIED": "user: denied\n",
            "REPLY_USER_FULL": "user: full\n",
            "REPLY_USER_REFUSED": "user: refused\n",
            "REPLY_USER_ERROR": "user: error\n",
            "REPLY_AS_ALLOWED": "as: allowed\n",
            "REPLY_AS_DENIED": "as: denied\n",
            "REPLY_FORMAT_CONFIRM":
                "format: type 'format confirm' to erase disk\n",
            "REPLY_FORMAT_DONE": "format: done\n",
            "REPLY_FORMAT_REFUSED": "format: refused\n",
            "REPLY_FORMAT_ERROR": "format: error\n",
            "REPLY_INSTALL_FORMATTED": "install: formatted\n",
            "REPLY_INSTALL_REFUSED": "install: refused\n",
            "REPLY_INSTALL_BUSY": "install: busy\n",
            "REPLY_INSTALL_ERROR": "install: error\n",
            "REPLY_REPAIR_DONE": "repair: done\n",
            "REPLY_REPAIR_REFUSED": "repair: refused\n",
            "REPLY_REPAIR_BUSY": "repair: busy\n",
            "REPLY_REPAIR_ERROR": "repair: error\n",
            "BANNER": "ZYROS-INIT\n",
            "CONSOLE_OK": "ZYROS-CONSOLE-OK\n",
            "TEMPLATE_PING":
                "ping: replies=4/4 arp=ok drops=0 timeout=0\n",
            "TEMPLATE_UDP": "udp: echoes=0/4 drops=0 timeout=0\n",
            "REPLY_FABRIC_WAITING": "fabric: waiting port=7778\n",
            "REPLY_FABRIC_KEY_STORED": "fabric: key provisioned\n",
            "REPLY_FABRIC_NO_KEY": "fabric: no key provisioned\n",
            "REPLY_FABRIC_KEY_ERROR": "fabric: key error\n",
            "TEMPLATE_FABRIC":
                "fabric: accepted=0 rejected=0 peer=0 health=0 "
                "drops=0 timeout=0\n",
            "REPLY_TCP_WAITING": "tcp: waiting port=7779\n",
            "TEMPLATE_TCP":
                "tcp: mode=server result=0 bytes=0000 rtx=0 "
                "drops=0 timeout=0\n",
        })
        # The svc handlers select the reply whose text
        # says what the handler did.
        init = init_source()
        block = segment(init, "fn svc_command", "fn power_command")
        for arm, reply_name in (
                ("(SVC_NET, SVC_CONTROL_STOP)", "REPLY_SVC_STOP_NET"),
                ("(SVC_NET, SVC_CONTROL_START)", "REPLY_SVC_START_NET"),
                ("(SVC_NET, SVC_CONTROL_RESTART)",
                 "REPLY_SVC_RESTART_NET")):
            arm_block = block[block.index(arm):]
            self.assertIn(f"reply({reply_name})", arm_block[:400], arm)
        self.assertIn("reply(REPLY_SVC_ERROR)", block)
        self.assertIn("reply(REPLY_SVC_OK)", block)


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
                                   "check_spawn(frame.rdi"),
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
        init = init_source()
        block = segment(init, "fn note_error_reply", "fn drops_digit")
        mapping = {errno: reply_name for errno, reply_name in
                   re.findall(r"Error\(([A-Z]+)\) => reply\((\w+)\),",
                              block)}
        # Recovery-mount refusal (EPERM) and storage
        # quota refusal (EAGAIN) are distinct operator
        # replies; init keeps serving after both, and
        # every other errno is the classed note error.
        self.assertEqual(mapping, {"EPERM": "REPLY_NOTE_REFUSED",
                                   "EAGAIN": "REPLY_NOTE_BUSY"})
        self.assertIn("_ => reply(REPLY_NOTE_ERROR)", block)
        texts = init_reply_texts()
        self.assertEqual(texts["REPLY_NOTE_BUSY"], "note: busy\n")
        self.assertEqual(texts["REPLY_NOTE_REFUSED"],
                         "note: refused\n")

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
            "UnsupportedVersion", "ReadOnly", "Partitioned",
            "Absent"])
        writable = segment(storage, "pub const fn writable(self)",
                           "pub const fn format_eligible")
        writable_set = set(re.findall(r"Self::(\w+)", writable))
        # Only these mounts may append or mint identity;
        # every recovery state is read-only.
        self.assertEqual(writable_set, {"Fresh", "Healthy", "Degraded"})
        self.assertEqual(set(variants) - writable_set,
                         {"Corrupt", "UnsupportedVersion",
                          "ReadOnly", "Partitioned", "Absent"})
        # STO-01: only recovery mounts may be formatted;
        # absent has nothing to erase and a partitioned
        # disk (STO-02) is never erased by format.
        eligible = segment(storage, "pub const fn format_eligible",
                           "}\n}")
        self.assertEqual(set(re.findall(r"Self::(\w+)", eligible)),
                         {"Corrupt", "UnsupportedVersion",
                          "ReadOnly"})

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
        # The virtio boot-append call site sits inside
        # the writable guard, and the generated flag the
        # node reports is the same conjunction. STO-15
        # adds the AHCI mounted-store boot append inside
        # ahci_install_state, guarded by the writable
        # identity classification there (STO-16
        # generalizes it over AHCI/NVMe, same count).
        guest = read("src/execution/unified_guest/production.rs")
        self.assertIn(
            "let node_id_generated = store_state.writable() "
            "&& !store_state.has_node_id();", guest)
        boot = segment(guest, "if store_state.writable() {",
                       "serial::write_str(\"[RT-STORE-BASE]")
        self.assertIn("boot_record_with_identity", boot)
        self.assertIn("store_append", boot)
        self.assertEqual(guest.count("boot_record_with_identity"), 2)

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


class FsContractTests(unittest.TestCase):
    def test_fs_bounds_single_source_across_layers(self):
        # FS-01: object bounds live in the ABI numbers,
        # the storage model and (duplicated, standalone)
        # the operator parser; all three must agree, and
        # the packed region must fit the record tail.
        abi = abi_consts()
        storage = read("src/storage.rs")
        consts = {name: int(value) for name, value in re.findall(
            r"pub const (\w+): usize = (\d+);", storage)}
        self.assertEqual(consts["MAX_OBJECTS"], abi["MAX_OBJECTS"])
        self.assertEqual(consts["OBJECT_NAME_MAX_BYTES"],
                         abi["OBJECT_NAME_MAX_BYTES"])
        self.assertEqual(consts["OBJECT_DATA_MAX_BYTES"],
                         abi["OBJECT_DATA_MAX_BYTES"])
        self.assertEqual(consts["OBJECTS_OFFSET"], 108)
        self.assertIn(
            "pub const OBJECT_REGION_BYTES: usize = "
            "SECTOR_BYTES - OBJECTS_OFFSET;", storage)
        # Worst-case list reply fits the fs buffer.
        worst_list = abi["MAX_OBJECTS"] * (
            abi["OBJECT_NAME_MAX_BYTES"] + 1 + 3) + abi["MAX_OBJECTS"] - 1
        self.assertLessEqual(worst_list, abi["FS_BUFFER_BYTES"])
        operator = read("src/process/operator.rs")
        self.assertIn("name.len() <= 16", operator)
        self.assertIn("text.len() > 192", operator)
        # Init accepts exactly the kernel fs codes 30..=33
        # and the operator model assigns them in order.
        init = init_source()
        for code, handler in ((30, "fs_put_command"),
                              (31, "fs_get_command"),
                              (32, "fs_list_command"),
                              (33, "fs_delete_command")):
            self.assertIn(f"{code} => {handler}(),", init)
        for variant, code in (("FsPut", 30), ("FsGet", 31),
                              ("FsList", 32), ("FsDelete", 33)):
            self.assertIn(f"Self::{variant} => {code},", operator)


    def test_device_model_contract_across_layers(self):
        # D-01: operator code 34, init dispatch, ABI
        # selector and the model crate's line bound agree;
        # the kernel builds inventory from live state.
        operator = read("src/process/operator.rs")
        self.assertIn("Self::Device => 34,", operator)
        self.assertIn('b"device" => OperatorCommand::Device,', operator)
        init = init_source()
        self.assertIn("34 => node_line_reply(NODE_OP_DEVICE),", init)
        abi = abi_consts()
        self.assertEqual(abi["NODE_OP_DEVICE"], 2)
        model = read("crates/zyros-device-model/src/lib.rs")
        self.assertIn(
            f"pub const DEVICE_LINE_BYTES: usize = {abi['NODE_LINE_BYTES']};",
            model)
        for name in ("Node", "Device", "Identity", "Inventory",
                     "Health", "Capability", "Policy", "Workload",
                     "Task", "ExecutionResult", "AuditEvent"):
            self.assertIn(name, model)
        agent = read("src/execution/unified_guest/agent.rs")
        self.assertIn("native_inventory(&NativeFacts {", agent)
        self.assertIn("context.store.record.node_id", agent)
        self.assertIn("context.net_dev.present()", agent)

    def test_agent_contract_across_layers(self):
        # AGT-01: operator code 35, init dispatch + pid
        # resync, ABI selector, pure decision logic in
        # the model crate, kernel cycle in agent.rs.
        operator = read("src/process/operator.rs")
        self.assertIn("Self::Agent => 35,", operator)
        self.assertIn('b"agent" => OperatorCommand::Agent,', operator)
        init = init_source()
        self.assertIn("node_line_reply(NODE_OP_AGENT)", init)
        self.assertIn("sync_services(services)", init)
        abi = abi_consts()
        self.assertEqual(abi["NODE_OP_AGENT"], 3)
        model = read("crates/zyros-device-model/src/lib.rs")
        for name in ("diagnose", "agent_policy", "OperatorIntent",
                     "AGENT_MAX_RESTARTS_PER_SERVICE",
                     "AGENT_RESTART_COOLDOWN_TICKS",
                     # FIX-AGT-01..04 (ADR-125): skip-denied
                     # cycle, structured dedup key, bounded
                     # confirmation, sealed evidence.
                     "diagnose_cycle", "DiagnosisKey",
                     "PendingConfirmation", "AwaitingConfirmation",
                     "AGENT_CONFIRM_TIMEOUT_TICKS", "fn sealed"):
            self.assertIn(name, model)
        agent = read("src/execution/unified_guest/agent.rs")
        for name in ("agent_check", "[RT-AGENT]", "AuditKind::PolicyDenied",
                     "AuditKind::TaskCompleted", "agent_ack_consume",
                     "denied-skipped", "restart-spawned",
                     "agent_note_heartbeat", "resolve_confirmation"):
            self.assertIn(name, agent)
        # FIX-AGT-04: no constant-string manifest hash.
        self.assertNotIn('content_hash(b"zyros-agent-', agent)
        dispatcher = read("src/execution/unified_guest/dispatcher.rs")
        self.assertIn("with_context(agent_check)", dispatcher)

    def test_intelligence_core_contract_across_layers(self):
        # INT-01 (ADR-131): planner, bounded episodic
        # memory and tool registry in the model crate;
        # kernel agent plans + preflights before the
        # side effect and records outcomes in memory;
        # operator line exposes plan/mem/tools.
        intel = read("crates/zyros-device-model/src/intelligence.rs")
        for name in ("Goal::MaintainNodeHealth", "TOOL_REGISTRY",
                     "MAX_PLAN_STEPS", "MAX_MEMORY_EVENTS",
                     "fn plan_for", "fn validate_plan",
                     "fn authorize_plan", "remedy_failed",
                     "PlanDecision::Escalated",
                     "requires_confirmation"):
            self.assertIn(name, intel)
        model = read("crates/zyros-device-model/src/lib.rs")
        self.assertIn("pub mod intelligence;", model)
        self.assertIn("RemedyFailed", model)
        agent = read("src/execution/unified_guest/agent.rs")
        for name in ("plan_for(&diagnosis, &state.memory)",
                     "authorize_plan(&plan, &policy)",
                     "MemoryKind::RestartConfirmed",
                     "MemoryKind::RestartFailed",
                     "MemoryKind::Escalated",
                     "plan=", "mem=", "tools="):
            self.assertIn(name, agent)

    def test_fabric_contract_across_layers(self):
        # FAB-02 + SEC-01 (ADR-132): operator codes
        # 36/43, init dispatch + provisioning, ABI
        # summary selector, endpoint in netsvc, kernel
        # builds the summary, and no key is compiled
        # into any layer.
        operator = read("src/process/operator.rs")
        self.assertIn("Self::Fabric => 36,", operator)
        self.assertIn("Self::FabricKey => 43,", operator)
        self.assertIn('b"fabric" => OperatorCommand::Fabric,', operator)
        self.assertIn("fabric_key_hex", operator)
        init = init_source()
        self.assertIn("36 => fabric_command(),", init)
        self.assertIn("43 => fabric_key_command(),", init)
        self.assertIn("FABRIC_KEY_OBJECT", init)
        self.assertIn("fabric: no key provisioned", init)
        abi = abi_consts()
        self.assertEqual(abi["NODE_OP_FABRIC"], 4)
        netsvc = read("userspace/netsvc/src/main.rs")
        for name in ("FabricEndpoint", "FABRIC_PORT: u16 = 7778",
                     "handle_summary", "hello_summary",
                     "NODE_OP_FABRIC", "reprovision",
                     "random_u64", "rdrand"):
            self.assertIn(name, netsvc)
        fabric = read("crates/zyros-device-model/src/fabric.rs")
        for name in ("ZYF2", "SelfFrame", "WrongRecipient",
                     "NotEstablished", "BadProof",
                     "FabricKind::Challenge", "FabricKind::Proof"):
            self.assertIn(name, fabric)
        for source in (init, netsvc, fabric):
            self.assertNotIn("zyros-fabric-test-key", source)
            self.assertNotIn("FABRIC_TEST_KEY", source)
        syscall = read("src/execution/unified_guest/syscall.rs")
        self.assertIn("InventorySummary::of(&inventory)", syscall)
        self.assertIn("supervisor.pid(4) == pid", syscall)


    def test_tcp_contract_across_layers(self):
        # NET-02 (ADR-129): operator codes 39/40, init
        # dispatch, netsvc ops 6/7 reply 0xe5, kernel
        # net model constants pinned to netsvc values.
        operator = read("src/process/operator.rs")
        self.assertIn("Self::TcpServer => 39,", operator)
        self.assertIn("Self::TcpClient => 40,", operator)
        self.assertIn('b"tcp" => OperatorCommand::TcpServer,', operator)
        init = init_source()
        self.assertIn("39 => tcp_server_command(),", init)
        self.assertIn("40 => tcp_client_command(),", init)
        self.assertIn("net_req(6, [0; 4])", init)
        self.assertIn("net_req_port(7, target, port as u16)", init)
        self.assertIn("recv8(0xe5)", init)
        netsvc = read("userspace/netsvc/src/main.rs")
        for name in ("TCP_PORT: u16 = 7779", "op_tcp_server",
                     "op_tcp_client", "TCP_TOTAL_TICKS: u64 = 3072",
                     "TCP_RTX_TICKS: u64 = 128",
                     "msg[0] = 0xe5"):
            self.assertIn(name, netsvc)
        net = read("src/net.rs")
        for name in ("IP_PROTO_TCP: u8 = 6",
                     "TCP_ECHO_PORT: u16 = 7779",
                     "TCP_MSS_BYTES: u16 = 512",
                     "TCP_WINDOW_BYTES: u16 = 1024",
                     "pub fn parse_tcp", "pub fn build_tcp_frame"):
            self.assertIn(name, net)
        console = read("src/execution/unified_guest/console.rs")
        self.assertIn("OperatorCommand::TcpServer", console)
        self.assertIn("OperatorCommand::TcpClient", console)

    def test_dhcp_dns_contract_across_layers(self):
        # NET-03 (ADR-130): operator codes 41/42, init
        # dispatch, netsvc ops 8/9 replies 0xe6/0xe7,
        # kernel net model constants pinned to netsvc.
        operator = read("src/process/operator.rs")
        self.assertIn("Self::Dhcp => 41,", operator)
        self.assertIn("Self::Dns => 42,", operator)
        self.assertIn('b"dhcp" => OperatorCommand::Dhcp,', operator)
        self.assertIn("dns_name(trimmed)", operator)
        init = init_source()
        self.assertIn("41 => dhcp_command(),", init)
        self.assertIn("42 => dns_command(),", init)
        self.assertIn("net_req(8, [0; 4])", init)
        self.assertIn("recv_reply(0xe6, 21)", init)
        self.assertIn("recv_reply(0xe7, 9)", init)
        netsvc = read("userspace/netsvc/src/main.rs")
        for name in ("DHCP_CLIENT_PORT: u16 = 68",
                     "DHCP_SERVER_PORT: u16 = 67",
                     "DNS_PORT: u16 = 53",
                     "op_dhcp", "op_dns",
                     "DHCP_TOTAL_TICKS: u64 = 2048",
                     "DNS_TOTAL_TICKS: u64 = 1024",
                     "buf[0] = 0xe6", "buf[0] = 0xe7",
                     "CFG_IP", "next_hop"):
            self.assertIn(name, netsvc)
        net = read("src/net.rs")
        for name in ("DHCP_CLIENT_PORT: u16 = 68",
                     "DHCP_SERVER_PORT: u16 = 67",
                     "DNS_PORT: u16 = 53",
                     "pub fn parse_dhcp_reply",
                     "pub fn build_dhcp_message",
                     "pub fn build_dns_query",
                     "pub fn parse_dns_a_response"):
            self.assertIn(name, net)
        console = read("src/execution/unified_guest/console.rs")
        self.assertIn("OperatorCommand::Dhcp", console)
        self.assertIn("OperatorCommand::Dns", console)

    def test_format_contract_across_layers(self):
        # STO-01: bare format prompts (37), exact
        # format confirm executes (38), ABI store op,
        # kernel eligibility is the storage model, and
        # the absent mount boots degraded.
        operator = read("src/process/operator.rs")
        self.assertIn("Self::Format => 37,", operator)
        self.assertIn("Self::FormatConfirm => 38,", operator)
        self.assertIn('b"format" => OperatorCommand::Format,', operator)
        self.assertIn(
            'b"format confirm" => OperatorCommand::FormatConfirm,',
            operator)
        init = init_source()
        self.assertIn("37 => reply(REPLY_FORMAT_CONFIRM),", init)
        self.assertIn("38 => format_command(),", init)
        self.assertIn("sdk::store_format()", init)
        abi = abi_consts()
        self.assertEqual(abi["STORE_FORMAT"], 6)
        storage = read("src/storage.rs")
        for name in ("MountState::Absent", "format_eligible",
                     "fn format_record", "fn commit_format",
                     "fn absent()"):
            self.assertIn(name, storage)
        syscall = read("src/execution/unified_guest/syscall.rs")
        self.assertIn("op == STORE_FORMAT", syscall)
        self.assertIn("io::start_format", syscall)
        production = read(
            "src/execution/unified_guest/production.rs")
        self.assertIn("StoreState::absent()", production)
        self.assertIn("VirtioBlk::absent()", production)

    def test_install_format_contract_across_layers(self):
        # STO-07: exact consent line (44), ABI v0.23
        # store op, kernel consent/state gate zero-write,
        # journal io sequence, init reply surface.
        operator = read("src/process/operator.rs")
        self.assertIn("Self::InstallFormat => 44,", operator)
        self.assertIn("install_suffix(trimmed)", operator)
        self.assertIn(
            'b"install INSTALL ZYROS "',
            operator)
        init = init_source()
        self.assertIn("44 => install_format_command(),", init)
        self.assertIn("sdk::store_install_format(&suffix)", init)
        abi = abi_consts()
        self.assertEqual(abi["STORE_INSTALL_FORMAT"], 7)
        self.assertEqual(
            (abi["ABI_VERSION_MAJOR"], abi["ABI_VERSION_MINOR"]),
            (0, 31))
        syscall = read("src/execution/unified_guest/syscall.rs")
        self.assertIn("op == STORE_INSTALL_FORMAT", syscall)
        self.assertIn("check_consent", syscall)
        self.assertIn("io::start_install_format", syscall)
        io = read("src/execution/unified_guest/io.rs")
        for name in ("INSTALL_WRITE_INTENT_A",
                     "INSTALL_ERASE_FIRST",
                     "derived_slot_capacity",
                     "install-format-bounds"):
            self.assertIn(name, io)
        install = read("src/install.rs")
        for name in ("ZYROSDAT", "classify_format",
                     "format_generation", "identity-mismatch",
                     "capacity-mismatch", "MAX_SLOT_CAPACITY"):
            self.assertIn(name, install)

    def test_gpt_repair_contract_across_layers(self):
        # STO-17: exact repair line (45), ABI v0.22 store
        # op, kernel recovered/consent gate zero-write,
        # header-last io sequence, init reply surface.
        operator = read("src/process/operator.rs")
        self.assertIn("Self::RepairGpt => 45,", operator)
        self.assertIn("repair_suffix(trimmed)", operator)
        self.assertIn('b"repair-gpt REPAIR GPT "', operator)
        init = init_source()
        self.assertIn("45 => repair_gpt_command(),", init)
        self.assertIn("sdk::store_gpt_repair(&suffix)", init)
        abi = abi_consts()
        self.assertEqual(abi["STORE_GPT_REPAIR"], 8)
        syscall = read("src/execution/unified_guest/syscall.rs")
        self.assertIn("op == STORE_GPT_REPAIR", syscall)
        self.assertIn("check_repair_consent", syscall)
        self.assertIn("io::start_gpt_repair", syscall)
        io = read("src/execution/unified_guest/io.rs")
        for name in ("REPAIR_COPY_READ", "REPAIR_FLUSH_ENTRIES",
                     "REPAIR_WRITE_HEADER", "REPAIR_READ_ENTRIES",
                     "gpt-repair-bounds"):
            self.assertIn(name, io)
        gpt = read("src/gpt.rs")
        self.assertIn("primary_header_sector", gpt)

    def test_big_object_contract_across_layers(self):
        # STO-19: putbig/getbig lines (46/47), ABI v0.23
        # store ops, chunk-first io sequence, init reply.
        operator = read("src/process/operator.rs")
        self.assertIn("Self::FsPutBig => 46,", operator)
        self.assertIn("Self::FsGetBig => 47,", operator)
        self.assertIn("fs_putbig_parts(trimmed)", operator)
        init = init_source()
        self.assertIn("46 => fs_putbig_command(),", init)
        self.assertIn("47 => fs_getbig_command(),", init)
        self.assertIn("sdk::store_fs_put_big", init)
        self.assertIn("sdk::store_fs_get_big", init)
        abi = abi_consts()
        self.assertEqual(
            (abi["STORE_FS_PUT_BIG"], abi["STORE_FS_GET_BIG"]), (9, 10))
        syscall = read("src/execution/unified_guest/syscall.rs")
        self.assertIn("STORE_FS_PUT_BIG", syscall)
        self.assertIn("io::start_big", syscall)
        io = read("src/execution/unified_guest/io.rs")
        for name in ("Operation::BigPut", "stage_big_chunk",
                     "store-big-readback"):
            self.assertIn(name, io)
        storage = read("src/storage.rs")
        for name in ("RECORD_VERSION_V4", "ZYROSOB1",
                     "fn fs_put_big_record", "fn alloc_span",
                     "struct BigObjectCache"):
            self.assertIn(name, storage)

    def test_vfs_contract_across_layers(self):
        # VFS-01: mkdir/rmdir/stat/mv lines (48..51),
        # ABI v0.24 STORE_FS_VFS, v5 directory table.
        operator = read("src/process/operator.rs")
        for pin in ("Self::FsMkdir => 48,", "Self::FsRmdir => 49,",
                    "Self::FsStat => 50,", "Self::FsRename => 51,",
                    "fn vfs_path_is_valid", "fn fs_rename_parts"):
            self.assertIn(pin, operator)
        init = init_source()
        for pin in ("48 => fs_mkdir_command(),", "51 => fs_rename_command(),",
                    "sdk::store_fs_vfs", "VFS_OP_MKDIR", "VFS_OP_RENAME"):
            self.assertIn(pin, init)
        abi = abi_consts()
        self.assertEqual(abi["STORE_FS_VFS"], 11)
        self.assertEqual(
            (abi["EEXIST"], abi["ENOTDIR"], abi["EISDIR"], abi["ENOTEMPTY"]),
            (17, 20, 21, 39))
        syscall = read("src/execution/unified_guest/syscall.rs")
        self.assertIn("op == STORE_FS_VFS", syscall)
        self.assertIn("handle_store_vfs", syscall)
        io = read("src/execution/unified_guest/io.rs")
        self.assertIn("AppendKind::Vfs", io)
        storage = read("src/storage.rs")
        for name in ("RECORD_VERSION_V5", "VFS_TABLE_MARKER",
                     "fn vfs_mkdir_record", "fn vfs_rename_record",
                     "fn vfs_child_at"):
            self.assertIn(name, storage)

    def test_users_contract_across_layers(self):
        # USR-02: user/chmod/chown/as lines (52..58),
        # ABI v0.25 STORE_USERS, v6 user/meta tables.
        # USR-04 adds password authentication.
        operator = read("src/process/operator.rs")
        for pin in ("Self::UserCreate => 52,", "Self::UserList => 53,",
                    "Self::UserDisable => 54,", "Self::FsChmod => 55,",
                    "Self::FsChown => 56,", "Self::AsRead => 57,",
                    "Self::AsWrite => 58,", "fn user_create_parts",
                    "fn as_parts"):
            self.assertIn(pin, operator)
        init = init_source()
        for pin in ("52 => user_create_command(),",
                    "58 => as_write_command(),",
                    "sdk::store_users", "USER_OP_CREATE",
                    "USER_OP_WRITE_AS"):
            self.assertIn(pin, init)
        abi = abi_consts()
        self.assertEqual(abi["STORE_USERS"], 12)
        self.assertEqual(abi["EACCES"], 13)
        # USR-04: ABI v0.27 password subops; SVC-02
        # appends v0.29 STORE_LOG (below).
        self.assertEqual(abi["ABI_VERSION_MINOR"], 31)
        numbers = read("crates/zyros-abi/src/numbers.rs")
        for pin in ("pub const USER_OP_PASSWD: u8 = 10;",
                    "pub const USER_OP_AUTH: u8 = 11;",
                    "pub const USER_OP_SECRET_NEXT: u8 = 12;"):
            self.assertIn(pin, numbers)
        for pin in ("Self::ShellLogin => 75,", "Self::ShellLogout => 76,",
                    "Self::ShellPasswd => 77,", "Self::SecretLine => 78,"):
            self.assertIn(pin, operator)
        for pin in ("USER_OP_PASSWD", "USER_OP_AUTH",
                    "USER_OP_SECRET_NEXT", "fn sh_secret"):
            self.assertIn(pin, init)
        self.assertEqual(abi["SYS_GETUID"], 21)
        self.assertEqual(abi["SYS_SETUID"], 22)
        self.assertEqual(abi["SYS_SPAWN_AS"], 23)
        self.assertIn("Self::SpawnAs => 74,", operator)
        self.assertIn("74 => spawn_as_command(),", init)
        syscall = read("src/execution/unified_guest/syscall.rs")
        self.assertIn("op == STORE_USERS", syscall)
        self.assertIn("handle_store_users", syscall)
        self.assertIn("[RT-UID] op=setuid", syscall)
        self.assertIn("flat_read_allowed", syscall)
        io = read("src/execution/unified_guest/io.rs")
        self.assertIn("AppendKind::Users", io)
        storage = read("src/storage.rs")
        for name in ("RECORD_VERSION_V6", "USER_TABLE_MARKER",
                     "META_TABLE_MARKER", "fn user_create_record",
                     "fn write_as_record", "fn access_allowed",
                     "RECORD_VERSION_V7", "PASSWD_TABLE_MARKER",
                     "fn set_password_record", "fn authenticate",
                     "fn sha256", "fn password_digest"):
            self.assertIn(name, storage)


    def test_service_units_contract_across_layers(self):
        # SVC-02: service line (79), ABI v0.28
        # STORE_UNITS, v8 unit table, init supervision.
        operator = read("src/process/operator.rs")
        for pin in ("Self::Service => 79,", "fn service_line_is_valid",
                    "fn unit_name_is_valid"):
            self.assertIn(pin, operator)
        init = init_source()
        for pin in ("79 => service_command(),", "sdk::store_units",
                    "UNIT_OP_DEFINE", "UNIT_OP_RECORD_EXIT",
                    "fn service_autostart", "fn start_unit",
                    "service: denied", "service: autostart "):
            self.assertIn(pin, init)
        abi = abi_consts()
        self.assertEqual(abi["STORE_UNITS"], 13)
        self.assertEqual(abi["ABI_VERSION_MINOR"], 31)
        numbers = read("crates/zyros-abi/src/numbers.rs")
        for pin in ("pub const UNIT_OP_DEFINE: u8 = 1;",
                    "pub const UNIT_OP_LIST: u8 = 2;",
                    "pub const UNIT_OP_SET_AUTOSTART: u8 = 3;",
                    "pub const UNIT_OP_RECORD_EXIT: u8 = 4;"):
            self.assertIn(pin, numbers)
        sdk = read("crates/zyros-abi/src/sdk.rs")
        self.assertIn("pub fn store_units(", sdk)
        syscall = read("src/execution/unified_guest/syscall.rs")
        self.assertIn("op == STORE_UNITS", syscall)
        self.assertIn("handle_store_units", syscall)
        self.assertIn("[RT-UNITS]", syscall)
        io = read("src/execution/unified_guest/io.rs")
        self.assertIn("AppendKind::Units", io)
        storage = read("src/storage.rs")
        for name in ("RECORD_VERSION_V8", "UNIT_TABLE_MARKER",
                     "MAX_UNITS", "fn unit_define_record",
                     "fn unit_set_autostart_record",
                     "fn unit_record_exit_record",
                     "fn unit_masks_acyclic"):
            self.assertIn(name, storage)

    def test_system_log_contract_across_layers(self):
        # LOG-01: log line (80), ABI v0.29 STORE_LOG,
        # v9 log ring, init event emission.
        operator = read("src/process/operator.rs")
        for pin in ("Self::ShellLog => 80,", "fn log_line_is_valid"):
            self.assertIn(pin, operator)
        init = init_source()
        for pin in ("80 => sh_log(),", "sdk::store_log",
                    "LOG_OP_APPEND", "LOG_OP_LIST",
                    "fn log_event", "login_ok_", "login_fail_",
                    "crash_", "install_ok"):
            self.assertIn(pin, init)
        abi = abi_consts()
        self.assertEqual(abi["STORE_LOG"], 14)
        self.assertEqual(abi["ABI_VERSION_MINOR"], 31)
        numbers = read("crates/zyros-abi/src/numbers.rs")
        for pin in ("pub const LOG_OP_APPEND: u8 = 1;",
                    "pub const LOG_OP_LIST: u8 = 2;"):
            self.assertIn(pin, numbers)
        sdk = read("crates/zyros-abi/src/sdk.rs")
        self.assertIn("pub fn store_log(", sdk)
        syscall = read("src/execution/unified_guest/syscall.rs")
        self.assertIn("op == STORE_LOG", syscall)
        self.assertIn("handle_store_log", syscall)
        self.assertIn("[RT-LOG]", syscall)
        io = read("src/execution/unified_guest/io.rs")
        self.assertIn("AppendKind::Log", io)
        storage = read("src/storage.rs")
        for name in ("RECORD_VERSION_V9", "LOG_TABLE_MARKER",
                     "MAX_LOG_ENTRIES", "fn log_append_record",
                     "fn log_msg_byte_is_valid"):
            self.assertIn(name, storage)

    def test_ipc_uid_authority_contract_across_layers(self):
        # IPC-01: ABI v0.31 ipc_policy, endpoint
        # owner/gid/mode in the IPC model, kernel
        # identity in the guest, probe + audit log.
        abi = abi_consts()
        self.assertEqual(abi["SYS_IPC_POLICY"], 24)
        self.assertEqual(abi["ABI_VERSION_MINOR"], 31)
        ipc = read("src/process/ipc.rs")
        for pin in ("pub struct IpcPolicy", "pub struct IpcCaller",
                    "fn delegate", "fn set_policy", "fn audit_drain",
                    "sender_uid", "0o622", "0o770"):
            self.assertIn(pin, ipc)
        syscall = read("src/execution/unified_guest/syscall.rs")
        for pin in ("SYS_IPC_POLICY", "fn ipc_caller",
                    "user_is_member", "[RT-IPC-DENY]",
                    "[RT-IPC-POLICY]"):
            self.assertIn(pin, syscall)
        init = init_source()
        for pin in ("sdk::ipc_policy", "IPC_POLICY_AUDIT_DRAIN",
                    "ipc_deny_", "spawn_as(IMAGE_UIDPROBE, 69"):
            self.assertIn(pin, init)
        probe = read("userspace/uidprobe/src/main.rs")
        for pin in ("ipcprobe uid=", "IPC_POLICY_DELEGATE",
                    "IPC_POLICY_SET"):
            self.assertIn(pin, probe)
        sdk = read("crates/zyros-abi/src/sdk.rs")
        self.assertIn("pub fn ipc_policy(", sdk)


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
        self.assertIn("(NODE_LINE_BYTES, NODE_OP_HEALTH, NODE_OP_STATUS, NODE_OP_DEVICE, NODE_OP_AGENT, NODE_OP_FABRIC)",
                      " ".join(compat.split()).replace("( ", "(").replace(" )", ")"))
        self.assertIn(f"({abi['NODE_LINE_BYTES']}, "
                      f"{abi['NODE_OP_HEALTH']}, {abi['NODE_OP_STATUS']}, "
                      f"{abi['NODE_OP_DEVICE']}, {abi['NODE_OP_AGENT']}, "
                      f"{abi['NODE_OP_FABRIC']})",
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
