// SPDX-License-Identifier: MIT OR Apache-2.0
//! RES-01 complete resource quotas (ADR-110).
//!
//! Pure, allocation-free host model declared from
//! `process.rs` with `#[path]` (the PERF-10 trackers /
//! STB-02 errors pattern), so the existing
//! `MODEL=src/process.rs` host steps and the
//! timer-lifecycle inclusion cover it with no `ci.yml`
//! change. The guest adapter owns the tick source, the
//! dispatcher and every syscall boundary; this core only
//! decides admission and exact accounting.
//!
//! Every rate quota is a fixed epoch window: the window
//! index is `now / window_ticks` (1 tick = 1 ms at the
//! calibrated LAPIC period), usage resets when the epoch
//! changes, and a request larger than the whole limit is
//! always refused. Fixed windows are deliberately simple
//! and deterministic: the worst case burst is twice the
//! limit across an epoch boundary, which the limits below
//! already absorb. Admission is all-or-nothing: a refused
//! request consumes nothing and changes nothing except
//! its reject counter, so every refusal is transactional
//! at its boundary (FIX-03 spawn rollback is preserved:
//! the child quota is checked before any frame claim).
//!
//! Principals are stable service identities, never pids:
//! supervised services use their `SERVICE_TABLE` id,
//! init and the console service use the reserved critical
//! ids below, and unsupervised children use a slot-keyed
//! id (`SERVICE_UNSUPERVISED_BASE + slot`) so a respawned
//! child inherits at most one short window of usage.
//! `ServiceKey` pairs the id with the supervisor
//! generation (start count): IPC attribution records
//! both, while quota accounting sums over generations,
//! so a restart cannot evade a quota with messages the
//! previous generation left queued.

/// CPU budget window: 256 ticks (~256 ms). A service
/// that exhausts its budget inside the window is not
/// dispatched again until the next epoch; it is never
/// killed for CPU use. Init, the console service and
/// kernel workers are critical and exempt (the operator
/// path must always make progress); every other service
/// and unsupervised child is throttled, including when
/// it is the only runnable entity (the dispatcher idles
/// until the epoch resets, bounded by the window).
pub const CPU_WINDOW_TICKS: u64 = 256;
/// Default CPU budget for unsupervised children, and the
/// ceiling every `ServiceDef::cpu_budget_ticks` stays at
/// or below except netsvc (192: it also runs the whole
/// protocol stack for operator ping/UDP bursts).
pub const CPU_BUDGET_DEFAULT_TICKS: u64 = 128;
#[allow(dead_code)]
pub const CPU_BUDGET_MAX_TICKS: u64 = 192;

/// Storage note quota window (~1 s). Only init may call
/// `store` today (ABI v0.6), so the counters are keyed
/// to the init principal; the model shape is the
/// per-service one a future storage service inherits.
/// Writes are bounded by requests and by note bytes;
/// reads by requests. The power-stop flush is exempt:
/// shutdown must never be quota-refused.
pub const STORAGE_WINDOW_TICKS: u64 = 1024;
pub const STORAGE_WRITE_REQUESTS: u64 = 32;
pub const STORAGE_WRITE_BYTES: u64 = 2048;
pub const STORAGE_READ_REQUESTS: u64 = 128;

/// Network packet quota window (~256 ms), applied per
/// direction to the frame pipe. Operator ping/UDP run
/// inside netsvc, so the netsvc TX/RX quotas are the
/// operator quotas too. The boot ARP self-test runs
/// before first dispatch and is exempt (kernel probe,
/// one frame each way, already exactly accounted).
pub const NET_WINDOW_TICKS: u64 = 256;
pub const NET_PACKETS_PER_WINDOW: u64 = 256;

/// Maximum concurrent unreaped children per parent.
/// Init is the only spawner today (spawn is init-only).
/// The bound equals the current geometry maximum (the
/// 8-entry process table minus init): the demo cap
/// proof spawns exactly 7 concurrent children and the
/// eighth attempt is the guest-visible quota refusal.
/// As a per-parent policy bound it stays 7 if the table
/// ever grows, and the named refusal is the quota,
/// checked before any frame claim, not table exhaustion
/// discovered at commit time.
pub const CHILD_QUOTA_PER_PARENT: u64 = 7;

/// Logging rate quota window (~1 s), beyond the PERF-03
/// level cap. The overall counter lives in the serial
/// layer (every kernel record passes through it); the
/// per-service counter bounds console-service output
/// messages. Error records are never dropped by quota:
/// a failure must reach the console however noisy the
/// window already was.
pub const LOG_WINDOW_TICKS: u64 = 1024;
#[allow(dead_code)]
pub const LOG_RECORDS_PER_WINDOW: u64 = 16384;
pub const LOG_RECORDS_PER_SERVICE: u64 = 4096;

/// Reserved principal ids. Supervised services are
/// 1..=5 (`SERVICE_TABLE`); these never collide.
pub const SERVICE_KERNEL: u64 = 0;
pub const SERVICE_INIT: u64 = 100;
pub const SERVICE_CONSOLE: u64 = 101;
/// Unsupervised children: `BASE + entity slot` (1..=7).
pub const SERVICE_UNSUPERVISED_BASE: u64 = 1000;

/// Stable service identity plus supervisor generation
/// (start count, 1 for the first run, incremented on
/// every restart). Generation 0 means "not supervised"
/// (kernel, init, console, unsupervised children).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceKey {
    pub service: u64,
    pub generation: u64,
}

impl ServiceKey {
    pub const KERNEL: Self = Self::new(SERVICE_KERNEL, 0);
    pub const INIT: Self = Self::new(SERVICE_INIT, 0);
    pub const CONSOLE: Self = Self::new(SERVICE_CONSOLE, 0);

    pub const fn new(service: u64, generation: u64) -> Self {
        Self {
            service,
            generation,
        }
    }

    /// Slot-keyed principal for an unsupervised child.
    pub const fn unsupervised(slot: u64) -> Self {
        Self::new(SERVICE_UNSUPERVISED_BASE + slot, 0)
    }

    /// Critical principals are exempt from CPU throttling
    /// and the per-service log quota: init owns the
    /// operator path and shutdown, the console service
    /// owns operator output, the kernel owns failures.
    pub const fn is_critical(self) -> bool {
        matches!(
            self.service,
            SERVICE_KERNEL | SERVICE_INIT | SERVICE_CONSOLE
        )
    }
}

/// Which quota refused a request; the class string is
/// the `[RT-*-REJECT] class=quota-<name>` suffix and
/// classifies as the STB-02 `resource` domain
/// (reject-request) by prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum QuotaClass {
    Cpu,
    Storage,
    Net,
    Child,
    Log,
}

impl QuotaClass {
    #[allow(dead_code)]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cpu => "quota-cpu",
            Self::Storage => "quota-storage",
            Self::Net => "quota-net",
            Self::Child => "quota-child",
            Self::Log => "quota-log",
        }
    }
}

/// One fixed-epoch-window counter. `window_ticks` and
/// `limit` are passed per call (they are compile-time
/// constants at every site) so the stored state stays
/// four words and the context growth stays registered
/// and small.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowCounter {
    epoch: u64,
    used: u64,
    admitted: u64,
    rejected: u64,
}

impl Default for WindowCounter {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowCounter {
    pub const fn new() -> Self {
        Self {
            // Sentinel: no epoch observed yet, so the
            // first admission always starts a fresh window
            // even at tick 0.
            epoch: u64::MAX,
            used: 0,
            admitted: 0,
            rejected: 0,
        }
    }

    fn epoch_of(now: u64, window_ticks: u64) -> u64 {
        if window_ticks == 0 {
            0
        } else {
            now / window_ticks
        }
    }

    /// Usage in the window containing `now` (0 when the
    /// stored epoch is stale). Never mutates.
    pub fn used_at(&self, now: u64, window_ticks: u64) -> u64 {
        if self.epoch == Self::epoch_of(now, window_ticks) {
            self.used
        } else {
            0
        }
    }

    /// Whether `amount` would be admitted at `now`.
    /// Never mutates, so a multi-counter request (storage
    /// requests + bytes) can peek every counter before
    /// charging any of them.
    pub fn peek(&self, now: u64, window_ticks: u64, limit: u64, amount: u64) -> bool {
        amount <= limit && self.used_at(now, window_ticks) <= limit - amount
    }

    /// Admit `amount` at `now`, all-or-nothing. A refusal
    /// consumes nothing and counts exactly one reject.
    pub fn admit(&mut self, now: u64, window_ticks: u64, limit: u64, amount: u64) -> bool {
        if !self.peek(now, window_ticks, limit, amount) {
            self.rejected += 1;
            return false;
        }
        let epoch = Self::epoch_of(now, window_ticks);
        if self.epoch != epoch {
            self.epoch = epoch;
            self.used = 0;
        }
        self.used += amount;
        self.admitted += amount;
        true
    }

    /// Count one refusal decided by a peek over several
    /// counters (the counter that actually bound).
    pub fn note_reject(&mut self) {
        self.rejected += 1;
    }

    pub fn admitted(&self) -> u64 {
        self.admitted
    }

    pub fn rejected(&self) -> u64 {
        self.rejected
    }
}

/// Per-principal CPU accounting: current epoch, ticks
/// charged inside it, and the lifetime total.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CpuSlot {
    epoch: u64,
    used: u64,
    total: u64,
}

impl CpuSlot {
    const fn new() -> Self {
        Self {
            epoch: u64::MAX,
            used: 0,
            total: 0,
        }
    }
}

/// CPU principal slots: supervised 1..=5, init, console,
/// and unsupervised slots 1..=7 (entity slots). Fixed
/// geometry, no allocation, no eviction policy to audit.
pub const CPU_PRINCIPALS: usize = 16;

fn cpu_slot(service: u64) -> Option<usize> {
    match service {
        1..=5 => Some((service - 1) as usize),
        SERVICE_INIT => Some(5),
        SERVICE_CONSOLE => Some(6),
        _ if (SERVICE_UNSUPERVISED_BASE + 1..=SERVICE_UNSUPERVISED_BASE + 7).contains(&service) => {
            Some(7 + (service - SERVICE_UNSUPERVISED_BASE - 1) as usize)
        }
        _ => None,
    }
}

/// All RES-01 quota state for one boot. Lives in the
/// dispatcher context; the serial layer keeps the
/// overall log counter beside the ring it gates (same
/// window/limit constants, pinned equal by a source
/// audit test).
pub struct QuotaTable {
    cpu: [CpuSlot; CPU_PRINCIPALS],
    cpu_ticks_total: u64,
    cpu_throttled_skips: u64,
    cpu_throttle_idles: u64,
    storage_write_requests: WindowCounter,
    storage_write_bytes: WindowCounter,
    storage_read_requests: WindowCounter,
    net_tx: WindowCounter,
    net_rx: WindowCounter,
    console_log: WindowCounter,
    child_rejects: u64,
}

impl Default for QuotaTable {
    fn default() -> Self {
        Self::new()
    }
}

impl QuotaTable {
    pub const fn new() -> Self {
        Self {
            cpu: [CpuSlot::new(); CPU_PRINCIPALS],
            cpu_ticks_total: 0,
            cpu_throttled_skips: 0,
            cpu_throttle_idles: 0,
            storage_write_requests: WindowCounter::new(),
            storage_write_bytes: WindowCounter::new(),
            storage_read_requests: WindowCounter::new(),
            net_tx: WindowCounter::new(),
            net_rx: WindowCounter::new(),
            console_log: WindowCounter::new(),
            child_rejects: 0,
        }
    }

    // --- CPU budget -----------------------------------

    /// Charge one running tick to `key` at `now`. Called
    /// from the timer path for the interrupted user
    /// entity; kernel workers and idle charge nobody.
    /// Critical principals are still accounted (the total
    /// stays honest) but never throttled.
    pub fn charge_cpu_tick(&mut self, key: ServiceKey, now: u64) {
        self.cpu_ticks_total += 1;
        let Some(slot) = cpu_slot(key.service) else {
            return;
        };
        let epoch = now / CPU_WINDOW_TICKS;
        let cpu = &mut self.cpu[slot];
        if cpu.epoch != epoch {
            cpu.epoch = epoch;
            cpu.used = 0;
        }
        cpu.used += 1;
        cpu.total += 1;
    }

    /// Ticks `key` has consumed in the window at `now`.
    pub fn cpu_used(&self, key: ServiceKey, now: u64) -> u64 {
        let Some(slot) = cpu_slot(key.service) else {
            return 0;
        };
        let cpu = &self.cpu[slot];
        if cpu.epoch == now / CPU_WINDOW_TICKS {
            cpu.used
        } else {
            0
        }
    }

    /// Whether `key` may be dispatched at `now` under a
    /// `budget_ticks` window budget. Exhaustion throttles
    /// (no dispatch until the epoch resets); it never
    /// kills, and critical principals always dispatch.
    pub fn cpu_eligible(&self, key: ServiceKey, now: u64, budget_ticks: u64) -> bool {
        key.is_critical() || self.cpu_used(key, now) < budget_ticks
    }

    /// Record that the dispatcher skipped a throttled
    /// ready entity in favour of an eligible one, or
    /// idled because every ready entity was throttled.
    pub fn note_cpu_throttled_skip(&mut self) {
        self.cpu_throttled_skips += 1;
    }

    pub fn note_cpu_throttle_idle(&mut self) {
        self.cpu_throttle_idles += 1;
    }

    pub fn cpu_ticks_total(&self) -> u64 {
        self.cpu_ticks_total
    }

    pub fn cpu_throttled_skips(&self) -> u64 {
        self.cpu_throttled_skips
    }

    pub fn cpu_throttle_idles(&self) -> u64 {
        self.cpu_throttle_idles
    }

    // --- Storage note quota ---------------------------

    /// Admit one note write of `bytes` at `now`:
    /// request and byte counters are peeked first and
    /// charged together, so a refusal consumes neither.
    pub fn admit_storage_write(&mut self, now: u64, bytes: u64) -> bool {
        let requests_ok =
            self.storage_write_requests
                .peek(now, STORAGE_WINDOW_TICKS, STORAGE_WRITE_REQUESTS, 1);
        let bytes_ok =
            self.storage_write_bytes
                .peek(now, STORAGE_WINDOW_TICKS, STORAGE_WRITE_BYTES, bytes);
        if !requests_ok || !bytes_ok {
            if requests_ok {
                self.storage_write_bytes.note_reject();
            } else {
                self.storage_write_requests.note_reject();
            }
            return false;
        }
        let _ =
            self.storage_write_requests
                .admit(now, STORAGE_WINDOW_TICKS, STORAGE_WRITE_REQUESTS, 1);
        let _ =
            self.storage_write_bytes
                .admit(now, STORAGE_WINDOW_TICKS, STORAGE_WRITE_BYTES, bytes);
        true
    }

    pub fn admit_storage_read(&mut self, now: u64) -> bool {
        self.storage_read_requests
            .admit(now, STORAGE_WINDOW_TICKS, STORAGE_READ_REQUESTS, 1)
    }

    pub fn storage_rejects(&self) -> u64 {
        self.storage_write_requests.rejected()
            + self.storage_write_bytes.rejected()
            + self.storage_read_requests.rejected()
    }

    // --- Network packet quota -------------------------

    pub fn admit_net_tx(&mut self, now: u64) -> bool {
        self.net_tx
            .admit(now, NET_WINDOW_TICKS, NET_PACKETS_PER_WINDOW, 1)
    }

    pub fn admit_net_rx(&mut self, now: u64) -> bool {
        self.net_rx
            .admit(now, NET_WINDOW_TICKS, NET_PACKETS_PER_WINDOW, 1)
    }

    pub fn net_tx_rejects(&self) -> u64 {
        self.net_tx.rejected()
    }

    pub fn net_rx_drops(&self) -> u64 {
        self.net_rx.rejected()
    }

    // --- Child quota ----------------------------------

    /// Whether a parent with `unreaped_children` live or
    /// zombie children may spawn one more. Checked before
    /// the pending spawn is recorded and before any frame
    /// claim, so a refusal is transactional by
    /// construction (FIX-03).
    pub const fn child_admissible(unreaped_children: u64) -> bool {
        unreaped_children < CHILD_QUOTA_PER_PARENT
    }

    pub fn note_child_reject(&mut self) {
        self.child_rejects += 1;
    }

    pub fn child_rejects(&self) -> u64 {
        self.child_rejects
    }

    // --- Per-service log quota ------------------------

    /// Admit one console-service output message at `now`.
    /// The console is critical for CPU, but its output
    /// rate is still bounded so a flooding writer cannot
    /// turn the operator console into an unbounded sink;
    /// the limit is far above any operator reply rate.
    pub fn admit_console_log(&mut self, now: u64) -> bool {
        self.console_log
            .admit(now, LOG_WINDOW_TICKS, LOG_RECORDS_PER_SERVICE, 1)
    }

    pub fn console_log_drops(&self) -> u64 {
        self.console_log.rejected()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_counter_epoch_reset_and_all_or_nothing() {
        let mut counter = WindowCounter::new();
        // Tick 0 is a real epoch, not the sentinel.
        assert!(counter.admit(0, 256, 4, 4));
        assert!(!counter.admit(0, 256, 4, 1));
        assert_eq!(counter.used_at(255, 256), 4);
        // Refusal consumed nothing; next epoch is fresh.
        assert_eq!(counter.used_at(256, 256), 0);
        assert!(counter.admit(256, 256, 4, 1));
        assert_eq!(counter.admitted(), 5);
        assert_eq!(counter.rejected(), 1);
        // A request larger than the limit never admits,
        // even into an empty window, and peek is pure.
        assert!(!counter.peek(512, 256, 4, 5));
        assert_eq!(counter.used_at(512, 256), 0);
        assert!(!counter.admit(512, 256, 4, 5));
        assert_eq!(counter.rejected(), 2);
    }

    #[test]
    fn cpu_budget_throttles_until_window_reset_never_kills() {
        let mut quotas = QuotaTable::new();
        let netsvc = ServiceKey::new(4, 1);
        for tick in 0..192 {
            quotas.charge_cpu_tick(netsvc, tick);
        }
        assert_eq!(quotas.cpu_used(netsvc, 200), 192);
        assert!(!quotas.cpu_eligible(netsvc, 200, 192));
        assert!(!quotas.cpu_eligible(netsvc, 255, 192));
        // Next epoch: eligible again, usage reset, total kept.
        assert!(quotas.cpu_eligible(netsvc, 256, 192));
        assert_eq!(quotas.cpu_used(netsvc, 256), 0);
        assert_eq!(quotas.cpu_ticks_total(), 192);
        // One tick under budget stays eligible.
        let oksvc = ServiceKey::new(2, 1);
        for tick in 0..127 {
            quotas.charge_cpu_tick(oksvc, tick);
        }
        assert!(quotas.cpu_eligible(oksvc, 200, CPU_BUDGET_DEFAULT_TICKS));
        quotas.charge_cpu_tick(oksvc, 200);
        assert!(!quotas.cpu_eligible(oksvc, 200, CPU_BUDGET_DEFAULT_TICKS));
        // Cross-service isolation: oksvc exhaustion does
        // not throttle a fresh service.
        assert!(quotas.cpu_eligible(ServiceKey::new(5, 1), 200, 128));
        // Throttle accounting: skips and throttle-idles
        // count exactly once per dispatcher decision.
        quotas.note_cpu_throttled_skip();
        quotas.note_cpu_throttled_skip();
        quotas.note_cpu_throttle_idle();
        assert_eq!(quotas.cpu_throttled_skips(), 2);
        assert_eq!(quotas.cpu_throttle_idles(), 1);
    }

    #[test]
    fn cpu_critical_principals_accounted_but_never_throttled() {
        let mut quotas = QuotaTable::new();
        for tick in 0..CPU_WINDOW_TICKS {
            quotas.charge_cpu_tick(ServiceKey::INIT, tick);
            quotas.charge_cpu_tick(ServiceKey::CONSOLE, tick);
        }
        assert_eq!(quotas.cpu_used(ServiceKey::INIT, 10), 256);
        assert!(quotas.cpu_eligible(ServiceKey::INIT, 10, 0));
        assert!(quotas.cpu_eligible(ServiceKey::CONSOLE, 10, 0));
        assert!(quotas.cpu_eligible(ServiceKey::KERNEL, 10, 0));
        assert_eq!(quotas.cpu_ticks_total(), 512);
    }

    #[test]
    fn cpu_generation_does_not_reset_budget() {
        // A restart inside one window inherits the window
        // usage: generation is attribution, not a fresh
        // budget (the IPC rule, applied to CPU).
        let mut quotas = QuotaTable::new();
        for tick in 0..128 {
            quotas.charge_cpu_tick(ServiceKey::new(4, 1), tick);
        }
        assert!(!quotas.cpu_eligible(ServiceKey::new(4, 2), 200, 128));
        quotas.charge_cpu_tick(ServiceKey::new(4, 2), 256);
        assert_eq!(quotas.cpu_used(ServiceKey::new(4, 2), 256), 1);
    }

    #[test]
    fn storage_write_request_and_byte_quotas_are_atomic() {
        let mut quotas = QuotaTable::new();
        // Byte quota binds first: 32 x 64 B notes.
        for index in 0..32 {
            assert!(quotas.admit_storage_write(index, 64));
        }
        assert!(!quotas.admit_storage_write(100, 1));
        assert_eq!(quotas.storage_rejects(), 1);
        // Next window admits again.
        assert!(quotas.admit_storage_write(STORAGE_WINDOW_TICKS, 64));
        // Request quota binds with small notes, and a
        // refused write consumes no byte budget either:
        // after 32 one-byte writes the byte counter still
        // has room, proven by the reject landing on the
        // request counter only.
        let mut quotas = QuotaTable::new();
        for index in 0..STORAGE_WRITE_REQUESTS {
            assert!(quotas.admit_storage_write(index, 1));
        }
        assert!(!quotas.admit_storage_write(100, 1));
        assert_eq!(quotas.storage_rejects(), 1);
        // Reads have their own counter and window.
        for index in 0..STORAGE_READ_REQUESTS {
            assert!(quotas.admit_storage_read(index));
        }
        assert!(!quotas.admit_storage_read(200));
        assert_eq!(quotas.storage_rejects(), 2);
        assert!(quotas.admit_storage_read(STORAGE_WINDOW_TICKS));
    }

    #[test]
    fn net_packet_quota_per_direction() {
        let mut quotas = QuotaTable::new();
        for index in 0..NET_PACKETS_PER_WINDOW {
            assert!(quotas.admit_net_tx(index % NET_WINDOW_TICKS));
        }
        assert!(!quotas.admit_net_tx(10));
        assert_eq!(quotas.net_tx_rejects(), 1);
        // RX is a separate direction budget.
        assert!(quotas.admit_net_rx(10));
        assert_eq!(quotas.net_rx_drops(), 0);
        // Window reset re-admits TX.
        assert!(quotas.admit_net_tx(NET_WINDOW_TICKS));
    }

    #[test]
    fn net_rx_quota_reach_exceed_and_recover() {
        // TEST-03: RX gets the same three-phase boundary
        // proof as TX (reach the limit exactly, the next
        // packet in the window is dropped and counted,
        // the next window admits again); the directions
        // never share a budget.
        let mut quotas = QuotaTable::new();
        for index in 0..NET_PACKETS_PER_WINDOW {
            assert!(quotas.admit_net_rx(index % NET_WINDOW_TICKS));
        }
        assert!(!quotas.admit_net_rx(NET_WINDOW_TICKS - 1));
        assert_eq!(quotas.net_rx_drops(), 1);
        // TX is untouched by RX exhaustion.
        assert!(quotas.admit_net_tx(10));
        assert_eq!(quotas.net_tx_rejects(), 0);
        // Next epoch re-admits RX; the drop count is
        // lifetime accounting and does not reset.
        assert!(quotas.admit_net_rx(NET_WINDOW_TICKS));
        assert_eq!(quotas.net_rx_drops(), 1);
    }

    #[test]
    fn child_quota_recovers_after_reap() {
        // TEST-03: the child quota is concurrency, not a
        // rate window, so its recovery phase is a reap:
        // at the bound spawning is refused, and as soon
        // as one child is reaped the parent may spawn
        // again, with no tick needing to pass.
        let mut unreaped = CHILD_QUOTA_PER_PARENT - 1;
        assert!(QuotaTable::child_admissible(unreaped));
        unreaped += 1;
        assert_eq!(unreaped, CHILD_QUOTA_PER_PARENT);
        assert!(!QuotaTable::child_admissible(unreaped));
        let mut quotas = QuotaTable::new();
        quotas.note_child_reject();
        assert_eq!(quotas.child_rejects(), 1);
        unreaped -= 1;
        assert!(QuotaTable::child_admissible(unreaped));
    }

    #[test]
    fn overall_log_record_window_boundary() {
        // TEST-03: the overall log counter itself lives
        // in the serial layer as atomics (Error records
        // exempt there); its window/limit constants are
        // mirrored from here and pinned equal by the
        // source audit. This pins the window arithmetic
        // at the log limit: exactly
        // LOG_RECORDS_PER_WINDOW admissions in one
        // window, the next refused, the next window
        // fresh.
        let mut counter = WindowCounter::new();
        for index in 0..LOG_RECORDS_PER_WINDOW {
            assert!(counter.admit(
                index % LOG_WINDOW_TICKS,
                LOG_WINDOW_TICKS,
                LOG_RECORDS_PER_WINDOW,
                1
            ));
        }
        assert!(!counter.admit(
            LOG_WINDOW_TICKS - 1,
            LOG_WINDOW_TICKS,
            LOG_RECORDS_PER_WINDOW,
            1
        ));
        assert_eq!(counter.rejected(), 1);
        assert!(counter.admit(
            LOG_WINDOW_TICKS,
            LOG_WINDOW_TICKS,
            LOG_RECORDS_PER_WINDOW,
            1
        ));
        assert_eq!(counter.admitted(), LOG_RECORDS_PER_WINDOW + 1);
    }

    #[test]
    fn child_quota_bound_is_below_table_capacity() {
        assert!(QuotaTable::child_admissible(0));
        assert!(QuotaTable::child_admissible(CHILD_QUOTA_PER_PARENT - 1));
        assert!(!QuotaTable::child_admissible(CHILD_QUOTA_PER_PARENT));
        assert!(!QuotaTable::child_admissible(CHILD_QUOTA_PER_PARENT + 1));
        let mut quotas = QuotaTable::new();
        quotas.note_child_reject();
        assert_eq!(quotas.child_rejects(), 1);
    }

    #[test]
    fn console_log_quota_drops_beyond_limit() {
        let mut quotas = QuotaTable::new();
        for index in 0..LOG_RECORDS_PER_SERVICE {
            assert!(quotas.admit_console_log(index % LOG_WINDOW_TICKS));
        }
        assert!(!quotas.admit_console_log(10));
        assert_eq!(quotas.console_log_drops(), 1);
        assert!(quotas.admit_console_log(LOG_WINDOW_TICKS));
    }

    #[test]
    fn quota_class_strings_classify_as_resource() {
        for class in [
            QuotaClass::Cpu,
            QuotaClass::Storage,
            QuotaClass::Net,
            QuotaClass::Child,
            QuotaClass::Log,
        ] {
            assert!(class.as_str().starts_with("quota-"));
        }
        assert!(ServiceKey::INIT.is_critical());
        assert!(ServiceKey::CONSOLE.is_critical());
        assert!(!ServiceKey::new(4, 1).is_critical());
        assert!(!ServiceKey::unsupervised(3).is_critical());
    }
}
