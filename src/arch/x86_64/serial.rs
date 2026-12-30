// SPDX-License-Identifier: MIT OR Apache-2.0
//! Minimal 16550-compatible COM1 serial output for QEMU's serial console.
//!
//! PERF-03 (ADR-101): leveled logging over a bounded ring
//! buffer. Every emitted byte is enqueued in a fixed
//! 4 KiB ring; the polled port write happens only in
//! `drain()`, which the dispatcher calls at the top of
//! its loop (outside entity execution), on ring-full,
//! after an Error record, and before terminal records.
//! Records are classified by their bracketed prefix:
//! Error/Warn/Info reach the console in every scenario,
//! Debug/Trace only in validation and isolated profiles
//! (`zyros_operational` caps at Info). Suppressed records
//! are counted, never silently lost from accounting.
//!
//! RES-01 (ADR-110): beyond the level cap, a logging
//! rate quota bounds bracketed non-Error records per
//! tick window; excess records are dropped and counted
//! (`log_quota_drops`), never silently. Error records
//! are never quota-dropped. The window tick is fed by
//! the dispatcher/timer path (`note_tick`) so this
//! layer needs no tick-source dependency in profiles
//! where the runtime is absent; before the first tick
//! the generous first window covers boot records.

use core::arch::asm;
use core::cell::UnsafeCell;
mod uart;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
pub(crate) use uart::Fault;
use uart::Uart;

/// PERF-01 (ADR-100): bytes admitted to the COM1 ring this boot.
/// This measures log volume even if the transmitter goes offline.
/// The trace-volume baseline; counting is one relaxed
/// increment per emitted byte. PERF-03: suppressed
/// Debug/Trace bytes are not counted here; they are in
/// `suppressed_bytes`.
static BYTES_WRITTEN: AtomicU64 = AtomicU64::new(0);

pub fn bytes_written() -> u64 {
    BYTES_WRITTEN.load(Ordering::Relaxed)
}

/// Logging severity. A record is emitted when its level
/// is at or below the scenario cap (`MAX_LEVEL`).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Level {
    Error = 0,
    Warn = 1,
    Info = 2,
    Debug = 3,
    Trace = 4,
}

/// Scenario log cap, resolved once in build.rs terms:
/// operational (production/diagnostic) keeps Info and
/// above; validation and isolated test profiles keep
/// full Debug/Trace detail.
pub const MAX_LEVEL: Level = if cfg!(zyros_operational) {
    Level::Info
} else {
    Level::Trace
};

/// Classify a bracketed record prefix (without brackets).
/// Per-message runtime records are Trace, boot-phase
/// diagnostics Debug, lifecycle/operator records Info,
/// failures Error. Unknown prefixes default to Debug so
/// new diagnostics never leak into production by default.
fn classify(prefix: &[u8]) -> Level {
    match prefix {
        b"FAIL" | b"PANIC" | b"EXCEPTION" | b"NO-GO" | b"BLOCKER" => Level::Error,
        b"WARN" => Level::Warn,
        b"INFO" | b"BOOT" | b"GATE-GO" | b"READINESS" => Level::Info,
        // Stack telemetry is a boot contract: the stack
        // checker requires post_allocator_pre_transition
        // and final_runtime_ready in every profile, so it
        // must survive the operational Info cap.
        b"STACK" | b"STACK-CHECKPOINT" => Level::Info,
        // Per-message / per-frame / per-zone repetition.
        b"RT-IPC-SEND"
        | b"RT-IPC-RECV"
        | b"RT-NET-FRAME"
        | b"RT-CONSOLE-OUT"
        | b"RT-INIT-WRITE"
        | b"RT-WAKE"
        | b"BUDDY-ZONE-PLAN"
        | b"BUDDY-COMMITTED-ZONE" => Level::Trace,
        _ if prefix.ends_with(b"-FAIL") => Level::Error,
        _ if prefix.starts_with(b"RT-") => Level::Info,
        _ => Level::Debug,
    }
}

/// Bounded log ring. Single-BSP serialized access only;
/// head/tail are monotonic counters, index is modulo
/// capacity. Flush-on-full preserves order. Once COM1 fails, drain
/// consumes remaining bytes without attempting further port access.
pub const LOG_RING_BYTES: usize = 4096;

struct LogRing(UnsafeCell<[u8; LOG_RING_BYTES]>);
// SAFETY: single BSP; writers are serialized by the boot
// path / dispatcher (IF clear), IRQ paths only append
// terminal records. Head/tail atomics order the bytes.
unsafe impl Sync for LogRing {}

static LOG_RING: LogRing = LogRing(UnsafeCell::new([0; LOG_RING_BYTES]));
static RING_HEAD: AtomicUsize = AtomicUsize::new(0);
static RING_TAIL: AtomicUsize = AtomicUsize::new(0);
static RING_DRAINS: AtomicU64 = AtomicU64::new(0);

/// Record-gating state: true while inside a suppressed
/// record (until its newline), and line-start tracking
/// so only a record-initial prefix classifies.
static SUPPRESSING: AtomicBool = AtomicBool::new(false);
static AT_LINE_START: AtomicBool = AtomicBool::new(true);
static CURRENT_LEVEL: AtomicUsize = AtomicUsize::new(Level::Info as usize);
static SUPPRESSED_RECORDS: AtomicU64 = AtomicU64::new(0);
static SUPPRESSED_BYTES: AtomicU64 = AtomicU64::new(0);

/// RES-01 (ADR-110) overall log quota. These constants
/// mirror `crate::process::quotas::{LOG_WINDOW_TICKS,
/// LOG_RECORDS_PER_WINDOW}`; the process model is not
/// compiled in every profile this layer serves, so the
/// values are duplicated here and pinned equal by a
/// source-audit test.
pub const LOG_WINDOW_TICKS: u64 = 1024;
pub const LOG_RECORDS_PER_WINDOW: u64 = 16384;
static LOG_TICK: AtomicU64 = AtomicU64::new(0);
static LOG_EPOCH: AtomicU64 = AtomicU64::new(u64::MAX);
static LOG_USED: AtomicU64 = AtomicU64::new(0);
static LOG_QUOTA_DROPS: AtomicU64 = AtomicU64::new(0);
static QUOTA_SUPPRESSING: AtomicBool = AtomicBool::new(false);

/// Feed the quota window tick (dispatcher loop and
/// timer path). Monotone in every caller.
pub fn note_tick(now: u64) {
    LOG_TICK.store(now, Ordering::Relaxed);
}

/// Records dropped by the RES-01 log quota this boot.
pub fn log_quota_drops() -> u64 {
    LOG_QUOTA_DROPS.load(Ordering::Relaxed)
}

/// Admit one non-Error record into the current window.
/// Single-BSP serialized writers only (the ring
/// discipline); Error records never call this.
fn admit_log_record() -> bool {
    let epoch = LOG_TICK.load(Ordering::Relaxed) / LOG_WINDOW_TICKS;
    if LOG_EPOCH.load(Ordering::Relaxed) != epoch {
        LOG_EPOCH.store(epoch, Ordering::Relaxed);
        LOG_USED.store(0, Ordering::Relaxed);
    }
    if LOG_USED.load(Ordering::Relaxed) >= LOG_RECORDS_PER_WINDOW {
        LOG_QUOTA_DROPS.fetch_add(1, Ordering::Relaxed);
        return false;
    }
    LOG_USED.fetch_add(1, Ordering::Relaxed);
    true
}

pub fn suppressed_records() -> u64 {
    SUPPRESSED_RECORDS.load(Ordering::Relaxed)
}

pub fn suppressed_bytes() -> u64 {
    SUPPRESSED_BYTES.load(Ordering::Relaxed)
}

pub fn ring_drains() -> u64 {
    RING_DRAINS.load(Ordering::Relaxed)
}

const COM1: u16 = 0x3F8;
const INTERRUPT_ENABLE: u16 = COM1 + 1;
const LINE_CONTROL: u16 = COM1 + 3;
const FIFO_CONTROL: u16 = COM1 + 2;
const MODEM_CONTROL: u16 = COM1 + 4;
const LINE_STATUS: u16 = COM1 + 5;

static UART: Uart = Uart::new();

/// Read the boot-latched result without probing hardware again.
pub(crate) fn fault() -> Option<Fault> {
    UART.fault()
}

fn line_status() -> u8 {
    // SAFETY: read the legacy COM1 line status register on the BSP.
    unsafe { read_port(LINE_STATUS) }
}

fn ready(result: Result<bool, Fault>) -> bool {
    // Report directly, never through the ring we may be draining.
    match result {
        Ok(value) => return value,
        Err(Fault::FloatingBus) => super::debugcon::write_str("[WARN] COM1_UNAVAILABLE\r\n"),
        Err(Fault::TxTimeout) => super::debugcon::write_str("[WARN] COM1_TX_TIMEOUT\r\n"),
    }
    false
}

pub fn initialize() -> bool {
    // Do not program a floating port or wait forever for firmware TX.
    if !ready(UART.wait_tx(line_status)) {
        return false;
    }
    unsafe {
        write_port(INTERRUPT_ENABLE, 0x00);
        write_port(LINE_CONTROL, 0x80); // Enable divisor latch.
        write_port(COM1, 0x03); // Divisor low: 38400 baud.
        write_port(INTERRUPT_ENABLE, 0x00);
        write_port(LINE_CONTROL, 0x03); // 8 data bits, no parity, one stop bit.
        write_port(FIFO_CONTROL, 0xC7);
        write_port(MODEM_CONTROL, 0x0B);
    }
    ready(UART.wait_tx(line_status))
}

/// Poll once. A floating bus sets every bit, including data-ready.
pub fn data_ready() -> bool {
    ready(UART.data_ready(line_status))
}

pub fn read_byte_nonblocking() -> Option<u8> {
    // SAFETY: read COM1 data only after an online data-ready status.
    data_ready().then(|| unsafe { read_port(COM1) })
}

/// Drain the log ring to COM1. Called outside the
/// scheduler hot path: dispatcher loop top, ring-full,
/// Error-record completion, panic and terminal records.
#[inline(never)]
pub fn drain() {
    let head = RING_HEAD.load(Ordering::Relaxed);
    let mut tail = RING_TAIL.load(Ordering::Relaxed);
    if tail == head {
        return;
    }
    RING_DRAINS.fetch_add(1, Ordering::Relaxed);
    while tail != head {
        // SAFETY: single-BSP ring; tail < head <= tail +
        // capacity by the flush-on-full enqueue invariant.
        let byte = unsafe { (*LOG_RING.0.get())[tail % LOG_RING_BYTES] };
        port_write_byte(byte);
        tail += 1;
        RING_TAIL.store(tail, Ordering::Relaxed);
    }
}

fn enqueue(byte: u8) {
    let head = RING_HEAD.load(Ordering::Relaxed);
    let tail = RING_TAIL.load(Ordering::Relaxed);
    if head - tail >= LOG_RING_BYTES {
        drain();
    }
    let head = RING_HEAD.load(Ordering::Relaxed);
    // SAFETY: see LogRing note; slot is free after the
    // flush-on-full check above.
    unsafe { (*LOG_RING.0.get())[head % LOG_RING_BYTES] = byte };
    RING_HEAD.store(head + 1, Ordering::Relaxed);
    BYTES_WRITTEN.fetch_add(1, Ordering::Relaxed);
}

/// Emit one byte through level gating. Record-initial
/// bracketed prefixes classify the whole record; the
/// fragments that follow (numbers, fields, newline)
/// inherit the decision.
fn emit_byte(byte: u8, record_start: Option<Level>) {
    if let Some(level) = record_start {
        CURRENT_LEVEL.store(level as usize, Ordering::Relaxed);
        // RES-01: the rate quota applies only to records
        // that pass the level cap, and never to Error.
        let level_suppress = level > MAX_LEVEL;
        let quota_suppress = !level_suppress && level != Level::Error && !admit_log_record();
        SUPPRESSING.store(level_suppress || quota_suppress, Ordering::Relaxed);
        QUOTA_SUPPRESSING.store(quota_suppress, Ordering::Relaxed);
        if level_suppress {
            SUPPRESSED_RECORDS.fetch_add(1, Ordering::Relaxed);
        }
    }
    if SUPPRESSING.load(Ordering::Relaxed) {
        // Quota-dropped bytes are accounted by the drop
        // counter, not the level-suppression byte count.
        if !QUOTA_SUPPRESSING.load(Ordering::Relaxed) {
            SUPPRESSED_BYTES.fetch_add(1, Ordering::Relaxed);
        }
    } else {
        enqueue(byte);
    }
    if byte == b'\n' {
        QUOTA_SUPPRESSING.store(false, Ordering::Relaxed);
        let was_suppressing = SUPPRESSING.swap(false, Ordering::Relaxed);
        AT_LINE_START.store(true, Ordering::Relaxed);
        // Failures must reach the console even if the
        // dispatcher never runs again.
        if !was_suppressing && CURRENT_LEVEL.load(Ordering::Relaxed) == Level::Error as usize {
            drain();
        }
    } else if byte != b'\r' {
        AT_LINE_START.store(false, Ordering::Relaxed);
    }
}

/// Detect a record-initial `[PREFIX]` (optionally after
/// a leading CRLF) at the start of a fragment written at
/// line start. Returns the record level, if any.
fn record_level(bytes: &[u8]) -> Option<Level> {
    if !AT_LINE_START.load(Ordering::Relaxed) {
        return None;
    }
    let mut rest = bytes;
    while rest.first() == Some(&b'\r') || rest.first() == Some(&b'\n') {
        rest = &rest[1..];
    }
    if rest.first() != Some(&b'[') {
        return None;
    }
    let end = rest.iter().position(|&b| b == b']')?;
    Some(classify(&rest[1..end]))
}

#[inline(never)]
fn write_fragment(bytes: &[u8]) {
    let level = record_level(bytes);
    // A leading CRLF belongs to the previous line: emit
    // it before the record decision, or its newline
    // would reset suppression before the record body.
    let lead = if level.is_some() {
        bytes
            .iter()
            .take_while(|&&b| b == b'\r' || b == b'\n')
            .count()
    } else {
        0
    };
    for (index, byte) in bytes.iter().enumerate() {
        emit_byte(*byte, if index == lead { level } else { None });
    }
}

/// Write raw bytes (console service output path). Goes
/// through the same ring so console text and log records
/// keep their relative order; console output is never
/// level-suppressed outside a suppressed record.
#[inline(never)]
pub fn write_bytes(bytes: &[u8]) {
    // No prefix classification: operator/console text
    // must never be suppressed as a log record. An
    // in-progress suppressed record still gates its
    // fragments through SUPPRESSING in emit_byte.
    write_raw(bytes);
}

/// Single out-of-line frame for unclassified fragments,
/// so deep callers pay one serial frame, not a chain
/// (bootstrap-stack headroom contract, PERF-03).
#[inline(never)]
fn write_raw(bytes: &[u8]) {
    for byte in bytes {
        emit_byte(*byte, None);
    }
}

#[inline(never)]
pub fn write_str(message: &str) {
    write_fragment(message.as_bytes());
}

/// Write a 64-bit value as a fixed-width hexadecimal number.
#[inline(never)]
pub fn write_hex_u64(value: u64) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    write_str("0x");

    let mut buffer = [0u8; 16];
    for (index, shift) in (0..64).step_by(4).rev().enumerate() {
        buffer[index] = HEX[((value >> shift) & 0x0f) as usize];
    }
    write_raw(&buffer);
}

/// Write a 64-bit unsigned integer in decimal without allocation.
#[inline(never)]
pub fn write_dec_u64(mut value: u64) {
    let mut buffer = [0u8; 20];
    let mut cursor = buffer.len();

    loop {
        cursor -= 1;
        buffer[cursor] = b'0' + (value % 10) as u8;
        value /= 10;

        if value == 0 {
            break;
        }
    }

    write_raw(&buffer[cursor..]);
}

fn port_write_byte(byte: u8) {
    if ready(UART.wait_tx(line_status)) {
        // SAFETY: the online transmitter reported an empty holding register.
        unsafe { write_port(COM1, byte) };
    }
}

unsafe fn write_port(port: u16, value: u8) {
    asm!(
        "out dx, al",
        in("dx") port,
        in("al") value,
        options(nomem, nostack, preserves_flags)
    );
}

unsafe fn read_port(port: u16) -> u8 {
    let value: u8;
    asm!(
        "in al, dx",
        in("dx") port,
        out("al") value,
        options(nomem, nostack, preserves_flags)
    );
    value
}

#[cfg(test)]
mod tests {
    use super::{classify, Level};

    #[test]
    fn classification() {
        assert_eq!(classify(b"FAIL"), Level::Error);
        assert_eq!(classify(b"RT-FAIL"), Level::Error);
        assert_eq!(classify(b"SCHEDPOL-FAIL"), Level::Error);
        assert_eq!(classify(b"PANIC"), Level::Error);
        assert_eq!(classify(b"WARN"), Level::Warn);
        assert_eq!(classify(b"INFO"), Level::Info);
        assert_eq!(classify(b"BOOT"), Level::Info);
        assert_eq!(classify(b"RT-RESULT"), Level::Info);
        assert_eq!(classify(b"RT-SVC-START"), Level::Info);
        assert_eq!(classify(b"RT-OP-CMD"), Level::Info);
        assert_eq!(classify(b"DEBUG"), Level::Debug);
        assert_eq!(classify(b"MEM"), Level::Debug);
        assert_eq!(classify(b"UNKNOWN-NEW"), Level::Debug);
        assert_eq!(classify(b"RT-IPC-SEND"), Level::Trace);
        assert_eq!(classify(b"RT-NET-FRAME"), Level::Trace);
        assert_eq!(classify(b"STACK"), Level::Info);
        assert_eq!(classify(b"STACK-CHECKPOINT"), Level::Info);
        assert!(Level::Error < Level::Warn);
        assert!(Level::Info < Level::Debug);
        assert!(Level::Debug < Level::Trace);
    }
}
