// SPDX-License-Identifier: MIT OR Apache-2.0
//! CR3-01 sustained candidate-root transition model (ADR-078).
//!
//! Pure, allocation-free state machine for the isolated `cr3-sustained`
//! profile: audit the 21-blocker readiness mask, switch to the candidate
//! root, run the deterministic workload, recover exactly one authorized
//! guard `#PF`, switch back, and reclaim the candidate frames. Every
//! transition is exactly-once; any illegal transition or accounting
//! mismatch moves the model to `Retained`, which is terminal. The guest
//! adapter owns all hardware access; this core only decides legality and
//! accounting so it is host-testable without pointers.

/// Readiness blocker bit for `RollbackMechanismNotVerified` (blocker 19).
/// Before the sustained switch the mask must equal exactly this bit: the
/// production NO-GO stays in force and is not weakened by this profile.
pub const EXPECTED_BLOCKER_MASK: u32 = 1 << 19;
/// Number of named readiness blockers audited in-boot.
pub const BLOCKER_COUNT: u32 = 21;
/// Dedicated Buddy zone frames backing the workload arena.
pub const ZONE_FRAMES: u64 = 32;
/// Heap arena frames claimed from the Buddy zone under the candidate.
pub const ARENA_FRAMES: u64 = 16;
/// Scripted heap blocks allocated and freed under the candidate.
pub const HEAP_BLOCKS: u64 = 64;
/// Scripted Buddy claim/return pairs under the candidate.
pub const BUDDY_PAIRS: u64 = 8;
/// Authorized guard faults: exactly one.
pub const GUARD_FAULTS: u64 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cr3sState {
    Idle,
    Audited,
    CandidateActive,
    FaultRecovered,
    Returned,
    Reclaimed,
    Retained,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cr3sError {
    IllegalTransition,
    BlockerMask,
    Accounting,
    FaultAuthorization,
}

impl Cr3sError {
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
pub struct Cr3sAccounting {
    pub switches_to_candidate: u64,
    pub switches_back: u64,
    pub heap_allocations: u64,
    pub heap_frees: u64,
    pub buddy_claims: u64,
    pub buddy_returns: u64,
    pub guard_faults: u64,
    pub candidate_frames_reclaimed: u64,
}

pub struct Cr3sModel {
    state: Cr3sState,
    accounting: Cr3sAccounting,
}

impl Default for Cr3sModel {
    fn default() -> Self {
        Self::new()
    }
}

impl Cr3sModel {
    pub const fn new() -> Self {
        Self {
            state: Cr3sState::Idle,
            accounting: Cr3sAccounting {
                switches_to_candidate: 0,
                switches_back: 0,
                heap_allocations: 0,
                heap_frees: 0,
                buddy_claims: 0,
                buddy_returns: 0,
                guard_faults: 0,
                candidate_frames_reclaimed: 0,
            },
        }
    }

    pub const fn state(&self) -> Cr3sState {
        self.state
    }

    pub const fn accounting(&self) -> Cr3sAccounting {
        self.accounting
    }

    fn retain(&mut self, error: Cr3sError) -> Cr3sError {
        self.state = Cr3sState::Retained;
        error
    }

    /// Audit gate: mask must be exactly the production NO-GO blocker.
    pub fn audit(&mut self, blocker_mask: u32) -> Result<(), Cr3sError> {
        if self.state != Cr3sState::Idle {
            return Err(self.retain(Cr3sError::IllegalTransition));
        }
        if blocker_mask != EXPECTED_BLOCKER_MASK {
            return Err(self.retain(Cr3sError::BlockerMask));
        }
        self.state = Cr3sState::Audited;
        Ok(())
    }

    pub fn switch_to_candidate(&mut self) -> Result<(), Cr3sError> {
        if self.state != Cr3sState::Audited {
            return Err(self.retain(Cr3sError::IllegalTransition));
        }
        self.accounting.switches_to_candidate += 1;
        self.state = Cr3sState::CandidateActive;
        Ok(())
    }

    /// Record completed workload accounting under the candidate root.
    /// Called once, after heap/Buddy work and before the guard fault.
    pub fn record_workload(
        &mut self,
        heap_allocations: u64,
        heap_frees: u64,
        buddy_claims: u64,
        buddy_returns: u64,
    ) -> Result<(), Cr3sError> {
        if self.state != Cr3sState::CandidateActive {
            return Err(self.retain(Cr3sError::IllegalTransition));
        }
        if heap_allocations != HEAP_BLOCKS
            || heap_frees != HEAP_BLOCKS
            || buddy_claims != BUDDY_PAIRS
            || buddy_returns != BUDDY_PAIRS
        {
            return Err(self.retain(Cr3sError::Accounting));
        }
        self.accounting.heap_allocations = heap_allocations;
        self.accounting.heap_frees = heap_frees;
        self.accounting.buddy_claims = buddy_claims;
        self.accounting.buddy_returns = buddy_returns;
        Ok(())
    }

    /// The one authorized guard fault: exact vector/CR2/error/RIP match
    /// is decided by the guest adapter; the model enforces exactly-once.
    pub fn guard_fault_recovered(&mut self, authorized: bool) -> Result<(), Cr3sError> {
        if self.state != Cr3sState::CandidateActive {
            return Err(self.retain(Cr3sError::IllegalTransition));
        }
        if !authorized || self.accounting.guard_faults != 0 {
            return Err(self.retain(Cr3sError::FaultAuthorization));
        }
        self.accounting.guard_faults += 1;
        self.state = Cr3sState::FaultRecovered;
        Ok(())
    }

    pub fn switch_back(&mut self) -> Result<(), Cr3sError> {
        if self.state != Cr3sState::FaultRecovered {
            return Err(self.retain(Cr3sError::IllegalTransition));
        }
        self.accounting.switches_back += 1;
        self.state = Cr3sState::Returned;
        Ok(())
    }

    /// Candidate frames reclaimed after return; count must equal the
    /// candidate table capacity recorded before the switch.
    pub fn reclaim(&mut self, frames: u64, capacity: u64) -> Result<(), Cr3sError> {
        if self.state != Cr3sState::Returned {
            return Err(self.retain(Cr3sError::IllegalTransition));
        }
        if frames == 0 || frames != capacity {
            return Err(self.retain(Cr3sError::Accounting));
        }
        self.accounting.candidate_frames_reclaimed = frames;
        self.state = Cr3sState::Reclaimed;
        Ok(())
    }

    /// Final identity check recomputed by the replay checker.
    pub fn verify_complete(&self, capacity: u64) -> bool {
        self.state == Cr3sState::Reclaimed
            && self.accounting.switches_to_candidate == 1
            && self.accounting.switches_back == 1
            && self.accounting.heap_allocations == HEAP_BLOCKS
            && self.accounting.heap_frees == HEAP_BLOCKS
            && self.accounting.buddy_claims == BUDDY_PAIRS
            && self.accounting.buddy_returns == BUDDY_PAIRS
            && self.accounting.guard_faults == GUARD_FAULTS
            && self.accounting.candidate_frames_reclaimed == capacity
            && capacity != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn happy() -> Cr3sModel {
        let mut model = Cr3sModel::new();
        model.audit(EXPECTED_BLOCKER_MASK).unwrap();
        model.switch_to_candidate().unwrap();
        model
            .record_workload(HEAP_BLOCKS, HEAP_BLOCKS, BUDDY_PAIRS, BUDDY_PAIRS)
            .unwrap();
        model.guard_fault_recovered(true).unwrap();
        model.switch_back().unwrap();
        model.reclaim(512, 512).unwrap();
        model
    }

    #[test]
    fn happy_path_completes() {
        assert!(happy().verify_complete(512));
    }

    #[test]
    fn blocker_mask_must_be_exactly_no_go_bit() {
        for mask in [
            0,
            EXPECTED_BLOCKER_MASK | 1,
            EXPECTED_BLOCKER_MASK & !1 << 19,
        ] {
            let mut model = Cr3sModel::new();
            assert_eq!(model.audit(mask), Err(Cr3sError::BlockerMask));
            assert_eq!(model.state(), Cr3sState::Retained);
        }
    }

    #[test]
    fn switch_before_audit_retained() {
        let mut model = Cr3sModel::new();
        assert_eq!(
            model.switch_to_candidate(),
            Err(Cr3sError::IllegalTransition)
        );
        assert_eq!(model.state(), Cr3sState::Retained);
    }

    #[test]
    fn double_switch_retained() {
        let mut model = Cr3sModel::new();
        model.audit(EXPECTED_BLOCKER_MASK).unwrap();
        model.switch_to_candidate().unwrap();
        assert!(model.switch_to_candidate().is_err());
        assert_eq!(model.state(), Cr3sState::Retained);
    }

    #[test]
    fn workload_accounting_exact() {
        let mut model = Cr3sModel::new();
        model.audit(EXPECTED_BLOCKER_MASK).unwrap();
        model.switch_to_candidate().unwrap();
        assert_eq!(
            model.record_workload(HEAP_BLOCKS - 1, HEAP_BLOCKS, BUDDY_PAIRS, BUDDY_PAIRS),
            Err(Cr3sError::Accounting)
        );
    }

    #[test]
    fn unauthorized_fault_retained() {
        let mut model = Cr3sModel::new();
        model.audit(EXPECTED_BLOCKER_MASK).unwrap();
        model.switch_to_candidate().unwrap();
        assert_eq!(
            model.guard_fault_recovered(false),
            Err(Cr3sError::FaultAuthorization)
        );
        assert_eq!(model.state(), Cr3sState::Retained);
    }

    #[test]
    fn second_fault_retained() {
        let mut model = Cr3sModel::new();
        model.audit(EXPECTED_BLOCKER_MASK).unwrap();
        model.switch_to_candidate().unwrap();
        model.guard_fault_recovered(true).unwrap();
        assert!(model.guard_fault_recovered(true).is_err());
    }

    #[test]
    fn switch_back_before_fault_retained() {
        let mut model = Cr3sModel::new();
        model.audit(EXPECTED_BLOCKER_MASK).unwrap();
        model.switch_to_candidate().unwrap();
        assert!(model.switch_back().is_err());
    }

    #[test]
    fn reclaim_must_equal_capacity() {
        let mut model = Cr3sModel::new();
        model.audit(EXPECTED_BLOCKER_MASK).unwrap();
        model.switch_to_candidate().unwrap();
        model
            .record_workload(HEAP_BLOCKS, HEAP_BLOCKS, BUDDY_PAIRS, BUDDY_PAIRS)
            .unwrap();
        model.guard_fault_recovered(true).unwrap();
        model.switch_back().unwrap();
        assert_eq!(model.reclaim(511, 512), Err(Cr3sError::Accounting));
    }

    #[test]
    fn retained_is_terminal() {
        let mut model = Cr3sModel::new();
        let _ = model.audit(0);
        assert!(model.audit(EXPECTED_BLOCKER_MASK).is_err());
        assert!(!model.verify_complete(512));
    }
}
