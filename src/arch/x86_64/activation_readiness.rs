// SPDX-License-Identifier: MIT OR Apache-2.0
//! Read-only evaluation of the final prerequisites for a future paging-root
//! transition. This module creates a report, never an activation capability.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivationDecision {
    Go,
    NoGo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ActivationBlocker {
    CpuStateChanged = 0,
    InterruptsEnabled = 1,
    StackOutsideBootstrapRange = 2,
    StackHeadroomInsufficient = 3,
    TransitionStackNotMapped = 4,
    DescriptorTablesNotPreserved = 5,
    KernelCodeDescriptorInvalid = 6,
    ExceptionPathIncomplete = 7,
    UnsupportedTssOrIstState = 8,
    LdtActive = 9,
    AllocatableHhdmIncomplete = 10,
    CandidateTableFramesUnreachable = 11,
    CandidateRootNotReachable = 12,
    RollbackRootNotReachable = 13,
    AllocatorDependenciesIncomplete = 14,
    PagingDepthMismatch = 15,
    PcidFlushPlanUnavailable = 16,
    GlobalFlushStrategyUnavailable = 17,
    MultipleProcessorsNotQuiesced = 18,
    RollbackMechanismNotVerified = 19,
    InvalidCandidateRoot = 20,
}

impl ActivationBlocker {
    pub const ALL: [Self; 21] = [
        Self::CpuStateChanged,
        Self::InterruptsEnabled,
        Self::StackOutsideBootstrapRange,
        Self::StackHeadroomInsufficient,
        Self::TransitionStackNotMapped,
        Self::DescriptorTablesNotPreserved,
        Self::KernelCodeDescriptorInvalid,
        Self::ExceptionPathIncomplete,
        Self::UnsupportedTssOrIstState,
        Self::LdtActive,
        Self::AllocatableHhdmIncomplete,
        Self::CandidateTableFramesUnreachable,
        Self::CandidateRootNotReachable,
        Self::RollbackRootNotReachable,
        Self::AllocatorDependenciesIncomplete,
        Self::PagingDepthMismatch,
        Self::PcidFlushPlanUnavailable,
        Self::GlobalFlushStrategyUnavailable,
        Self::MultipleProcessorsNotQuiesced,
        Self::RollbackMechanismNotVerified,
        Self::InvalidCandidateRoot,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CpuStateChanged => "processor paging state changed during the read-only rehearsal",
            Self::InterruptsEnabled => "maskable interrupts are enabled during the transition window",
            Self::StackOutsideBootstrapRange => "current RSP is outside the linker-defined bootstrap stack",
            Self::StackHeadroomInsufficient => "bootstrap stack has insufficient headroom for exception entry",
            Self::TransitionStackNotMapped => "the current transition stack is not preserved in the candidate root",
            Self::DescriptorTablesNotPreserved => "IDTR/GDTR state or descriptor-table mappings are not preserved",
            Self::KernelCodeDescriptorInvalid => "the active ring-0 64-bit code descriptor failed its GDT audit",
            Self::ExceptionPathIncomplete => "one or more exception gates or handler targets are not safe in the candidate",
            Self::UnsupportedTssOrIstState => "kernel-owned TSS, IST1 stack, or exception-gate IST policy is not fully audited",
            Self::LdtActive => "an active LDT is not supported by the current transition contract",
            Self::AllocatableHhdmIncomplete => "the complete allocatable HHDM has not been audited",
            Self::CandidateTableFramesUnreachable => "one or more candidate page-table frames are unreachable through candidate HHDM",
            Self::CandidateRootNotReachable => "candidate root is not reachable through candidate HHDM",
            Self::RollbackRootNotReachable => "the old root is not reachable through candidate HHDM for a future rollback",
            Self::AllocatorDependenciesIncomplete => "allocator object or metadata dependencies are not preserved",
            Self::PagingDepthMismatch => "candidate paging depth differs from the active paging mode",
            Self::PcidFlushPlanUnavailable => "the candidate CR3/PCID reload would not guarantee the required non-global TLB invalidation",
            Self::GlobalFlushStrategyUnavailable => "no architectural global-TLB invalidation strategy is available for the active PGE state",
            Self::MultipleProcessorsNotQuiesced => "the transition is not proven to be exclusive to one online processor",
            Self::RollbackMechanismNotVerified => "this normal boot did not execute the test-only rollback probe; production activation remains disabled",
            Self::InvalidCandidateRoot => "candidate root is invalid, misaligned, out of physical range, or equals the active root",
        }
    }

    const fn mask(self) -> u32 {
        1u32 << (self as u8)
    }
}

/// Facts gathered from the live kernel and candidate page tables. The caller
/// must derive these from actual audits; this type intentionally has no
/// optimistic defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActivationReadinessEvidence {
    pub cpu_state_unchanged: bool,
    pub interrupts_disabled: bool,
    pub stack_in_bootstrap_range: bool,
    pub stack_headroom_sufficient: bool,
    pub transition_stack_mapped: bool,
    pub descriptor_tables_preserved: bool,
    pub kernel_code_descriptor_valid: bool,
    pub exception_path_complete: bool,
    pub tss_ist_policy_supported: bool,
    pub ldt_inactive: bool,
    pub allocatable_hhdm_complete: bool,
    pub candidate_table_frames_reachable: bool,
    pub candidate_root_reachable: bool,
    pub rollback_root_reachable: bool,
    pub allocator_dependencies_preserved: bool,
    pub single_processor: bool,
    /// Ordinary boot keeps this false. The dedicated QEMU transition test
    /// exercises the post-switch exception rollback separately; a read-only
    /// rehearsal alone must never set this evidence to true.
    pub rollback_mechanism_verified: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActivationReadinessContext {
    pub active_root: u64,
    pub candidate_root: u64,
    pub raw_cr3: u64,
    pub physical_address_bits: u8,
    pub active_paging_levels: u8,
    pub candidate_paging_levels: u8,
    pub pcid_enabled: bool,
    pub pcid_supported: bool,
    pub invpcid_supported: bool,
    pub global_pages_enabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlobalFlushStrategy {
    NotRequired,
    InvpcidAllContexts,
    TogglePge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActivationReadinessReport {
    decision: ActivationDecision,
    blockers: u32,
    passed_checks: u8,
    active_root: u64,
    candidate_root: u64,
    candidate_cr3_value: u64,
    paging_levels: u8,
    pcid_enabled: bool,
    pcid_value: u16,
    invpcid_supported: bool,
    global_pages_enabled: bool,
    global_flush_strategy: GlobalFlushStrategy,
    rollback_mechanism_verified: bool,
}

impl ActivationReadinessReport {
    pub const fn decision(self) -> ActivationDecision {
        self.decision
    }
    pub const fn blockers(self) -> u32 {
        self.blockers
    }
    pub const fn blocker_count(self) -> u32 {
        self.blockers.count_ones()
    }
    pub const fn passed_checks(self) -> u8 {
        self.passed_checks
    }
    pub const fn active_root(self) -> u64 {
        self.active_root
    }
    pub const fn candidate_root(self) -> u64 {
        self.candidate_root
    }
    pub const fn candidate_cr3_value(self) -> u64 {
        self.candidate_cr3_value
    }
    pub const fn paging_levels(self) -> u8 {
        self.paging_levels
    }
    pub const fn pcid_enabled(self) -> bool {
        self.pcid_enabled
    }
    pub const fn pcid_value(self) -> u16 {
        self.pcid_value
    }
    pub const fn invpcid_supported(self) -> bool {
        self.invpcid_supported
    }
    pub const fn global_pages_enabled(self) -> bool {
        self.global_pages_enabled
    }
    pub const fn global_flush_strategy(self) -> GlobalFlushStrategy {
        self.global_flush_strategy
    }
    pub const fn rollback_mechanism_verified(self) -> bool {
        self.rollback_mechanism_verified
    }

    pub const fn has_blocker(self, blocker: ActivationBlocker) -> bool {
        self.blockers & blocker.mask() != 0
    }
}

/// Evaluate activation readiness without writing CR3 or changing any CPU state.
///
/// The candidate CR3 value is only a proposal for review. If PCID is enabled,
/// the current PCID is retained and bit 63 (no-flush) is deliberately clear,
/// so a future MOV-to-CR3 would invalidate non-global translations for that
/// PCID. If PCID is disabled, only the current PWT/PCD control bits are kept.
/// If PGE is active, the report selects INVPCID type 2 when PCID and INVPCID
/// are available; otherwise it records a CR4.PGE-toggle strategy. Neither is
/// executed here. A Go result requires a tested rollback mechanism.
pub fn evaluate(
    context: ActivationReadinessContext,
    evidence: ActivationReadinessEvidence,
) -> ActivationReadinessReport {
    const PAGE_BYTES: u64 = 4096;
    const CR3_PWT_PCD: u64 = (1 << 3) | (1 << 4);
    const CR3_NO_FLUSH: u64 = 1 << 63;
    const CHECK_COUNT: u8 = 21;

    let physical_limit_valid = (32..=52).contains(&context.physical_address_bits);
    let candidate_in_range = if physical_limit_valid {
        context.candidate_root < (1u64 << context.physical_address_bits)
    } else {
        false
    };
    let root_valid = context.candidate_root != 0
        && context.candidate_root.is_multiple_of(PAGE_BYTES)
        && candidate_in_range
        && context.candidate_root != context.active_root;

    let control_bits = if context.pcid_enabled {
        context.raw_cr3 & 0x0fff
    } else {
        context.raw_cr3 & CR3_PWT_PCD
    };
    let candidate_cr3_value = if root_valid {
        (context.candidate_root | control_bits) & !CR3_NO_FLUSH
    } else {
        0
    };
    let pcid_value = if context.pcid_enabled {
        (candidate_cr3_value & 0x0fff) as u16
    } else {
        0
    };
    let pcid_flush_plan_valid = !context.pcid_enabled
        || (context.pcid_supported
            && candidate_cr3_value & 0x0fff == context.raw_cr3 & 0x0fff
            && candidate_cr3_value & CR3_NO_FLUSH == 0);
    let paging_depth_valid = matches!(context.active_paging_levels, 4 | 5)
        && context.active_paging_levels == context.candidate_paging_levels;
    // If PGE is active, a future switch must explicitly invalidate global
    // translations. Prefer INVPCID type 2 when PCID and INVPCID are available;
    // otherwise use the architectural CR4.PGE-toggle invalidation strategy.
    let global_flush_strategy = if !context.global_pages_enabled {
        GlobalFlushStrategy::NotRequired
    } else if context.pcid_enabled && context.invpcid_supported {
        GlobalFlushStrategy::InvpcidAllContexts
    } else {
        GlobalFlushStrategy::TogglePge
    };
    let global_flush_plan_valid = match global_flush_strategy {
        GlobalFlushStrategy::NotRequired => !context.global_pages_enabled,
        GlobalFlushStrategy::InvpcidAllContexts => {
            context.global_pages_enabled && context.pcid_enabled && context.invpcid_supported
        }
        GlobalFlushStrategy::TogglePge => context.global_pages_enabled,
    };

    let mut blockers = 0u32;
    let mut add = |blocker: ActivationBlocker, passed: bool| {
        if !passed {
            blockers |= blocker.mask();
        }
    };

    add(
        ActivationBlocker::CpuStateChanged,
        evidence.cpu_state_unchanged,
    );
    add(
        ActivationBlocker::InterruptsEnabled,
        evidence.interrupts_disabled,
    );
    add(
        ActivationBlocker::StackOutsideBootstrapRange,
        evidence.stack_in_bootstrap_range,
    );
    add(
        ActivationBlocker::StackHeadroomInsufficient,
        evidence.stack_headroom_sufficient,
    );
    add(
        ActivationBlocker::TransitionStackNotMapped,
        evidence.transition_stack_mapped,
    );
    add(
        ActivationBlocker::DescriptorTablesNotPreserved,
        evidence.descriptor_tables_preserved,
    );
    add(
        ActivationBlocker::KernelCodeDescriptorInvalid,
        evidence.kernel_code_descriptor_valid,
    );
    add(
        ActivationBlocker::ExceptionPathIncomplete,
        evidence.exception_path_complete,
    );
    add(
        ActivationBlocker::UnsupportedTssOrIstState,
        evidence.tss_ist_policy_supported,
    );
    add(ActivationBlocker::LdtActive, evidence.ldt_inactive);
    add(
        ActivationBlocker::AllocatableHhdmIncomplete,
        evidence.allocatable_hhdm_complete,
    );
    add(
        ActivationBlocker::CandidateTableFramesUnreachable,
        evidence.candidate_table_frames_reachable,
    );
    add(
        ActivationBlocker::CandidateRootNotReachable,
        evidence.candidate_root_reachable,
    );
    add(
        ActivationBlocker::RollbackRootNotReachable,
        evidence.rollback_root_reachable,
    );
    add(
        ActivationBlocker::AllocatorDependenciesIncomplete,
        evidence.allocator_dependencies_preserved,
    );
    add(ActivationBlocker::PagingDepthMismatch, paging_depth_valid);
    add(
        ActivationBlocker::PcidFlushPlanUnavailable,
        pcid_flush_plan_valid,
    );
    add(
        ActivationBlocker::GlobalFlushStrategyUnavailable,
        global_flush_plan_valid,
    );
    add(
        ActivationBlocker::MultipleProcessorsNotQuiesced,
        evidence.single_processor,
    );
    add(
        ActivationBlocker::RollbackMechanismNotVerified,
        evidence.rollback_mechanism_verified,
    );
    add(ActivationBlocker::InvalidCandidateRoot, root_valid);

    let blocker_count = blockers.count_ones() as u8;
    ActivationReadinessReport {
        decision: if blockers == 0 {
            ActivationDecision::Go
        } else {
            ActivationDecision::NoGo
        },
        blockers,
        passed_checks: CHECK_COUNT.saturating_sub(blocker_count),
        active_root: context.active_root,
        candidate_root: context.candidate_root,
        candidate_cr3_value,
        paging_levels: context.active_paging_levels,
        pcid_enabled: context.pcid_enabled,
        pcid_value,
        invpcid_supported: context.invpcid_supported,
        global_pages_enabled: context.global_pages_enabled,
        global_flush_strategy,
        rollback_mechanism_verified: evidence.rollback_mechanism_verified,
    }
}

/// Contract tests for the pure readiness decision and proposed CR3 encoding.
pub fn test_contract() -> bool {
    let context = ActivationReadinessContext {
        active_root: 0x1000,
        candidate_root: 0x9000,
        raw_cr3: 0x1000 | 0x123 | (1 << 63),
        physical_address_bits: 48,
        active_paging_levels: 4,
        candidate_paging_levels: 4,
        pcid_enabled: true,
        pcid_supported: true,
        invpcid_supported: true,
        global_pages_enabled: false,
    };
    let ready = ActivationReadinessEvidence {
        cpu_state_unchanged: true,
        interrupts_disabled: true,
        stack_in_bootstrap_range: true,
        stack_headroom_sufficient: true,
        transition_stack_mapped: true,
        descriptor_tables_preserved: true,
        kernel_code_descriptor_valid: true,
        exception_path_complete: true,
        tss_ist_policy_supported: true,
        ldt_inactive: true,
        allocatable_hhdm_complete: true,
        candidate_table_frames_reachable: true,
        candidate_root_reachable: true,
        rollback_root_reachable: true,
        allocator_dependencies_preserved: true,
        single_processor: true,
        rollback_mechanism_verified: true,
    };

    let go = evaluate(context, ready);
    if go.decision() != ActivationDecision::Go
        || go.blocker_count() != 0
        || go.candidate_cr3_value() != (0x9000 | 0x123)
        || go.pcid_value() != 0x123
        || go.candidate_cr3_value() & (1 << 63) != 0
    {
        return false;
    }

    let mut no_rollback = ready;
    no_rollback.rollback_mechanism_verified = false;
    let no_go = evaluate(context, no_rollback);
    if no_go.decision() != ActivationDecision::NoGo
        || !no_go.has_blocker(ActivationBlocker::RollbackMechanismNotVerified)
    {
        return false;
    }

    let global_context = ActivationReadinessContext {
        global_pages_enabled: true,
        ..context
    };
    let global_report = evaluate(global_context, ready);
    if global_report.global_flush_strategy() != GlobalFlushStrategy::InvpcidAllContexts {
        return false;
    }
    let toggle_context = ActivationReadinessContext {
        invpcid_supported: false,
        ..global_context
    };
    if evaluate(toggle_context, ready).global_flush_strategy() != GlobalFlushStrategy::TogglePge {
        return false;
    }

    let no_pcid_context = ActivationReadinessContext {
        raw_cr3: 0x1000 | 0x18 | 0x123,
        pcid_enabled: false,
        ..context
    };
    let no_pcid_report = evaluate(no_pcid_context, ready);
    if no_pcid_report.candidate_cr3_value() != (0x9000 | 0x18) || no_pcid_report.pcid_value() != 0 {
        return false;
    }

    let unsupported_pcid = ActivationReadinessContext {
        pcid_supported: false,
        ..context
    };
    let pcid_no_go = evaluate(unsupported_pcid, ready);
    if !pcid_no_go.has_blocker(ActivationBlocker::PcidFlushPlanUnavailable) {
        return false;
    }

    let invalid_root = ActivationReadinessContext {
        candidate_root: 0x1000,
        ..context
    };
    evaluate(invalid_root, ready).has_blocker(ActivationBlocker::InvalidCandidateRoot)
}
