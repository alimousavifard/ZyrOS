// SPDX-License-Identifier: MIT OR Apache-2.0
//! Single outstanding init request, serviced by the dispatcher with IF clear.
use super::*;
use crate::storage::{encode_record, BlockOp, Record};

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
        Operation::Writing(record)
    } else {
        flush(context);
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
/// At most one completion per turn. The runtime watchdog bounds stalled hardware.
pub(super) fn service(context: &mut UnifiedContext) {
    if context.io.is_none() {
        return;
    }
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
            flush(context);
            context.io = Some(Operation::Flushing(record));
            return;
        }
        Operation::Flushing(record) => {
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
