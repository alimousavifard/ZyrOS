// SPDX-License-Identifier: MIT OR Apache-2.0
//! Single outstanding init request, serviced by the dispatcher with IF clear.
//!
//! PERF-04 (ADR-102): every submitted request begins an
//! `IoTracker` class deadline (write 2048 ticks, flush
//! and stop-flush 4096, all below the 8192-tick progress
//! window) and `service` checks it on every dispatcher
//! pass, so a stalled device is a classed
//! `store-*-timeout` failure even while other entities
//! keep dispatching. The write -> flush transition
//! completes the write and re-begins as `StoreFlush`.
//!
//! REC-01 (ADR-115): device error completions, submit
//! refusals and deadline expiries are contained, not
//! halts. The head request is abandoned (counted,
//! never completed), last-good is not advanced, the
//! mount degrades to read-only recovery, init wakes
//! with `-EIO` (or `-ETIMEDOUT` on deadline) and keeps
//! serving; later appends refuse classed at the mount.
//! A failed stop-flush still completes the power stop
//! (recorded degraded): shutdown must not wedge on a
//! dead device. The DMA bounce frame is never recycled
//! under a possibly-live transfer; the retained device
//! state owns it for the rest of the boot.
use super::*;
use crate::storage::{encode_record, BlockOp, Record};
use crate::unified::IoClass;

/// STO-15/16 (ADR-148/149): submit one store
/// operation to virtio-blk (async, unchanged) or to
/// the retained AHCI/NVMe session. Session execution
/// is synchronous at poll time (the drivers poll
/// anyway), so the io state machine, deadlines and
/// wake accounting stay identical; the payload is
/// staged in the static workspace sector. The session
/// sink window-checks every write LBA before any
/// command is built.
fn submit_op(
    context: &mut UnifiedContext,
    session_backed: bool,
    op: BlockOp,
    lba: u64,
    data: Option<&[u8; crate::storage::SECTOR_BYTES]>,
) -> bool {
    if !session_backed {
        return submit(
            &mut context.store_dev,
            &mut context.store_queue,
            op,
            lba,
            data,
        );
    }
    let workspace = install_workspace();
    if workspace.session.is_none() || workspace.session_pending.is_some() {
        return false;
    }
    workspace.session_pending = Some(match op {
        BlockOp::Write => {
            let Some(data) = data else { return false };
            if !core::ptr::eq(data, &workspace.sector) {
                workspace.sector.copy_from_slice(data);
            }
            SessionPending::Write { lba }
        }
        BlockOp::Flush => SessionPending::Flush,
        BlockOp::Read => SessionPending::Read { lba },
    });
    true
}

/// STO-15/16: poll counterpart of `submit_op`. The
/// retained session executes the pending operation
/// now and reports completion in the same pass.
fn poll_op(
    context: &mut UnifiedContext,
    session_backed: bool,
    read_out: Option<&mut [u8; crate::storage::SECTOR_BYTES]>,
) -> Result<bool, ()> {
    if !session_backed {
        return poll(&mut context.store_dev, &mut context.store_queue, read_out);
    }
    let workspace = install_workspace();
    let Some(pending) = workspace.session_pending.take() else {
        return Err(());
    };
    let Some(session) = workspace.session.as_mut() else {
        return Err(());
    };
    let ok = match (session, pending) {
        (RetainedSession::Ahci(session), SessionPending::Write { lba }) => {
            session.write_sector(lba, &workspace.sector).is_ok()
        }
        (RetainedSession::Ahci(session), SessionPending::Flush) => session.flush().is_ok(),
        (RetainedSession::Ahci(session), SessionPending::Read { lba }) => match read_out {
            Some(out) => session.read_sector(lba, out).is_ok(),
            None => return Err(()),
        },
        (RetainedSession::Nvme(session), SessionPending::Write { lba }) => {
            session.write_sector(lba, &workspace.sector).is_ok()
        }
        (RetainedSession::Nvme(session), SessionPending::Flush) => session.flush().is_ok(),
        (RetainedSession::Nvme(session), SessionPending::Read { lba }) => match read_out {
            Some(out) => session.read_sector(lba, out).is_ok(),
            None => return Err(()),
        },
    };
    if ok {
        Ok(true)
    } else {
        Err(())
    }
}

fn flush_op(context: &mut UnifiedContext, session_backed: bool) -> bool {
    submit_op(context, session_backed, BlockOp::Flush, 0, None)
}

/// STO-15/16: a store device exists when virtio-blk
/// is present or the store is mounted from a session.
fn store_present(context: &UnifiedContext) -> bool {
    context.store_dev.present() || install_workspace().session_store
}

fn now() -> u64 {
    exceptions::userpreempt::tick_cell()
}

/// REC-01: contain one storage failure. Abandon the
/// head request, degrade the mount, record the
/// containment and wake init with `errno` -- except a
/// stop-flush, which wakes with 0 so the power stop
/// proceeds degraded. `class` is the exact failure
/// class (`store-write-failed`, `store-flush-timeout`,
/// ...); its domain is storage by prefix.
fn contain_io_failure(context: &mut UnifiedContext, class: &str, errno: i64) {
    // STO-15/16: a contained session operation never executes
    // late; drop its pending slot with the request.
    install_workspace().session_pending = None;
    let Some(op) = context.io.take() else {
        return;
    };
    let seq = match &op {
        Operation::Writing(append) | Operation::Flushing(append) => append.record.seq,
        // STO-01: format steps carry the fresh record.
        Operation::Erasing { record, .. } | Operation::EraseFlushing { record } => record.seq,
        Operation::InstallFormat { generation, .. } => *generation,
        // STO-17: repair failures keep the recovered
        // plan; consent may retry the idempotent repair.
        Operation::GptRepair { .. } => context.install_plan.map(|plan| plan.identity).unwrap_or(0),
        Operation::Stopping => context.store.record.seq,
    };
    if let Operation::InstallFormat { generation, .. } = &op {
        // STO-07: a contained device failure leaves the
        // journal intent-classifiable; consent may retry
        // the same generation. Nothing is committed.
        context.install_state = crate::install::FormatState::Intent {
            generation: *generation,
        };
    }
    context.store_queue.abandon();
    let mount = context.store.note_io_failure();
    serial::write_str("[RT-STORE-IO-FAIL] class=");
    serial::write_str(class);
    serial::write_str(" seq=");
    serial::write_dec_u64(seq);
    serial::write_str(" errno=");
    serial::write_dec_u64(errno as u64);
    serial::write_str(" mount=");
    serial::write_str(mount.as_str());
    serial::write_str(" io_failures=");
    serial::write_dec_u64(context.store.io_failures);
    serial::write_str(" abandoned=");
    serial::write_dec_u64(context.store_queue.abandoned());
    serial::write_str(" retained=0\r\n");
    record_contained(
        context,
        class,
        crate::unified::RecoveryAction::ReadonlyRecovery,
        seq,
    );
    if matches!(op, Operation::Stopping) {
        // Power stop proceeds degraded: the flush is
        // recorded, the console stop step follows, and
        // init exits clean exactly as on success.
        serial::write_str("[RT-STORE-FLUSH] seq=");
        serial::write_dec_u64(context.store.record.seq);
        serial::write_str(" boot_count=");
        serial::write_dec_u64(context.store.record.boot_count);
        serial::write_str(" class=power-stop-degraded\r\n");
        serial::write_str("[RT-POWER-STOP] step=7 svc=0 name=console pid=");
        serial::write_dec_u64(context.ipc.receiver(CHAN_CONSOLE_OUT));
        serial::write_str(" state=running class=stop-next\r\n");
        context.user_frames[0].rax = 0;
    } else {
        context.user_frames[0].rax = (-errno) as u64;
    }
    let id = context.table.workers() + 1;
    if context.table.complete_io(id).is_err() {
        fail("io-wake", id);
    }
}

/// Deadline check, run on every dispatcher pass (from
/// `service`, and again from the operational progress
/// watchdog as a backstop). On expiry: count the
/// timeout, emit `[RT-IO-TIMEOUT]` with the class, age,
/// deadline and last-success tick, then contain it
/// (REC-01) with `-ETIMEDOUT` to the waiter.
/// Checked before polling completion: a request that
/// only completes after its deadline has still missed
/// the bound it was given.
pub(super) fn check_overdue(context: &mut UnifiedContext) {
    if context.io.is_none() {
        return;
    }
    let Some((class, age, deadline)) = context.io_tracker.overdue(now()) else {
        return;
    };
    let seq = match context.io.as_ref() {
        Some(Operation::Writing(append) | Operation::Flushing(append)) => append.record.seq,
        Some(Operation::Erasing { record, .. } | Operation::EraseFlushing { record }) => record.seq,
        Some(Operation::InstallFormat { generation, .. }) => *generation,
        Some(Operation::GptRepair { .. }) => {
            context.install_plan.map(|plan| plan.identity).unwrap_or(0)
        }
        _ => context.store.record.seq,
    };
    context.io_tracker.note_timeout();
    serial::write_str("[RT-IO-TIMEOUT] class=");
    serial::write_str(class.as_str());
    serial::write_str(" age_ticks=");
    serial::write_dec_u64(age);
    serial::write_str(" deadline_ticks=");
    serial::write_dec_u64(deadline);
    serial::write_str(" last_success_tick=");
    serial::write_dec_u64(context.io_tracker.last_success_any_tick());
    serial::write_str(" seq=");
    serial::write_dec_u64(seq);
    serial::write_str(" retained=0\r\n");
    contain_io_failure(context, class.timeout_class(), ETIMEDOUT);
}

/// FS-01: what one append is for, so completion logs
/// and answers the exact operation (note length, fs
/// data length, or 0 for delete) instead of assuming
/// every append is a note write.
#[derive(Clone, Copy)]
pub(super) enum AppendKind {
    Note,
    FsPut {
        name: [u8; crate::storage::OBJECT_NAME_MAX_BYTES],
        name_len: usize,
        data_len: usize,
    },
    FsDelete {
        name: [u8; crate::storage::OBJECT_NAME_MAX_BYTES],
        name_len: usize,
    },
    /// STO-01: the fresh record written after a
    /// confirmed format erased every slot; completion
    /// commits it as a healthy mount, not an append
    /// over last-good.
    Format,
}

/// One record append in flight (write, then flush,
/// then commit): the record plus its operation kind.
#[derive(Clone, Copy)]
pub(super) struct PendingAppend {
    pub record: Record,
    pub kind: AppendKind,
}

pub(super) enum Operation {
    Writing(PendingAppend),
    Flushing(PendingAppend),
    /// STO-01: erasing slot `slot` (zero sector) on the
    /// way to writing the fresh `record`. One request
    /// at a time, each with its own I/O deadline; a
    /// failure leaves the mount in recovery (some
    /// slots may already be zero) and format can be
    /// retried, because eligibility is the mount state,
    /// not the slot contents.
    Erasing {
        record: Record,
        slot: u64,
    },
    /// STO-01: flush after the last erase, before the
    /// fresh record write.
    EraseFlushing {
        record: Record,
    },
    Stopping,
    /// STO-07: journaled data-partition format steps.
    /// Writes go only to the two header sectors inside
    /// the ready plan's data partition.
    /// STO-17: consent-gated primary-GPT repair steps.
    /// Plan and validated backup header live in the
    /// context/workspace, not this enum (dispatcher
    /// context size); writes stay inside LBA
    /// 1..2+entry-array-sectors, header written last.
    GptRepair {
        phase: u8,
        index: u8,
        crc: u32,
    },
    InstallFormat {
        plan: crate::install::Plan,
        generation: u64,
        step: u8,
        // The readback sector lives in the static
        // install workspace, not in this enum: a
        // 512-byte variant inflated the by-value
        // dispatcher context past the bootstrap-stack
        // headroom gate (STO-07 CI diagnosis).
    },
}

pub(super) const INSTALL_WRITE_INTENT_A: u8 = 0;
pub(super) const INSTALL_FLUSH_INTENT: u8 = 1;
// STO-08: steps 2..18 erase the 16 store slots after
// the intent is durable and before any committed
// header, so stale records can never resurrect at
// mount; power loss here stays intent-classifiable.
pub(super) const INSTALL_ERASE_FIRST: u8 = 2;
pub(super) const INSTALL_FLUSH_ERASE: u8 = 18;
pub(super) const INSTALL_WRITE_COMMITTED_B: u8 = 19;
pub(super) const INSTALL_FLUSH_COMMITTED_B: u8 = 20;
pub(super) const INSTALL_READ_A: u8 = 21;
pub(super) const INSTALL_READ_B: u8 = 22;
pub(super) const INSTALL_WRITE_COMMITTED_A: u8 = 23;
pub(super) const INSTALL_FLUSH_COMMITTED_A: u8 = 24;
pub(super) const INSTALL_READBACK_A: u8 = 25;

/// STO-07: start a consent-gated journaled format.
/// The syscall layer has already checked the ready
/// plan, exact consent suffix and journal state.
pub(super) fn start_install_format(
    context: &mut UnifiedContext,
    id: u64,
    frame: UserFrame,
    plan: crate::install::Plan,
    generation: u64,
) -> Option<i64> {
    if id != context.table.workers() + 1 || context.io.is_some() {
        fail("io-owner", id);
    }
    let data = plan.data.expect("ready plan has data");
    let sector = crate::install::encode_format_header(
        &plan,
        crate::install::FormatSlotState::Intent,
        0,
        generation,
    );
    // STO-15/16: arm the session sink window to
    // exactly the two header sectors plus the store
    // slots inside the data partition; GPT/ESP/
    // reserved are outside it and can never be
    // written through this path.
    if plan.ahci_source || plan.nvme_source {
        if let Some(session) = install_workspace().session.as_mut() {
            session.arm_write_window(
                data.first_lba,
                data.first_lba + 2 + crate::storage::SLOT_COUNT as u64,
            );
        }
    }
    if !submit_op(
        context,
        plan.ahci_source || plan.nvme_source,
        BlockOp::Write,
        data.first_lba,
        Some(&sector),
    ) {
        context.install_state = crate::install::FormatState::Intent { generation };
        let mount = context.store.note_io_failure();
        serial::write_str("[INFO] install-format result=error class=submit generation=");
        serial::write_dec_u64(generation);
        serial::write_str(" mount=");
        serial::write_str(mount.as_str());
        serial::write_str(" store=refused\r\n");
        record_contained(
            context,
            "install-format-submit",
            crate::unified::RecoveryAction::ReadonlyRecovery,
            generation,
        );
        return Some(EIO);
    }
    context.io_tracker.begin(IoClass::StoreWrite, now());
    context.user_frames[0] = frame;
    context.io = Some(Operation::InstallFormat {
        plan,
        generation,
        step: INSTALL_WRITE_INTENT_A,
    });
    if context.table.block_io(id).is_err() {
        fail("io-block", id);
    }
    None
}

pub(super) const REPAIR_COPY_READ: u8 = 0;
pub(super) const REPAIR_COPY_WRITE: u8 = 1;
pub(super) const REPAIR_FLUSH_ENTRIES: u8 = 2;
pub(super) const REPAIR_WRITE_HEADER: u8 = 3;
pub(super) const REPAIR_FLUSH_HEADER: u8 = 4;
pub(super) const REPAIR_READ_HEADER: u8 = 5;
pub(super) const REPAIR_READ_ENTRIES: u8 = 6;

/// STO-17: repair facts bound to the installed plan:
/// source slot by plan flags, identity must match.
fn repair_info(context: &UnifiedContext) -> Option<RepairInfo> {
    let plan = context.install_plan?;
    let slot = if plan.ahci_source {
        1
    } else if plan.nvme_source {
        2
    } else {
        0
    };
    install_workspace().repair[slot].filter(|info| info.identity == plan.identity)
}

/// STO-17: start consent-gated primary-GPT repair.
/// The syscall layer has checked the ready recovered
/// plan, exact repair consent and repair facts. Entry
/// sectors copy first, flush, header sector last,
/// flush, then readback: power loss before the header
/// lands stays backup-recoverable, and re-running the
/// repair is idempotent.
pub(super) fn start_gpt_repair(
    context: &mut UnifiedContext,
    id: u64,
    frame: UserFrame,
) -> Option<i64> {
    if id != context.table.workers() + 1 || context.io.is_some() {
        fail("io-owner", id);
    }
    let plan = context.install_plan.expect("repair implies plan");
    let info = repair_info(context).expect("repair implies facts");
    let array_sectors = info.backup.entry_array_sectors();
    // Arm the session sink window to exactly the
    // primary header plus entry array; the protective
    // MBR, ESP, data and reserved are outside it.
    if plan.ahci_source || plan.nvme_source {
        if let Some(session) = install_workspace().session.as_mut() {
            session.arm_write_window(1, 2 + array_sectors);
        }
    }
    let (phase, op, lba) = if array_sectors > 0 {
        (REPAIR_COPY_READ, BlockOp::Read, info.backup.entries_lba)
    } else {
        install_workspace().sector =
            crate::gpt::primary_header_sector(&info.backup, info.backup.my_lba + 1)
                .expect("repair header reconstructs");
        (REPAIR_WRITE_HEADER, BlockOp::Write, 1)
    };
    let payload = (phase == REPAIR_WRITE_HEADER).then(|| &install_workspace().sector);
    if !submit_op(
        context,
        plan.ahci_source || plan.nvme_source,
        op,
        lba,
        payload,
    ) {
        serial::write_str("[INFO] gpt-repair result=error class=submit writes=0\r\n");
        record_contained(
            context,
            "gpt-repair-submit",
            crate::unified::RecoveryAction::ReadonlyRecovery,
            plan.identity,
        );
        return Some(EIO);
    }
    context.io_tracker.begin(IoClass::StoreWrite, now());
    context.user_frames[0] = frame;
    context.io = Some(Operation::GptRepair {
        phase,
        index: 0,
        crc: 0,
    });
    if context.table.block_io(id).is_err() {
        fail("io-block", id);
    }
    None
}

/// STO-17 readback mismatch: primary stays
/// backup-recoverable for this boot, no further
/// writes, init wakes `-EIO`; consent may retry.
fn contain_repair_readback(context: &mut UnifiedContext) {
    context.io = None;
    let identity = context.install_plan.map(|plan| plan.identity).unwrap_or(0);
    serial::write_str("[INFO] gpt-repair result=error class=readback-mismatch identity=");
    serial::write_hex_u64(identity);
    serial::write_str("\r\n");
    record_contained(
        context,
        "gpt-repair-readback",
        crate::unified::RecoveryAction::ReadonlyRecovery,
        identity,
    );
    context.user_frames[0].rax = (-EIO) as u64;
    let id = context.table.workers() + 1;
    if context.table.complete_io(id).is_err() {
        fail("io-wake", id);
    }
}

/// STO-07 readback mismatch: journal is corrupt for
/// this boot, no further writes, init wakes `-EIO`.
fn contain_install_readback(context: &mut UnifiedContext, generation: u64) {
    context.io = None;
    context.install_state = crate::install::FormatState::Corrupt {
        reason: "readback-mismatch",
    };
    let mount = context.store.note_io_failure();
    serial::write_str("[INFO] install-format result=error class=readback-mismatch generation=");
    serial::write_dec_u64(generation);
    serial::write_str(" mount=");
    serial::write_str(mount.as_str());
    serial::write_str(" store=refused\r\n");
    record_contained(
        context,
        "install-format-readback",
        crate::unified::RecoveryAction::ReadonlyRecovery,
        generation,
    );
    context.user_frames[0].rax = (-EIO) as u64;
    let id = context.table.workers() + 1;
    if context.table.complete_io(id).is_err() {
        fail("io-wake", id);
    }
}

/// STO-01: start a confirmed format. Erases slot 0
/// first; `service` walks the remaining slots, flushes,
/// then writes/flushes/commits the fresh record through
/// the ordinary append path. Submit refusal is
/// contained exactly like an append submit refusal.
pub(super) fn start_format(
    context: &mut UnifiedContext,
    id: u64,
    frame: UserFrame,
    record: Record,
) -> Option<i64> {
    if id != context.table.workers() + 1 || context.io.is_some() {
        fail("io-owner", id);
    }
    if !submit_op(
        context,
        install_workspace().session_store,
        BlockOp::Write,
        store_slot_lba(0),
        Some(&[0u8; crate::storage::SECTOR_BYTES]),
    ) {
        let mount = context.store.note_io_failure();
        serial::write_str("[RT-STORE-IO-FAIL] class=store-format-submit seq=");
        serial::write_dec_u64(record.seq);
        serial::write_str(" errno=");
        serial::write_dec_u64(EIO as u64);
        serial::write_str(" mount=");
        serial::write_str(mount.as_str());
        serial::write_str(" io_failures=");
        serial::write_dec_u64(context.store.io_failures);
        serial::write_str(" abandoned=");
        serial::write_dec_u64(context.store_queue.abandoned());
        serial::write_str(" retained=0\r\n");
        record_contained(
            context,
            "store-format-submit",
            crate::unified::RecoveryAction::ReadonlyRecovery,
            record.seq,
        );
        return Some(EIO);
    }
    context.io_tracker.begin(IoClass::StoreWrite, now());
    context.user_frames[0] = frame;
    context.io = Some(Operation::Erasing { record, slot: 0 });
    if context.table.block_io(id).is_err() {
        fail("io-block", id);
    }
    None
}

/// Start one init storage operation. Returns `Some(errno)`
/// when the submit itself was refused and contained
/// (REC-01): the caller answers init immediately with
/// `-errno` and init never blocks. `None` means the
/// operation is in flight and init is io-blocked.
pub(super) fn start(
    context: &mut UnifiedContext,
    id: u64,
    frame: UserFrame,
    append: Option<PendingAppend>,
) -> Option<i64> {
    if id != context.table.workers() + 1 || context.io.is_some() {
        fail("io-owner", id);
    }
    let op = if let Some(append) = append {
        let record = append.record;
        if !submit_op(
            context,
            install_workspace().session_store,
            BlockOp::Write,
            store_slot_lba(context.store.next_slot),
            Some(&encode_record(&record)),
        ) {
            // REC-01: submit refusal (absent/dead device
            // or queue state) degrades the mount and
            // answers -EIO; nothing was submitted, so
            // nothing is abandoned.
            let mount = context.store.note_io_failure();
            serial::write_str("[RT-STORE-IO-FAIL] class=store-submit seq=");
            serial::write_dec_u64(record.seq);
            serial::write_str(" errno=");
            serial::write_dec_u64(EIO as u64);
            serial::write_str(" mount=");
            serial::write_str(mount.as_str());
            serial::write_str(" io_failures=");
            serial::write_dec_u64(context.store.io_failures);
            serial::write_str(" abandoned=");
            serial::write_dec_u64(context.store_queue.abandoned());
            serial::write_str(" retained=0\r\n");
            record_contained(
                context,
                "store-submit",
                crate::unified::RecoveryAction::ReadonlyRecovery,
                record.seq,
            );
            return Some(EIO);
        }
        context.io_tracker.begin(IoClass::StoreWrite, now());
        Operation::Writing(append)
    } else if !store_present(context) {
        // STO-01 degraded boot: no device, nothing to
        // flush. The stop still io-blocks for one
        // service pass so wake accounting stays exact;
        // `service` completes it clean (no IO-FAIL).
        context.io_tracker.begin(IoClass::StoreStopFlush, now());
        Operation::Stopping
    } else {
        if !flush_op(context, install_workspace().session_store) {
            // REC-01: stop-flush submit refused; the
            // power stop still proceeds degraded, with
            // init io-blocked for exactly one service
            // pass so the wake accounting stays exact.
            context.io_tracker.begin(IoClass::StoreStopFlush, now());
            context.user_frames[0] = frame;
            context.io = Some(Operation::Stopping);
            if context.table.block_io(id).is_err() {
                fail("io-block", id);
            }
            contain_io_failure(context, "store-stop-flush-failed", EIO);
            return None;
        }
        context.io_tracker.begin(IoClass::StoreStopFlush, now());
        Operation::Stopping
    };
    context.user_frames[0] = frame;
    context.io = Some(op);
    if context.table.block_io(id).is_err() {
        fail("io-block", id);
    }
    None
}
/// At most one completion per turn. The per-class I/O
/// deadline (checked first, every pass) bounds stalled
/// hardware; the progress watchdog is only a backstop.
pub(super) fn service(context: &mut UnifiedContext) {
    if context.io.is_none() {
        return;
    }
    check_overdue(context);
    if context.io.is_none() {
        // REC-01: deadline containment already woke init.
        return;
    }
    if matches!(context.io, Some(Operation::Stopping)) && !store_present(context) {
        // STO-01: absent-device stop-flush completes
        // clean; fall through to the Stopping outcome
        // below by taking the operation directly.
        context.io_tracker.complete(now());
        serial::write_str("[RT-STORE-FLUSH] seq=");
        serial::write_dec_u64(context.store.record.seq);
        serial::write_str(" boot_count=");
        serial::write_dec_u64(context.store.record.boot_count);
        serial::write_str(" class=power-stop\r\n");
        serial::write_str("[RT-POWER-STOP] step=7 svc=0 name=console pid=");
        serial::write_dec_u64(context.ipc.receiver(CHAN_CONSOLE_OUT));
        serial::write_str(" state=running class=stop-next\r\n");
        context.io = None;
        context.store.flushes += 1;
        context.user_frames[0].rax = 0;
        let id = context.table.workers() + 1;
        if context.table.complete_io(id).is_err() {
            fail("io-wake", id);
        }
        return;
    }
    // STO-07 read steps own the sector buffer the
    // completion copies into; every other operation is
    // write/flush only.
    let read_out = match &context.io {
        Some(Operation::InstallFormat { step, .. })
            if matches!(*step, INSTALL_READ_A | INSTALL_READ_B | INSTALL_READBACK_A) =>
        {
            Some(&mut install_workspace().sector)
        }
        // STO-17: repair reads land in the workspace
        // sector (copy source, then readback).
        Some(Operation::GptRepair { phase, .. })
            if matches!(
                *phase,
                REPAIR_COPY_READ | REPAIR_READ_HEADER | REPAIR_READ_ENTRIES
            ) =>
        {
            Some(&mut install_workspace().sector)
        }
        _ => None,
    };
    let session_op = match &context.io {
        Some(Operation::InstallFormat { plan, .. }) => plan.ahci_source || plan.nvme_source,
        Some(Operation::GptRepair { .. }) => context
            .install_plan
            .is_some_and(|plan| plan.ahci_source || plan.nvme_source),
        _ => install_workspace().session_store,
    };
    match poll_op(context, session_op, read_out) {
        Ok(false) => return,
        Err(()) => {
            // REC-01: a failed write/flush leaves
            // persistence uncertain. Do not advance
            // last-good, acknowledge the write or
            // recycle the DMA owner; degrade the mount
            // and answer -EIO instead of halting.
            let class = match context.io.as_ref().expect("pending I/O") {
                Operation::Writing(_) => "store-write-failed",
                Operation::Flushing(_) => "store-flush-uncertain",
                Operation::Erasing { .. } => "store-format-erase-failed",
                Operation::EraseFlushing { .. } => "store-format-flush-uncertain",
                Operation::InstallFormat { .. } => "install-format-failed",
                Operation::GptRepair { .. } => "gpt-repair-failed",
                Operation::Stopping => "store-stop-flush-failed",
            };
            contain_io_failure(context, class, EIO);
            return;
        }
        Ok(true) => {}
    }
    let mut count_flush = true;
    let outcome = match context.io.take().expect("pending I/O") {
        Operation::Erasing { record, slot } => {
            context.io_tracker.complete(now());
            if slot + 1 < crate::storage::SLOT_COUNT as u64 {
                if !submit_op(
                    context,
                    install_workspace().session_store,
                    BlockOp::Write,
                    store_slot_lba((slot + 1) as usize),
                    Some(&[0u8; crate::storage::SECTOR_BYTES]),
                ) {
                    context.io = Some(Operation::Erasing { record, slot });
                    contain_io_failure(context, "store-format-erase-failed", EIO);
                    return;
                }
                context.io_tracker.begin(IoClass::StoreWrite, now());
                context.io = Some(Operation::Erasing {
                    record,
                    slot: slot + 1,
                });
                return;
            }
            if !flush_op(context, install_workspace().session_store) {
                context.io = Some(Operation::EraseFlushing { record });
                contain_io_failure(context, "store-format-flush-uncertain", EIO);
                return;
            }
            context.io_tracker.begin(IoClass::StoreFlush, now());
            context.io = Some(Operation::EraseFlushing { record });
            return;
        }
        Operation::EraseFlushing { record } => {
            context.io_tracker.complete(now());
            context.store.flushes += 1;
            // Every slot is erased and flushed; write the
            // fresh record at slot 0 through the ordinary
            // append path (write, flush, commit).
            context.store.next_slot = 0;
            let append = PendingAppend {
                record,
                kind: AppendKind::Format,
            };
            if !submit_op(
                context,
                install_workspace().session_store,
                BlockOp::Write,
                store_slot_lba(0),
                Some(&encode_record(&record)),
            ) {
                context.io = Some(Operation::Writing(append));
                contain_io_failure(context, "store-format-write-failed", EIO);
                return;
            }
            context.io_tracker.begin(IoClass::StoreWrite, now());
            context.io = Some(Operation::Writing(append));
            return;
        }
        Operation::Writing(append) => {
            context.io_tracker.complete(now());
            if !flush_op(context, install_workspace().session_store) {
                // REC-01: flush submit refused after the
                // write landed; persistence is uncertain,
                // so the record is not committed.
                context.io = Some(Operation::Flushing(append));
                contain_io_failure(context, "store-flush-uncertain", EIO);
                return;
            }
            context.io_tracker.begin(IoClass::StoreFlush, now());
            context.io = Some(Operation::Flushing(append));
            return;
        }
        Operation::Flushing(append) => {
            context.io_tracker.complete(now());
            context
                .phase
                .mark(crate::unified::Phase::StoreWriteComplete, now());
            let record = append.record;
            if matches!(append.kind, AppendKind::Format) {
                context.store.commit_format(record);
            } else {
                context.store.commit_append(record);
            }
            context.store.writes += 1;
            match append.kind {
                AppendKind::Note => {
                    let note = record.note_bytes();
                    let len = note.len() as u64;
                    serial::write_str("[RT-STORE-WRITE] seq=");
                    serial::write_dec_u64(context.store.record.seq);
                    serial::write_str(" boot_count=");
                    serial::write_dec_u64(context.store.record.boot_count);
                    serial::write_str(" note_len=");
                    serial::write_dec_u64(len);
                    serial::write_str(" checksum=");
                    serial::write_hex_u64(checksum_fnv1a64(note));
                    serial::write_str(" flushed=1\r\n");
                    len
                }
                // FS-01: object appends log their own
                // exact record; the note record above
                // stays note-only for the demo checker.
                AppendKind::FsPut {
                    name,
                    name_len,
                    data_len,
                } => {
                    serial::write_str("[RT-STORE-FS] op=put result=ok seq=");
                    serial::write_dec_u64(context.store.record.seq);
                    serial::write_str(" name=");
                    serial::write_str(core::str::from_utf8(&name[..name_len]).unwrap_or("?"));
                    serial::write_str(" len=");
                    serial::write_dec_u64(data_len as u64);
                    serial::write_str(" objects=");
                    serial::write_dec_u64(context.store.record.object_count() as u64);
                    serial::write_str(" flushed=1\r\n");
                    data_len as u64
                }
                AppendKind::Format => {
                    serial::write_str("[RT-STORE-FORMAT] result=ok seq=");
                    serial::write_dec_u64(context.store.record.seq);
                    serial::write_str(" boot_count=");
                    serial::write_dec_u64(context.store.record.boot_count);
                    serial::write_str(" id=");
                    serial::write_hex_u64(context.store.record.node_id);
                    serial::write_str(" mount=");
                    serial::write_str(context.store.mount_state.as_str());
                    serial::write_str(" flushed=1\r\n");
                    0
                }
                AppendKind::FsDelete { name, name_len } => {
                    serial::write_str("[RT-STORE-FS] op=delete result=ok seq=");
                    serial::write_dec_u64(context.store.record.seq);
                    serial::write_str(" name=");
                    serial::write_str(core::str::from_utf8(&name[..name_len]).unwrap_or("?"));
                    serial::write_str(" objects=");
                    serial::write_dec_u64(context.store.record.object_count() as u64);
                    serial::write_str(" flushed=1\r\n");
                    0
                }
            }
        }
        Operation::InstallFormat {
            plan,
            generation,
            step,
        } => {
            context.io_tracker.complete(now());
            let data = plan.data.expect("ready plan has data");
            // Verify readback steps before advancing:
            // intent A, then committed B, then final A.
            // Expected header encoded into the static
            // workspace: no 512-byte stack temporary in
            // the dispatcher service frame.
            let has_expected = match step {
                INSTALL_READ_A => {
                    install_workspace().expected = crate::install::encode_format_header(
                        &plan,
                        crate::install::FormatSlotState::Intent,
                        0,
                        generation,
                    );
                    true
                }
                INSTALL_READ_B => {
                    install_workspace().expected = crate::install::encode_format_header(
                        &plan,
                        crate::install::FormatSlotState::Committed,
                        1,
                        generation,
                    );
                    true
                }
                INSTALL_READBACK_A => {
                    install_workspace().expected = crate::install::encode_format_header(
                        &plan,
                        crate::install::FormatSlotState::Committed,
                        0,
                        generation,
                    );
                    true
                }
                _ => false,
            };
            if has_expected {
                let workspace = install_workspace();
                if workspace.sector != workspace.expected {
                    contain_install_readback(context, generation);
                    return;
                }
            }
            if step == INSTALL_READBACK_A {
                context.install_state = crate::install::FormatState::Formatted { generation };
                // STO-08: mount the freshly erased store
                // region in this boot too, in place (no
                // MountScan/StoreState stack temporaries);
                // counters carry over; STO-09 provisions
                // the plan identity as the store identity,
                // persisted by the first append.
                install_workspace().scan.reset();
                context.store.mount_at_into(
                    &install_workspace().scan,
                    data.first_lba + 2,
                    data.last_lba + 1,
                );
                context.store.formats += 1;
                context.store.record.node_id = plan.identity;
                install_workspace().store_base_lba = data.first_lba + 2;
                install_workspace().store_end_lba = data.last_lba + 1;
                // STO-15/16: a session format mounts the
                // store from the retained session in this
                // boot; narrow the sink window to the
                // store slots so headers can never be
                // rewritten.
                if plan.ahci_source || plan.nvme_source {
                    install_workspace().session_store = true;
                    if let Some(session) = install_workspace().session.as_mut() {
                        session.arm_write_window(
                            data.first_lba + 2,
                            data.first_lba + 2 + crate::storage::SLOT_COUNT as u64,
                        );
                    }
                }
                serial::write_str("[INFO] install-format result=formatted generation=");
                serial::write_dec_u64(generation);
                serial::write_str(" identity=");
                serial::write_hex_u64(plan.identity);
                serial::write_str(" data=p");
                serial::write_dec_u64(u64::from(data.index));
                serial::write_str(" readback=ok store=mounted-data store-identity=provisioned\r\n");
                count_flush = false;
                0
            } else {
                if matches!(
                    step,
                    INSTALL_FLUSH_INTENT
                        | INSTALL_FLUSH_ERASE
                        | INSTALL_FLUSH_COMMITTED_B
                        | INSTALL_FLUSH_COMMITTED_A
                ) {
                    context.store.flushes += 1;
                }
                if matches!(
                    step,
                    INSTALL_WRITE_INTENT_A | INSTALL_WRITE_COMMITTED_B | INSTALL_WRITE_COMMITTED_A
                ) || (INSTALL_ERASE_FIRST..INSTALL_FLUSH_ERASE).contains(&step)
                {
                    context.store.writes += 1;
                }
                let next = step + 1;
                // Write payload staged in the static
                // workspace sector, not a 512-byte stack
                // temporary in the service frame.
                let (op, lba, has_payload) = match next {
                    INSTALL_FLUSH_INTENT
                    | INSTALL_FLUSH_ERASE
                    | INSTALL_FLUSH_COMMITTED_B
                    | INSTALL_FLUSH_COMMITTED_A => (BlockOp::Flush, 0, false),
                    INSTALL_ERASE_FIRST..INSTALL_FLUSH_ERASE => {
                        install_workspace().sector = [0u8; crate::storage::SECTOR_BYTES];
                        (
                            BlockOp::Write,
                            data.first_lba + 2 + u64::from(next - INSTALL_ERASE_FIRST),
                            true,
                        )
                    }
                    INSTALL_WRITE_COMMITTED_B => {
                        install_workspace().sector = crate::install::encode_format_header(
                            &plan,
                            crate::install::FormatSlotState::Committed,
                            1,
                            generation,
                        );
                        (BlockOp::Write, data.first_lba + 1, true)
                    }
                    INSTALL_READ_A | INSTALL_READBACK_A => (BlockOp::Read, data.first_lba, false),
                    INSTALL_READ_B => (BlockOp::Read, data.first_lba + 1, false),
                    INSTALL_WRITE_COMMITTED_A => {
                        install_workspace().sector = crate::install::encode_format_header(
                            &plan,
                            crate::install::FormatSlotState::Committed,
                            0,
                            generation,
                        );
                        (BlockOp::Write, data.first_lba, true)
                    }
                    _ => fail("install-format-step", u64::from(next)),
                };
                // Bounds proof at the sink: every write
                // lands on a header or store-slot sector
                // strictly inside the data partition.
                if op == BlockOp::Write
                    && !(data.first_lba..data.first_lba + 2 + crate::storage::SLOT_COUNT as u64)
                        .contains(&lba)
                {
                    fail("install-format-bounds", lba);
                }
                if !submit_op(
                    context,
                    plan.ahci_source || plan.nvme_source,
                    op,
                    lba,
                    has_payload.then(|| &install_workspace().sector),
                ) {
                    context.io = Some(Operation::InstallFormat {
                        plan,
                        generation,
                        step: next,
                    });
                    contain_io_failure(context, "install-format-submit", EIO);
                    return;
                }
                context.io_tracker.begin(
                    if op == BlockOp::Flush {
                        IoClass::StoreFlush
                    } else {
                        IoClass::StoreWrite
                    },
                    now(),
                );
                context.io = Some(Operation::InstallFormat {
                    plan,
                    generation,
                    step: next,
                });
                return;
            }
        }
        Operation::GptRepair { phase, index, crc } => {
            context.io_tracker.complete(now());
            let plan = context.install_plan.expect("repair implies plan");
            let info = repair_info(context).expect("repair implies facts");
            let backup = info.backup;
            let array_sectors = backup.entry_array_sectors();
            let session_backed = plan.ahci_source || plan.nvme_source;
            // Readback validation before advancing:
            // header byte-exact against the reconstructed
            // sector, entry sectors CRC-streamed.
            let mut crc = crc;
            if phase == REPAIR_READ_HEADER {
                install_workspace().expected =
                    crate::gpt::primary_header_sector(&backup, backup.my_lba + 1)
                        .expect("repair header reconstructs");
                let workspace = install_workspace();
                if workspace.sector != workspace.expected {
                    contain_repair_readback(context);
                    return;
                }
            }
            if phase == REPAIR_READ_ENTRIES {
                let total = backup.entry_array_bytes();
                let done = u64::from(index) * crate::storage::SECTOR_BYTES as u64;
                let take = total.saturating_sub(done).min(512) as usize;
                crc = crate::gpt::crc32_update(crc, &install_workspace().sector[..take]);
                if u64::from(index) + 1 >= array_sectors {
                    if crc != backup.entries_crc {
                        contain_repair_readback(context);
                        return;
                    }
                    // Repaired and read back: the layout
                    // is primary-valid now, so format
                    // consent is allowed from this boot.
                    if let Some(plan) = context.install_plan.as_mut() {
                        plan.recovered = false;
                    }
                    let slot = if plan.ahci_source {
                        1
                    } else if plan.nvme_source {
                        2
                    } else {
                        0
                    };
                    install_workspace().repair[slot] = None;
                    // Re-arm the session sink: mounted
                    // store slots, or an empty window so
                    // no write is possible until a format
                    // consent arms its own window.
                    if session_backed {
                        if let Some(session) = install_workspace().session.as_mut() {
                            if install_workspace().session_store {
                                let base = install_workspace().store_base_lba;
                                session.arm_write_window(
                                    base,
                                    base + crate::storage::SLOT_COUNT as u64,
                                );
                            } else {
                                session.arm_write_window(0, 0);
                            }
                        }
                    }
                    serial::write_str("[INFO] gpt-repair result=repaired identity=");
                    serial::write_hex_u64(plan.identity);
                    serial::write_str(" entries_sectors=");
                    serial::write_dec_u64(array_sectors);
                    serial::write_str(" readback=ok\r\n");
                    count_flush = false;
                    0
                } else {
                    // Next readback entry sector.
                    if !submit_op(
                        context,
                        session_backed,
                        BlockOp::Read,
                        2 + u64::from(index) + 1,
                        None,
                    ) {
                        context.io = Some(Operation::GptRepair { phase, index, crc });
                        contain_io_failure(context, "gpt-repair-submit", EIO);
                        return;
                    }
                    context.io_tracker.begin(IoClass::StoreWrite, now());
                    context.io = Some(Operation::GptRepair {
                        phase,
                        index: index + 1,
                        crc,
                    });
                    return;
                }
            } else {
                if matches!(phase, REPAIR_FLUSH_ENTRIES | REPAIR_FLUSH_HEADER) {
                    context.store.flushes += 1;
                }
                if matches!(phase, REPAIR_COPY_WRITE | REPAIR_WRITE_HEADER) {
                    context.store.writes += 1;
                }
                // Next step: copy read/write per entry
                // sector, flush, header last, flush,
                // readback header then entries.
                let (next_phase, next_index, op, lba, has_payload) = match phase {
                    REPAIR_COPY_READ => (
                        REPAIR_COPY_WRITE,
                        index,
                        BlockOp::Write,
                        2 + u64::from(index),
                        true,
                    ),
                    REPAIR_COPY_WRITE if u64::from(index) + 1 < array_sectors => (
                        REPAIR_COPY_READ,
                        index + 1,
                        BlockOp::Read,
                        backup.entries_lba + u64::from(index) + 1,
                        false,
                    ),
                    REPAIR_COPY_WRITE => (REPAIR_FLUSH_ENTRIES, index, BlockOp::Flush, 0, false),
                    REPAIR_FLUSH_ENTRIES => {
                        install_workspace().sector =
                            crate::gpt::primary_header_sector(&backup, backup.my_lba + 1)
                                .expect("repair header reconstructs");
                        (REPAIR_WRITE_HEADER, index, BlockOp::Write, 1, true)
                    }
                    REPAIR_WRITE_HEADER => (REPAIR_FLUSH_HEADER, index, BlockOp::Flush, 0, false),
                    REPAIR_FLUSH_HEADER => (REPAIR_READ_HEADER, index, BlockOp::Read, 1, false),
                    REPAIR_READ_HEADER if array_sectors > 0 => {
                        (REPAIR_READ_ENTRIES, 0, BlockOp::Read, 2, false)
                    }
                    _ => fail("gpt-repair-step", u64::from(phase)),
                };
                // Bounds proof at the sink: every write
                // lands on the primary header or entry
                // array sectors only.
                if op == BlockOp::Write && !(1..2 + array_sectors).contains(&lba) {
                    fail("gpt-repair-bounds", lba);
                }
                if !submit_op(
                    context,
                    session_backed,
                    op,
                    lba,
                    has_payload.then(|| &install_workspace().sector),
                ) {
                    context.io = Some(Operation::GptRepair {
                        phase: next_phase,
                        index: next_index,
                        crc,
                    });
                    contain_io_failure(context, "gpt-repair-submit", EIO);
                    return;
                }
                context.io_tracker.begin(
                    if op == BlockOp::Flush {
                        IoClass::StoreFlush
                    } else {
                        IoClass::StoreWrite
                    },
                    now(),
                );
                context.io = Some(Operation::GptRepair {
                    phase: next_phase,
                    index: next_index,
                    crc,
                });
                return;
            }
        }
        Operation::Stopping => {
            context.io_tracker.complete(now());
            serial::write_str("[RT-STORE-FLUSH] seq=");
            serial::write_dec_u64(context.store.record.seq);
            serial::write_str(" boot_count=");
            serial::write_dec_u64(context.store.record.boot_count);
            serial::write_str(" class=power-stop\r\n");
            serial::write_str("[RT-POWER-STOP] step=7 svc=0 name=console pid=");
            serial::write_dec_u64(context.ipc.receiver(CHAN_CONSOLE_OUT));
            serial::write_str(" state=running class=stop-next\r\n");
            0
        }
    };
    if count_flush {
        context.store.flushes += 1;
    }
    context.user_frames[0].rax = outcome;
    let id = context.table.workers() + 1;
    if context.table.complete_io(id).is_err() {
        fail("io-wake", id);
    }
}
