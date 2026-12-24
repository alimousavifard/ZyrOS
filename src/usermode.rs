// SPDX-License-Identifier: MIT OR Apache-2.0
//! UM-01 ring-3 entry/exit model (ADR-080).
//!
//! Pure, allocation-free state machine for the isolated `user-mode`
//! profile: audit the 21-blocker readiness mask, extend the candidate
//! root with exactly six user leaves plus one guard, switch to the
//! candidate, enter an embedded CPL3 blob twice (clean compute + exit
//! via the DPL3 `int 0x80` gate, then a kernel-page probe killed by an
//! authorized `#PF`), switch back, remove the additions, and reclaim.
//! Every transition is exactly-once; any illegal transition or
//! authorization mismatch moves the model to `Retained`, which is
//! terminal. The guest adapter owns all hardware access; this core only
//! decides legality and accounting so it is host-testable without
//! pointers. This is a mechanism proof, not the syscall ABI (UM-02).

/// Readiness blocker bit for `RollbackMechanismNotVerified` (blocker 19).
pub const EXPECTED_BLOCKER_MASK: u32 = 1 << 19;
/// Number of named readiness blockers audited in-boot.
pub const BLOCKER_COUNT: u32 = 21;
/// User window base (lower half, canonical under 4- and 5-level paging).
pub const WINDOW_BASE: u64 = 0x0000_0000_0040_0000;
/// Blob code page VA (RX, U/S).
pub const CODE_VA: u64 = WINDOW_BASE;
/// Blob data page VA (RW, NX, U/S).
pub const DATA_VA: u64 = WINDOW_BASE + 0x1000;
/// Non-present guard page VA below the user stack.
pub const GUARD_VA: u64 = WINDOW_BASE + 0x2000;
/// User stack base VA (4 pages, RW, NX, U/S).
pub const STACK_BASE: u64 = WINDOW_BASE + 0x3000;
/// User stack size in bytes.
pub const STACK_BYTES: u64 = 16 * 1024;
/// User stack top VA (initial user RSP).
pub const STACK_TOP: u64 = STACK_BASE + STACK_BYTES;
/// User leaves installed in the candidate: code, data, 4 stack pages.
pub const USER_LEAVES: u64 = 6;
/// Guard leaves installed in the candidate window.
pub const GUARD_LEAVES: u64 = 1;
/// Allocator frames claimed for the window (code, data, 4 stack).
pub const WINDOW_FRAMES: u64 = 6;
/// Data-page magic written by the kernel and verified by the blob.
pub const DATA_MAGIC: u64 = 0x5a59_524f_5553_4552;
/// Blob compute result: sum 1..=1000.
pub const EXPECTED_SUM: u64 = 500_500;
/// Stack pattern the blob writes and reads back through its stack.
pub const STACK_PATTERN: u64 = 0xa5c3_3c5a_1234_5678;
/// Exit gate vector (DPL3 interrupt gate, mechanism proof only).
pub const EXIT_VECTOR: u64 = 0x80;
/// Exit number carried in RAX (the only number in UM-01).
pub const EXIT_NUMBER: u64 = 0;
/// Page-fault vector for the isolation probe kill.
pub const FAULT_VECTOR: u64 = 14;
/// Probe fault error code: present page, read, user mode.
pub const PROBE_ERROR: u64 = 0x05;
/// User code descriptor encoding (P=1, DPL=3, exec/read, L=1, G=1).
pub const USER_CODE_DESCRIPTOR: u64 = 0x00af_fa00_0000_ffff;
/// User data descriptor encoding (P=1, DPL=3, read/write, D/B=1, G=1).
pub const USER_DATA_DESCRIPTOR: u64 = 0x00cf_f200_0000_ffff;
/// Sanitized user RFLAGS: reserved bit 1 only (IF=0, DF=0, IOPL=0).
pub const USER_RFLAGS: u64 = 0x2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UmodeState {
    Idle,
    Audited,
    Extended,
    CandidateActive,
    PhaseAArmed,
    Exited,
    PhaseBArmed,
    Killed,
    Returned,
    Reclaimed,
    Retained,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UmodeError {
    IllegalTransition,
    BlockerMask,
    Accounting,
    Authorization,
}

impl UmodeError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::IllegalTransition => "state",
            Self::BlockerMask => "blocker-mask",
            Self::Accounting => "accounting",
            Self::Authorization => "auth",
        }
    }
}

/// Hardware frame evidence presented to the authorization predicates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameEvidence {
    pub vector: u64,
    pub error_code: u64,
    pub rip: u64,
    pub cs: u64,
    pub ss: u64,
    pub user_rsp: u64,
    pub rflags: u64,
    pub rax: u64,
    pub rdi: u64,
    pub cr2: u64,
    pub observed_cr3: u64,
    pub frame_ptr: u64,
}

/// Armed expectations the guest installs before each entry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Expectations {
    pub candidate_cr3: u64,
    pub user_cs: u64,
    pub user_ss: u64,
    pub exit_rip: u64,
    pub probe_rip: u64,
    pub probe_va: u64,
    pub entry_stack_base: u64,
    pub entry_stack_top: u64,
}

/// Exact accounting the replay checker recomputes from the records.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UmodeAccounting {
    pub entries: u64,
    pub exits: u64,
    pub kills: u64,
    pub faults: u64,
    pub frames_claimed: u64,
    pub frames_returned: u64,
    pub candidate_frames_reclaimed: u64,
}

pub struct UmodeModel {
    state: UmodeState,
    accounting: UmodeAccounting,
}

impl Default for UmodeModel {
    fn default() -> Self {
        Self::new()
    }
}

impl UmodeModel {
    pub const fn new() -> Self {
        Self {
            state: UmodeState::Idle,
            accounting: UmodeAccounting {
                entries: 0,
                exits: 0,
                kills: 0,
                faults: 0,
                frames_claimed: 0,
                frames_returned: 0,
                candidate_frames_reclaimed: 0,
            },
        }
    }

    pub const fn state(&self) -> UmodeState {
        self.state
    }

    pub const fn accounting(&self) -> UmodeAccounting {
        self.accounting
    }

    fn transition(&mut self, from: UmodeState, to: UmodeState) -> Result<(), UmodeError> {
        if self.state != from {
            self.state = UmodeState::Retained;
            return Err(UmodeError::IllegalTransition);
        }
        self.state = to;
        Ok(())
    }

    /// Baseline audit: mask exactly the production NO-GO blocker and
    /// no user leaf exists in the candidate yet.
    pub fn audit(&mut self, blocker_mask: u32, user_leaves: u64) -> Result<(), UmodeError> {
        if blocker_mask != EXPECTED_BLOCKER_MASK || user_leaves != 0 {
            self.state = UmodeState::Retained;
            return Err(UmodeError::BlockerMask);
        }
        self.transition(UmodeState::Idle, UmodeState::Audited)
    }

    /// Candidate extended by exactly the window additions.
    pub fn extend(
        &mut self,
        mappings_delta: u64,
        guards_delta: u64,
        user_leaves: u64,
        frames_claimed: u64,
    ) -> Result<(), UmodeError> {
        if mappings_delta != USER_LEAVES
            || guards_delta != GUARD_LEAVES
            || user_leaves != USER_LEAVES
            || frames_claimed != WINDOW_FRAMES
        {
            self.state = UmodeState::Retained;
            return Err(UmodeError::Accounting);
        }
        self.accounting.frames_claimed = frames_claimed;
        self.transition(UmodeState::Audited, UmodeState::Extended)
    }

    pub fn switch_to_candidate(&mut self) -> Result<(), UmodeError> {
        self.transition(UmodeState::Extended, UmodeState::CandidateActive)
    }

    pub fn arm_phase_a(&mut self) -> Result<(), UmodeError> {
        self.accounting.entries += 1;
        self.transition(UmodeState::CandidateActive, UmodeState::PhaseAArmed)
    }

    /// Authorize the phase-A exit exactly once. Every field must
    /// match; IF must be clear in the saved RFLAGS.
    pub fn authorize_exit(
        &mut self,
        frame: &FrameEvidence,
        expect: &Expectations,
    ) -> Result<(), UmodeError> {
        let ok = self.state == UmodeState::PhaseAArmed
            && frame.vector == EXIT_VECTOR
            && frame.error_code == 0
            && frame.rip == expect.exit_rip
            && frame.cs == expect.user_cs
            && frame.cs & 0x3 == 0x3
            && frame.ss == expect.user_ss
            && frame.user_rsp > STACK_BASE
            && frame.user_rsp <= STACK_TOP
            && frame.rflags & (1 << 9) == 0
            && frame.rax == EXIT_NUMBER
            && frame.rdi == EXPECTED_SUM
            && frame.observed_cr3 == expect.candidate_cr3
            && frame.frame_ptr >= expect.entry_stack_base
            && frame.frame_ptr < expect.entry_stack_top;
        if !ok {
            self.state = UmodeState::Retained;
            return Err(UmodeError::Authorization);
        }
        self.accounting.exits += 1;
        self.state = UmodeState::Exited;
        Ok(())
    }

    pub fn arm_phase_b(&mut self) -> Result<(), UmodeError> {
        self.accounting.entries += 1;
        self.transition(UmodeState::Exited, UmodeState::PhaseBArmed)
    }

    /// Authorize the phase-B isolation-probe kill exactly once. The
    /// faulting context is never resumed.
    pub fn authorize_kill(
        &mut self,
        frame: &FrameEvidence,
        expect: &Expectations,
    ) -> Result<(), UmodeError> {
        let ok = self.state == UmodeState::PhaseBArmed
            && frame.vector == FAULT_VECTOR
            && frame.error_code == PROBE_ERROR
            && frame.rip == expect.probe_rip
            && frame.cs == expect.user_cs
            && frame.cs & 0x3 == 0x3
            && frame.ss == expect.user_ss
            && frame.user_rsp > STACK_BASE
            && frame.user_rsp <= STACK_TOP
            && frame.rflags & (1 << 9) == 0
            && frame.cr2 == expect.probe_va
            && frame.observed_cr3 == expect.candidate_cr3
            && frame.frame_ptr >= expect.entry_stack_base
            && frame.frame_ptr < expect.entry_stack_top;
        if !ok {
            self.state = UmodeState::Retained;
            return Err(UmodeError::Authorization);
        }
        self.accounting.kills += 1;
        self.accounting.faults += 1;
        self.state = UmodeState::Killed;
        Ok(())
    }

    /// Switch back with additions removed and frames returned exactly.
    pub fn switch_back(
        &mut self,
        mappings_delta: u64,
        guards_delta: u64,
        user_leaves: u64,
        frames_returned: u64,
    ) -> Result<(), UmodeError> {
        if mappings_delta != 0
            || guards_delta != 0
            || user_leaves != 0
            || frames_returned != WINDOW_FRAMES
            || self.accounting.entries != 2
            || self.accounting.exits != 1
            || self.accounting.kills != 1
            || self.accounting.faults != 1
        {
            self.state = UmodeState::Retained;
            return Err(UmodeError::Accounting);
        }
        self.accounting.frames_returned = frames_returned;
        self.transition(UmodeState::Killed, UmodeState::Returned)
    }

    pub fn reclaim(&mut self, candidate_frames: u64) -> Result<(), UmodeError> {
        if candidate_frames == 0 {
            self.state = UmodeState::Retained;
            return Err(UmodeError::Accounting);
        }
        self.accounting.candidate_frames_reclaimed = candidate_frames;
        self.transition(UmodeState::Returned, UmodeState::Reclaimed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expect() -> Expectations {
        Expectations {
            candidate_cr3: 0x1000,
            user_cs: 0x43,
            user_ss: 0x4b,
            exit_rip: CODE_VA + 0x40,
            probe_rip: CODE_VA + 0x60,
            probe_va: 0xffff_ffff_8000_0000,
            entry_stack_base: 0xffff_ffff_8010_0000,
            entry_stack_top: 0xffff_ffff_8010_4000,
        }
    }

    fn exit_frame() -> FrameEvidence {
        let e = expect();
        FrameEvidence {
            vector: EXIT_VECTOR,
            error_code: 0,
            rip: e.exit_rip,
            cs: e.user_cs,
            ss: e.user_ss,
            user_rsp: STACK_TOP,
            rflags: USER_RFLAGS,
            rax: EXIT_NUMBER,
            rdi: EXPECTED_SUM,
            cr2: 0,
            observed_cr3: e.candidate_cr3,
            frame_ptr: e.entry_stack_top - 176,
        }
    }

    fn kill_frame() -> FrameEvidence {
        let e = expect();
        FrameEvidence {
            vector: FAULT_VECTOR,
            error_code: PROBE_ERROR,
            rip: e.probe_rip,
            cs: e.user_cs,
            ss: e.user_ss,
            user_rsp: STACK_TOP,
            rflags: USER_RFLAGS,
            rax: 0,
            rdi: DATA_VA,
            cr2: e.probe_va,
            observed_cr3: e.candidate_cr3,
            frame_ptr: e.entry_stack_top - 176,
        }
    }

    fn armed_a() -> UmodeModel {
        let mut m = UmodeModel::new();
        m.audit(EXPECTED_BLOCKER_MASK, 0).unwrap();
        m.extend(USER_LEAVES, GUARD_LEAVES, USER_LEAVES, WINDOW_FRAMES)
            .unwrap();
        m.switch_to_candidate().unwrap();
        m.arm_phase_a().unwrap();
        m
    }

    #[test]
    fn happy_path() {
        let mut m = armed_a();
        m.authorize_exit(&exit_frame(), &expect()).unwrap();
        m.arm_phase_b().unwrap();
        m.authorize_kill(&kill_frame(), &expect()).unwrap();
        m.switch_back(0, 0, 0, WINDOW_FRAMES).unwrap();
        m.reclaim(512).unwrap();
        assert_eq!(m.state(), UmodeState::Reclaimed);
        let a = m.accounting();
        assert_eq!((a.entries, a.exits, a.kills, a.faults), (2, 1, 1, 1));
    }

    #[test]
    fn audit_rejects_wrong_mask_and_user_leaves() {
        let mut m = UmodeModel::new();
        assert!(m.audit(0, 0).is_err());
        assert_eq!(m.state(), UmodeState::Retained);
        let mut m = UmodeModel::new();
        assert!(m.audit(EXPECTED_BLOCKER_MASK, 1).is_err());
    }

    #[test]
    fn extend_rejects_wrong_deltas() {
        let mut m = UmodeModel::new();
        m.audit(EXPECTED_BLOCKER_MASK, 0).unwrap();
        assert!(m.extend(5, 1, 6, 6).is_err());
        let mut m = UmodeModel::new();
        m.audit(EXPECTED_BLOCKER_MASK, 0).unwrap();
        assert!(m.extend(6, 0, 6, 6).is_err());
    }

    #[test]
    fn exit_authorization_is_exact() {
        for mutate in [
            |f: &mut FrameEvidence| f.vector = 0x81,
            |f: &mut FrameEvidence| f.rip += 1,
            |f: &mut FrameEvidence| f.cs &= !0x3,
            |f: &mut FrameEvidence| f.ss = 0,
            |f: &mut FrameEvidence| f.user_rsp = STACK_BASE,
            |f: &mut FrameEvidence| f.rflags |= 1 << 9,
            |f: &mut FrameEvidence| f.rax = 1,
            |f: &mut FrameEvidence| f.rdi = 0,
            |f: &mut FrameEvidence| f.observed_cr3 = 0x2000,
            |f: &mut FrameEvidence| f.frame_ptr = 0,
        ] {
            let mut m = armed_a();
            let mut f = exit_frame();
            mutate(&mut f);
            assert!(m.authorize_exit(&f, &expect()).is_err());
            assert_eq!(m.state(), UmodeState::Retained);
        }
    }

    #[test]
    fn exit_is_exactly_once() {
        let mut m = armed_a();
        m.authorize_exit(&exit_frame(), &expect()).unwrap();
        assert!(m.authorize_exit(&exit_frame(), &expect()).is_err());
    }

    #[test]
    fn kill_authorization_is_exact() {
        for mutate in [
            |f: &mut FrameEvidence| f.error_code = 0x04,
            |f: &mut FrameEvidence| f.cr2 = DATA_VA,
            |f: &mut FrameEvidence| f.rip += 1,
            |f: &mut FrameEvidence| f.cs &= !0x3,
            |f: &mut FrameEvidence| f.observed_cr3 = 0x2000,
        ] {
            let mut m = armed_a();
            m.authorize_exit(&exit_frame(), &expect()).unwrap();
            m.arm_phase_b().unwrap();
            let mut f = kill_frame();
            mutate(&mut f);
            assert!(m.authorize_kill(&f, &expect()).is_err());
        }
    }

    #[test]
    fn kill_before_exit_is_illegal() {
        let mut m = armed_a();
        assert!(m.authorize_kill(&kill_frame(), &expect()).is_err());
    }

    #[test]
    fn switch_back_rejects_leftovers() {
        let mut m = armed_a();
        m.authorize_exit(&exit_frame(), &expect()).unwrap();
        m.arm_phase_b().unwrap();
        m.authorize_kill(&kill_frame(), &expect()).unwrap();
        assert!(m.switch_back(1, 0, 0, WINDOW_FRAMES).is_err());
    }

    #[test]
    fn descriptor_encodings() {
        // DPL=3, present, S=1 in both; code type exec/read + L, data
        // type read/write + D/B.
        for d in [USER_CODE_DESCRIPTOR, USER_DATA_DESCRIPTOR] {
            assert_eq!((d >> 45) & 0x3, 3);
            assert_eq!((d >> 47) & 1, 1);
            assert_eq!((d >> 44) & 1, 1);
            assert_eq!(d & 0xffff, 0xffff);
        }
        assert_eq!((USER_CODE_DESCRIPTOR >> 40) & 0xf, 0xa);
        assert_eq!((USER_CODE_DESCRIPTOR >> 53) & 1, 1);
        assert_eq!((USER_DATA_DESCRIPTOR >> 40) & 0xf, 0x2);
        assert_eq!((USER_DATA_DESCRIPTOR >> 54) & 1, 1);
    }

    #[test]
    fn window_layout() {
        assert_eq!(STACK_TOP, 0x40_7000);
        assert_eq!(GUARD_VA + 0x1000, STACK_BASE);
        assert_eq!(EXPECTED_SUM, (1..=1000u64).sum::<u64>());
    }
}
