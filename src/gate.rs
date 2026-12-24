// SPDX-License-Identifier: MIT OR Apache-2.0
//! GATE-01 production CR3 activation state machine (ADR-083).
//!
//! Pure host-testable model of the normal-boot gate sequence:
//! audited pre-gate NO-GO (mask exactly blocker 19), production
//! rollback probe, Go re-evaluation (mask 0), permanent commit.
//! Failure before commit is a retained halt on the old root; there
//! is no runtime rollback after commit.

pub const PRE_GATE_BLOCKER_MASK: u32 = 1 << 19;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GateState {
    Audited,
    ProbeArmed,
    RolledBack,
    Go,
    Active,
    Retained,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GateError {
    IllegalTransition,
    BadBlockerMask,
    ProbeFailed,
    NotGo,
}

#[derive(Clone, Copy, Debug)]
pub struct GateModel {
    state: GateState,
    probes: u64,
    commits: u64,
}

impl GateModel {
    pub fn new(blocker_mask: u32) -> Result<Self, GateError> {
        if blocker_mask != PRE_GATE_BLOCKER_MASK {
            return Err(GateError::BadBlockerMask);
        }
        Ok(Self {
            state: GateState::Audited,
            probes: 0,
            commits: 0,
        })
    }

    #[allow(dead_code)]
    pub const fn state(&self) -> GateState {
        self.state
    }

    #[allow(dead_code)]
    pub const fn probes(&self) -> u64 {
        self.probes
    }

    #[allow(dead_code)]
    pub const fn commits(&self) -> u64 {
        self.commits
    }

    pub fn arm_probe(&mut self) -> Result<(), GateError> {
        if self.state != GateState::Audited {
            return Err(GateError::IllegalTransition);
        }
        self.state = GateState::ProbeArmed;
        Ok(())
    }

    pub fn probe_rolled_back(&mut self, recovered: bool) -> Result<(), GateError> {
        if self.state != GateState::ProbeArmed {
            return Err(GateError::IllegalTransition);
        }
        self.probes += 1;
        if !recovered {
            self.state = GateState::Retained;
            return Err(GateError::ProbeFailed);
        }
        self.state = GateState::RolledBack;
        Ok(())
    }

    pub fn evaluate_go(&mut self, blocker_mask: u32) -> Result<(), GateError> {
        if self.state != GateState::RolledBack {
            return Err(GateError::IllegalTransition);
        }
        if blocker_mask != 0 {
            self.state = GateState::Retained;
            return Err(GateError::NotGo);
        }
        self.state = GateState::Go;
        Ok(())
    }

    pub fn commit(&mut self) -> Result<(), GateError> {
        if self.state != GateState::Go {
            return Err(GateError::IllegalTransition);
        }
        self.commits += 1;
        self.state = GateState::Active;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn happy_path_exactly_once() {
        let mut m = GateModel::new(PRE_GATE_BLOCKER_MASK).unwrap();
        m.arm_probe().unwrap();
        m.probe_rolled_back(true).unwrap();
        m.evaluate_go(0).unwrap();
        m.commit().unwrap();
        assert_eq!(m.state(), GateState::Active);
        assert_eq!(m.probes(), 1);
        assert_eq!(m.commits(), 1);
        assert!(m.commit().is_err());
        assert!(m.arm_probe().is_err());
    }

    #[test]
    fn bad_initial_mask_rejected() {
        assert!(GateModel::new(0).is_err());
        assert!(GateModel::new(PRE_GATE_BLOCKER_MASK | 1).is_err());
    }

    #[test]
    fn probe_failure_retains() {
        let mut m = GateModel::new(PRE_GATE_BLOCKER_MASK).unwrap();
        m.arm_probe().unwrap();
        assert_eq!(m.probe_rolled_back(false), Err(GateError::ProbeFailed));
        assert_eq!(m.state(), GateState::Retained);
        assert!(m.evaluate_go(0).is_err());
        assert!(m.commit().is_err());
    }

    #[test]
    fn non_go_retains() {
        let mut m = GateModel::new(PRE_GATE_BLOCKER_MASK).unwrap();
        m.arm_probe().unwrap();
        m.probe_rolled_back(true).unwrap();
        assert_eq!(m.evaluate_go(PRE_GATE_BLOCKER_MASK), Err(GateError::NotGo));
        assert_eq!(m.state(), GateState::Retained);
    }

    #[test]
    fn illegal_order_rejected_state_unchanged() {
        let mut m = GateModel::new(PRE_GATE_BLOCKER_MASK).unwrap();
        assert!(m.probe_rolled_back(true).is_err());
        assert!(m.evaluate_go(0).is_err());
        assert!(m.commit().is_err());
        assert_eq!(m.state(), GateState::Audited);
    }
}
