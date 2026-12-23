// SPDX-License-Identifier: MIT OR Apache-2.0
//! CR3-02 scheduler-under-candidate transition model (ADR-079).
//!
//! Pure, allocation-free state machine for the isolated
//! `cr3-scheduler` profile: audit the 21-blocker readiness mask,
//! extend the detached candidate root with the APIC alias, the
//! candidate-only worker-stack window and its guard pages, switch
//! to the candidate with IF clear and the timer masked, arm the
//! periodic tick under the candidate, run the KS-01b script plus
//! one sacrificial guard victim, kill the victim on its authorized
//! guard fault, close and tear down under the candidate, switch
//! back, remove every candidate addition, and reclaim the
//! candidate frames. Every transition is exactly-once; any illegal
//! transition or accounting mismatch moves the model to
//! `Retained`, which is terminal. The guest adapter owns all
//! hardware access; this core only decides legality and accounting
//! so it is host-testable without pointers.
//!
//! The guest half of this module also carries the one-shot
//! candidate-context cell: the orchestrator installs erased
//! pointers to its candidate page table and active-root inspector
//! immediately before the APIC transaction runs the scheduler
//! engine, and clears and verifies the cell immediately after.
//! The pointers are valid for exactly that window (single BSP,
//! IF clear at install and clear, orchestrator frame alive), and
//! the engine consumes the cell exactly once.

/// Readiness blocker bit for `RollbackMechanismNotVerified`
/// (blocker 19). Before the candidate switch the mask must equal
/// exactly this bit: the production NO-GO stays in force and is
/// not weakened by this profile.
pub const EXPECTED_BLOCKER_MASK: u32 = 1 << 19;
/// Number of named readiness blockers audited in-boot.
pub const BLOCKER_COUNT: u32 = 21;
/// Candidate-only worker-stack window base. Two-mebibyte aligned,
/// disjoint from the APIC window (`0xffff_fe00_0000_0000`) and the
/// HHDM; preflight proves it unmapped in both roots.
pub const STACK_WINDOW_BASE: u64 = 0xffff_fe02_0000_0000;
/// Per-worker slot stride: one guard page below each 16 KiB stack.
pub const SLOT_STRIDE: u64 = 20 * 1024;
/// Stack slots: the four script workers plus the victim.
pub const STACK_SLOTS: u64 = 5;
/// Guard pages: one below each slot plus one trailing guard.
pub const GUARD_PAGES: u64 = STACK_SLOTS + 1;
/// Stack pages mapped candidate-only (four per slot).
pub const STACK_PAGES: u64 = STACK_SLOTS * 4;
/// APIC pages mirrored into the candidate (local APIC page only).
pub const APIC_PAGES: u64 = 1;
/// Total candidate mapping additions.
pub const MAPPING_ADDITIONS: u64 = STACK_PAGES + APIC_PAGES;
/// Sacrificial victim worker id (script workers are 1..=4).
pub const VICTIM_ID: u32 = 5;
/// Authorized guard kills: exactly one.
pub const GUARD_KILLS: u64 = 1;

/// Guard-page base for a 1-based worker id in the stack window.
pub const fn guard_base(id: u32) -> u64 {
    STACK_WINDOW_BASE + (id as u64 - 1) * SLOT_STRIDE
}

/// Stack base (first mapped page above the guard) for a worker id.
pub const fn stack_base(id: u32) -> u64 {
    guard_base(id) + 4096
}

/// Stack top (one past the last mapped page) for a worker id.
pub const fn stack_top(id: u32) -> u64 {
    stack_base(id) + 16 * 1024
}

/// Trailing guard base after the last slot.
pub const fn trailing_guard_base() -> u64 {
    STACK_WINDOW_BASE + STACK_SLOTS * SLOT_STRIDE
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cr3gState {
    Idle,
    Audited,
    Mapped,
    Active,
    Armed,
    Killed,
    Closed,
    Returned,
    Unmapped,
    Reclaimed,
    Retained,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cr3gError {
    IllegalTransition,
    BlockerMask,
    Accounting,
    FaultAuthorization,
}

impl Cr3gError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::IllegalTransition => "state",
            Self::BlockerMask => "blocker-mask",
            Self::Accounting => "accounting",
            Self::FaultAuthorization => "fault-auth",
        }
    }
}

/// Exact accounting the replay checker recomputes from the records.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cr3gAccounting {
    pub mappings_added: u64,
    pub guards_added: u64,
    pub switches_to_candidate: u64,
    pub arms: u64,
    pub guard_kills: u64,
    pub closes: u64,
    pub switches_back: u64,
    pub mappings_removed: u64,
    pub guards_removed: u64,
    pub candidate_frames_reclaimed: u64,
}

pub struct Cr3gModel {
    state: Cr3gState,
    accounting: Cr3gAccounting,
}

impl Default for Cr3gModel {
    fn default() -> Self {
        Self::new()
    }
}

impl Cr3gModel {
    pub const fn new() -> Self {
        Self {
            state: Cr3gState::Idle,
            accounting: Cr3gAccounting {
                mappings_added: 0,
                guards_added: 0,
                switches_to_candidate: 0,
                arms: 0,
                guard_kills: 0,
                closes: 0,
                switches_back: 0,
                mappings_removed: 0,
                guards_removed: 0,
                candidate_frames_reclaimed: 0,
            },
        }
    }

    pub const fn state(&self) -> Cr3gState {
        self.state
    }

    pub const fn accounting(&self) -> Cr3gAccounting {
        self.accounting
    }

    fn retain(&mut self, error: Cr3gError) -> Cr3gError {
        self.state = Cr3gState::Retained;
        error
    }

    fn step(&mut self, from: Cr3gState, to: Cr3gState) -> Result<(), Cr3gError> {
        if self.state != from {
            return Err(self.retain(Cr3gError::IllegalTransition));
        }
        self.state = to;
        Ok(())
    }

    /// Audit gate: mask must be exactly the production NO-GO blocker.
    pub fn audit(&mut self, blocker_mask: u32) -> Result<(), Cr3gError> {
        if self.state != Cr3gState::Idle {
            return Err(self.retain(Cr3gError::IllegalTransition));
        }
        if blocker_mask != EXPECTED_BLOCKER_MASK {
            return Err(self.retain(Cr3gError::BlockerMask));
        }
        self.state = Cr3gState::Audited;
        Ok(())
    }

    /// Candidate extension: exactly the APIC page, the stack pages
    /// and the guard reservations were added to the detached root.
    pub fn mapped(&mut self, mappings_added: u64, guards_added: u64) -> Result<(), Cr3gError> {
        self.step(Cr3gState::Audited, Cr3gState::Mapped)?;
        if mappings_added != MAPPING_ADDITIONS || guards_added != GUARD_PAGES {
            return Err(self.retain(Cr3gError::Accounting));
        }
        self.accounting.mappings_added = mappings_added;
        self.accounting.guards_added = guards_added;
        Ok(())
    }

    /// Switch to the candidate root (IF clear, timer masked).
    pub fn activate(&mut self) -> Result<(), Cr3gError> {
        self.step(Cr3gState::Mapped, Cr3gState::Active)?;
        self.accounting.switches_to_candidate += 1;
        Ok(())
    }

    /// Arm the periodic timer under the candidate root.
    pub fn arm(&mut self) -> Result<(), Cr3gError> {
        self.step(Cr3gState::Active, Cr3gState::Armed)?;
        self.accounting.arms += 1;
        Ok(())
    }

    /// The one authorized guard kill. Exactly once, only while armed.
    pub fn kill(&mut self) -> Result<(), Cr3gError> {
        self.step(Cr3gState::Armed, Cr3gState::Killed)?;
        self.accounting.guard_kills += 1;
        Ok(())
    }

    /// Controlled timer stop and engine teardown under the candidate.
    pub fn close(&mut self) -> Result<(), Cr3gError> {
        self.step(Cr3gState::Killed, Cr3gState::Closed)?;
        self.accounting.closes += 1;
        Ok(())
    }

    /// Switch back to the boot root (IF clear, timer masked).
    pub fn returned(&mut self) -> Result<(), Cr3gError> {
        self.step(Cr3gState::Closed, Cr3gState::Returned)?;
        self.accounting.switches_back += 1;
        Ok(())
    }

    /// Every candidate addition removed under the boot root, with
    /// the used-table-frame count restored to its pre-addition value.
    pub fn unmapped(
        &mut self,
        mappings_removed: u64,
        guards_removed: u64,
        used_restored: bool,
    ) -> Result<(), Cr3gError> {
        self.step(Cr3gState::Returned, Cr3gState::Unmapped)?;
        if mappings_removed != MAPPING_ADDITIONS || guards_removed != GUARD_PAGES || !used_restored
        {
            return Err(self.retain(Cr3gError::Accounting));
        }
        self.accounting.mappings_removed = mappings_removed;
        self.accounting.guards_removed = guards_removed;
        Ok(())
    }

    /// Candidate frames zeroed and returned, exact capacity equality.
    pub fn reclaim(&mut self, returned: u64, zeroed: u64, capacity: u64) -> Result<(), Cr3gError> {
        self.step(Cr3gState::Unmapped, Cr3gState::Reclaimed)?;
        if capacity == 0 || returned != capacity || zeroed != capacity {
            return Err(self.retain(Cr3gError::Accounting));
        }
        self.accounting.candidate_frames_reclaimed = returned;
        Ok(())
    }
}

/// Guest-only one-shot candidate-context cell. See the module doc
/// for the lifetime contract.
#[cfg(not(test))]
pub mod context {
    use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

    const IDLE: u32 = 0;
    const INSTALLED: u32 = 1;
    const CONSUMED: u32 = 2;
    const CLEARED: u32 = 3;

    static STATE: AtomicU32 = AtomicU32::new(IDLE);
    static CANDIDATE_TABLE: AtomicU64 = AtomicU64::new(0);
    static INSPECTOR: AtomicU64 = AtomicU64::new(0);
    static OLD_CR3: AtomicU64 = AtomicU64::new(0);
    static CANDIDATE_CR3: AtomicU64 = AtomicU64::new(0);
    static BLOCKER_MASK: AtomicU64 = AtomicU64::new(0);
    static HHDM_OFFSET: AtomicU64 = AtomicU64::new(0);

    /// Erased candidate context consumed by the scheduler engine.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Context {
        pub candidate_table: u64,
        pub inspector: u64,
        pub old_cr3: u64,
        pub candidate_cr3: u64,
        pub blocker_mask: u32,
        pub hhdm_offset: u64,
    }

    /// Install the context. Exactly once, from the orchestrator,
    /// immediately before the APIC transaction runs the engine.
    pub fn install(context: Context) -> bool {
        if context.candidate_table == 0
            || context.inspector == 0
            || context.candidate_cr3 == 0
            || context.old_cr3 == context.candidate_cr3
        {
            return false;
        }
        CANDIDATE_TABLE.store(context.candidate_table, Ordering::SeqCst);
        INSPECTOR.store(context.inspector, Ordering::SeqCst);
        OLD_CR3.store(context.old_cr3, Ordering::SeqCst);
        CANDIDATE_CR3.store(context.candidate_cr3, Ordering::SeqCst);
        BLOCKER_MASK.store(u64::from(context.blocker_mask), Ordering::SeqCst);
        HHDM_OFFSET.store(context.hhdm_offset, Ordering::SeqCst);
        STATE
            .compare_exchange(IDLE, INSTALLED, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }

    /// Consume the context. Exactly once, from the engine, before
    /// any candidate extension.
    pub fn take() -> Option<Context> {
        if STATE
            .compare_exchange(INSTALLED, CONSUMED, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return None;
        }
        Some(Context {
            candidate_table: CANDIDATE_TABLE.load(Ordering::SeqCst),
            inspector: INSPECTOR.load(Ordering::SeqCst),
            old_cr3: OLD_CR3.load(Ordering::SeqCst),
            candidate_cr3: CANDIDATE_CR3.load(Ordering::SeqCst),
            blocker_mask: BLOCKER_MASK.load(Ordering::SeqCst) as u32,
            hhdm_offset: HHDM_OFFSET.load(Ordering::SeqCst),
        })
    }

    /// Clear and verify the cell after the transaction returns.
    /// Succeeds only from the consumed state, exactly once.
    pub fn clear_verify() -> bool {
        if STATE
            .compare_exchange(CONSUMED, CLEARED, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return false;
        }
        CANDIDATE_TABLE.store(0, Ordering::SeqCst);
        INSPECTOR.store(0, Ordering::SeqCst);
        OLD_CR3.store(0, Ordering::SeqCst);
        CANDIDATE_CR3.store(0, Ordering::SeqCst);
        BLOCKER_MASK.store(0, Ordering::SeqCst);
        HHDM_OFFSET.store(0, Ordering::SeqCst);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_geometry_is_exact() {
        assert_eq!(STACK_WINDOW_BASE % (2 * 1024 * 1024), 0);
        assert_eq!(guard_base(1), STACK_WINDOW_BASE);
        assert_eq!(stack_base(1), STACK_WINDOW_BASE + 4096);
        assert_eq!(stack_top(1), guard_base(2));
        assert_eq!(stack_top(VICTIM_ID), trailing_guard_base());
        assert_eq!(GUARD_PAGES, 6);
        assert_eq!(STACK_PAGES, 20);
        assert_eq!(MAPPING_ADDITIONS, 21);
        // Disjoint from the APIC window page.
        assert!(STACK_WINDOW_BASE > 0xffff_fe00_0000_0000 + 4096);
    }

    #[test]
    fn happy_path_accounting_closes() {
        let mut model = Cr3gModel::new();
        model.audit(EXPECTED_BLOCKER_MASK).unwrap();
        model.mapped(MAPPING_ADDITIONS, GUARD_PAGES).unwrap();
        model.activate().unwrap();
        model.arm().unwrap();
        model.kill().unwrap();
        model.close().unwrap();
        model.returned().unwrap();
        model
            .unmapped(MAPPING_ADDITIONS, GUARD_PAGES, true)
            .unwrap();
        model.reclaim(512, 512, 512).unwrap();
        assert_eq!(model.state(), Cr3gState::Reclaimed);
        let accounting = model.accounting();
        assert_eq!(accounting.switches_to_candidate, 1);
        assert_eq!(accounting.switches_back, 1);
        assert_eq!(accounting.guard_kills, GUARD_KILLS);
        assert_eq!(accounting.candidate_frames_reclaimed, 512);
    }

    #[test]
    fn wrong_mask_retains() {
        let mut model = Cr3gModel::new();
        assert_eq!(model.audit(0), Err(Cr3gError::BlockerMask));
        assert_eq!(model.state(), Cr3gState::Retained);
        assert_eq!(
            model.mapped(MAPPING_ADDITIONS, GUARD_PAGES),
            Err(Cr3gError::IllegalTransition)
        );
    }

    #[test]
    fn kill_is_exactly_once_and_only_while_armed() {
        let mut model = Cr3gModel::new();
        assert_eq!(model.kill(), Err(Cr3gError::IllegalTransition));
        assert_eq!(model.state(), Cr3gState::Retained);

        let mut model = Cr3gModel::new();
        model.audit(EXPECTED_BLOCKER_MASK).unwrap();
        model.mapped(MAPPING_ADDITIONS, GUARD_PAGES).unwrap();
        model.activate().unwrap();
        model.arm().unwrap();
        model.kill().unwrap();
        assert_eq!(model.kill(), Err(Cr3gError::IllegalTransition));
        assert_eq!(model.accounting().guard_kills, 1);
    }

    #[test]
    fn addition_and_removal_counts_are_exact() {
        let mut model = Cr3gModel::new();
        model.audit(EXPECTED_BLOCKER_MASK).unwrap();
        assert_eq!(
            model.mapped(MAPPING_ADDITIONS - 1, GUARD_PAGES),
            Err(Cr3gError::Accounting)
        );

        let mut model = Cr3gModel::new();
        model.audit(EXPECTED_BLOCKER_MASK).unwrap();
        model.mapped(MAPPING_ADDITIONS, GUARD_PAGES).unwrap();
        model.activate().unwrap();
        model.arm().unwrap();
        model.kill().unwrap();
        model.close().unwrap();
        model.returned().unwrap();
        assert_eq!(
            model.unmapped(MAPPING_ADDITIONS, GUARD_PAGES, false),
            Err(Cr3gError::Accounting)
        );
        assert_eq!(model.state(), Cr3gState::Retained);
    }

    #[test]
    fn reclaim_requires_exact_capacity_equality() {
        let mut model = Cr3gModel::new();
        model.audit(EXPECTED_BLOCKER_MASK).unwrap();
        model.mapped(MAPPING_ADDITIONS, GUARD_PAGES).unwrap();
        model.activate().unwrap();
        model.arm().unwrap();
        model.kill().unwrap();
        model.close().unwrap();
        model.returned().unwrap();
        model
            .unmapped(MAPPING_ADDITIONS, GUARD_PAGES, true)
            .unwrap();
        assert_eq!(model.reclaim(511, 512, 512), Err(Cr3gError::Accounting));
        assert_eq!(model.state(), Cr3gState::Retained);
    }
}
