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
use super::*;
use crate::runtime::IoClass;
use crate::storage::{encode_record, BlockOp, Record};

fn now() -> u64 {
    exceptions::userpreempt::tick_cell()
}

/// Deadline check, run on every dispatcher pass (from
/// `service`, and again from the operational progress
/// watchdog as a backstop). On expiry: count the
/// timeout, emit `[RT-IO-TIMEOUT]` with the class, age,
/// deadline and last-success tick, then fail classed.
/// Checked before polling completion: a request that
/// only completes after its deadline has still missed
/// the bound it was given.
pub(super) fn check_overdue(context: &mut UnifiedContext) {
    let Some((class, age, deadline)) = context.io_tracker.overdue(now()) else {
        return;
    };
    let seq = match context.io.as_ref() {
        Some(Operation::Writing(record) | Operation::Flushing(record)) => record.seq,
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
    serial::write_str(" retained=1\r\n");
    fail(class.timeout_class(), seq);
}

pub(super) enum Operation {
    Writing(Record),
    Flushing(Record),
    Stopping,
}

pub(super) fn start(
    context: &mut UnifiedContext,
    id: u64,
    frame: UserFrame,
    record: Option<Record>,
) {
    if id != context.table.workers() + 1 || context.io.is_some() {
        fail("io-owner", id);
    }
    let op = if let Some(record) = record {
        if !submit(
            &mut context.store_dev,
            &mut context.store_queue,
            BlockOp::Write,
            context.store.next_slot as u64,
            Some(&encode_record(&record)),
        ) {
            fail("store-submit", record.seq);
        }
        context.io_tracker.begin(IoClass::StoreWrite, now());
        Operation::Writing(record)
    } else {
        flush(context);
        context.io_tracker.begin(IoClass::StoreStopFlush, now());
        Operation::Stopping
    };
    context.user_frames[0] = frame;
    context.io = Some(op);
    if context.table.block_io(id).is_err() {
        fail("io-block", id);
    }
}
fn flush(context: &mut UnifiedContext) {
    if !submit(
        &mut context.store_dev,
        &mut context.store_queue,
        BlockOp::Flush,
        0,
        None,
    ) {
        fail("store-flush", context.store.record.seq);
    }
}
/// At most one completion per turn. The per-class I/O
/// deadline (checked first, every pass) bounds stalled
/// hardware; the progress watchdog is only a backstop.
pub(super) fn service(context: &mut UnifiedContext) {
    if context.io.is_none() {
        return;
    }
    check_overdue(context);
    match poll(&mut context.store_dev, &mut context.store_queue, None) {
        Ok(false) => return,
        Err(()) => {
            // A failed flush leaves persistence uncertain. Do not advance
            // last-good, acknowledge the write or recycle the DMA owner.
            let (class, seq) = match context.io.as_ref().expect("pending I/O") {
                Operation::Writing(record) => ("store-write-failed", record.seq),
                Operation::Flushing(record) => ("store-flush-uncertain", record.seq),
                Operation::Stopping => ("store-stop-flush-failed", context.store.record.seq),
            };
            fail(class, seq)
        }
        Ok(true) => {}
    }
    let outcome = match context.io.take().expect("pending I/O") {
        Operation::Writing(record) => {
            context.io_tracker.complete(now());
            flush(context);
            context.io_tracker.begin(IoClass::StoreFlush, now());
            context.io = Some(Operation::Flushing(record));
            return;
        }
        Operation::Flushing(record) => {
            context.io_tracker.complete(now());
            context
                .phase
                .mark(crate::runtime::Phase::StoreWriteComplete, now());
            context.store.commit_append(record);
            context.store.writes += 1;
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
    context.store.flushes += 1;
    context.user_frames[0].rax = outcome;
    let id = context.table.workers() + 1;
    if context.table.complete_io(id).is_err() {
        fail("io-wake", id);
    }
}
