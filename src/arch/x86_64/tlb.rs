// SPDX-License-Identifier: MIT OR Apache-2.0
//! Local x86-64 TLB invalidation planning and execution.
//!
//! This module is deliberately local-CPU only. It can invalidate translations
//! cached by the current logical processor, including a non-current PCID when
//! INVPCID is available. It does not send IPIs, coordinate other processors,
//! activate address spaces, or make an active-root mapping update safe by
//! itself. SMP shootdown and address-space lifetime coordination are separate
//! requirements.
//!
//! The planner is pure and can be exercised without executing privileged
//! instructions. The executor is unsafe, requires maskable interrupts to be
//! disabled, rechecks the captured CR3/CR4 feature state, and performs only the
//! local invalidation selected by the plan.

use core::arch::asm;
use core::marker::PhantomData;

use super::activation;

const CR3_NO_FLUSH: u64 = 1 << 63;
const CR4_PGE: u64 = 1 << 7;
const CR4_PCIDE: u64 = 1 << 17;
const CR4_LA57: u64 = 1 << 12;
const PCID_MASK: u64 = 0x0fff;
const INVPCID_INDIVIDUAL_ADDRESS: u64 = 0;
const INVPCID_SINGLE_CONTEXT: u64 = 1;
const INVPCID_ALL_CONTEXTS_INCLUDING_GLOBAL: u64 = 2;
const INVPCID_ALL_CONTEXTS_NON_GLOBAL: u64 = 3;

/// Read-only CPU paging facts used to choose a safe local invalidation method.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TlbCpuState {
    raw_cr3: u64,
    raw_cr4: u64,
    pcid_supported: bool,
    invpcid_supported: bool,
    paging_levels: u8,
}

impl TlbCpuState {
    /// Capture only the local TLB planner's required CPU state.
    ///
    /// This reads CR3/CR4 directly and uses CPUID for PCID/INVPCID support.
    /// It deliberately does not capture CR0/EFER or read any MSR.
    ///
    /// # Safety
    /// The caller must execute at CPL 0 in 64-bit mode.
    pub unsafe fn capture() -> Self {
        let raw_cr3: u64;
        let raw_cr4: u64;

        unsafe {
            asm!(
                "mov {value}, cr3",
                value = out(reg) raw_cr3,
                options(nomem, nostack, preserves_flags)
            );
            asm!(
                "mov {value}, cr4",
                value = out(reg) raw_cr4,
                options(nomem, nostack, preserves_flags)
            );
        }

        let paging_levels = if raw_cr4 & CR4_LA57 != 0 { 5 } else { 4 };
        Self::from_snapshot(
            raw_cr3,
            raw_cr4,
            activation::pcid_supported(),
            activation::invpcid_supported(),
            paging_levels,
        )
    }

    /// Construct a deterministic snapshot for policy tests and offline review.
    ///
    /// `execute_local` never trusts a synthetic snapshot: it recaptures the
    /// actual processor state and rejects a plan unless the snapshots match.
    pub const fn from_snapshot(
        raw_cr3: u64,
        raw_cr4: u64,
        pcid_supported: bool,
        invpcid_supported: bool,
        paging_levels: u8,
    ) -> Self {
        Self {
            raw_cr3,
            raw_cr4,
            pcid_supported,
            invpcid_supported,
            paging_levels,
        }
    }

    pub const fn raw_cr3(self) -> u64 {
        self.raw_cr3
    }

    pub const fn raw_cr4(self) -> u64 {
        self.raw_cr4
    }

    pub const fn pcid_enabled(self) -> bool {
        self.raw_cr4 & CR4_PCIDE != 0
    }

    pub const fn current_pcid(self) -> u16 {
        if self.pcid_enabled() {
            (self.raw_cr3 & PCID_MASK) as u16
        } else {
            0
        }
    }

    pub const fn pcid_supported(self) -> bool {
        self.pcid_supported
    }

    pub const fn invpcid_supported(self) -> bool {
        self.invpcid_supported
    }

    pub const fn global_pages_enabled(self) -> bool {
        self.raw_cr4 & CR4_PGE != 0
    }

    pub const fn paging_levels(self) -> u8 {
        self.paging_levels
    }
}

/// Requested local invalidation scope.
///
/// PCIDs identify contexts on the current logical processor. A global flush
/// is necessarily broader than one address space because global translations
/// are not owned by a single PCID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TlbInvalidationRequest {
    /// Invalidate one linear page for `pcid`.
    ///
    /// When `include_global` is true, any global translation for this linear
    /// page must also be invalidated. The implementation may invalidate the
    /// current PCID's entry as an additional safe side effect.
    Page {
        linear_address: u64,
        pcid: u16,
        include_global: bool,
    },
    /// Invalidate all non-global translations for one PCID.
    ///
    /// If `include_global` is true and PGE is active, the planner selects an
    /// all-context global flush because global translations are not PCID-local.
    AddressSpace { pcid: u16, include_global: bool },
    /// Invalidate non-global translations for every PCID on this CPU.
    AllNonGlobal,
    /// Invalidate all translations, including global translations, on this CPU.
    AllIncludingGlobal,
}

/// Selected hardware strategy. This is descriptive; it does not execute it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TlbInvalidationStrategy {
    InvlpgCurrentPage,
    InvpcidIndividualAddress,
    InvpcidIndividualAddressAndGlobalPage,
    InvpcidSingleContext,
    InvpcidAllContextsNonGlobal,
    InvpcidAllContextsIncludingGlobal,
    ReloadCurrentCr3,
    TogglePgeAllContexts,
}

/// Why a request cannot be satisfied safely by the current CPU capabilities.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TlbPlanError {
    InvalidPagingLevels,
    InvalidCpuFeatureState,
    NonCanonicalLinearAddress,
    PcidOutOfRange,
    PcidUnavailable,
    InactivePcidRequiresInvpcid,
    AllContextsUnavailable,
}

impl TlbPlanError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidPagingLevels => "TLB planner requires four-level or five-level paging",
            Self::InvalidCpuFeatureState => {
                "CR4.PCIDE is set but the CPU does not report PCID support"
            }
            Self::NonCanonicalLinearAddress => "TLB invalidation address is not canonical",
            Self::PcidOutOfRange => "PCID exceeds the architectural 12-bit range",
            Self::PcidUnavailable => "a nonzero PCID was requested while PCID is disabled",
            Self::InactivePcidRequiresInvpcid => {
                "an inactive PCID cannot be targeted without INVPCID or a safe all-context fallback"
            }
            Self::AllContextsUnavailable => {
                "the CPU has no safe local strategy for the requested all-context invalidation"
            }
        }
    }
}

/// Why a previously created plan was not executed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TlbExecuteError {
    InterruptsEnabled,
    CpuStateChanged,
}

impl TlbExecuteError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InterruptsEnabled => {
                "local TLB execution requires maskable interrupts to be disabled"
            }
            Self::CpuStateChanged => {
                "CR3, CR4, or paging-feature state changed after the plan was created"
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operation {
    Invlpg {
        linear_address: u64,
    },
    Invpcid {
        kind: u64,
        pcid: u16,
        linear_address: u64,
    },
    InvpcidThenInvlpg {
        pcid: u16,
        linear_address: u64,
    },
    ReloadCr3,
    TogglePge,
}

/// A plan is tied to one exact local CPU snapshot and cannot be constructed
/// directly outside this module.
#[must_use = "execute the plan locally or explicitly discard it"]
pub struct TlbInvalidationPlan {
    cpu_state: TlbCpuState,
    operation: Operation,
    strategy: TlbInvalidationStrategy,
    _local_cpu: PhantomData<*mut ()>,
}

impl TlbInvalidationPlan {
    pub const fn strategy(&self) -> TlbInvalidationStrategy {
        self.strategy
    }

    pub const fn current_pcid(&self) -> u16 {
        self.cpu_state.current_pcid()
    }

    /// Inspect a planned local operation without exposing its private payload.
    #[cfg(any(
        feature = "qemu-buddy-page-table-test",
        not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        ))
    ))]
    pub(crate) fn matches_current_page(&self, cpu: TlbCpuState, linear_address: u64) -> bool {
        let expected = Operation::Invlpg { linear_address };
        self.cpu_state == cpu
            && self.strategy == TlbInvalidationStrategy::InvlpgCurrentPage
            && self.operation == expected
    }
}

fn is_canonical(address: u64, paging_levels: u8) -> bool {
    let sign_bit = match paging_levels {
        4 => 47,
        5 => 56,
        _ => return false,
    };
    let low_mask = (1u64 << (sign_bit + 1)) - 1;
    let upper_mask = !low_mask;
    let sign_is_set = address & (1u64 << sign_bit) != 0;
    if sign_is_set {
        address & upper_mask == upper_mask
    } else {
        address & upper_mask == 0
    }
}

fn validate_pcid(pcid: u16, cpu: TlbCpuState) -> Result<(), TlbPlanError> {
    if (pcid as u64) > PCID_MASK {
        return Err(TlbPlanError::PcidOutOfRange);
    }
    if !cpu.pcid_enabled() && pcid != 0 {
        return Err(TlbPlanError::PcidUnavailable);
    }
    Ok(())
}

fn make_plan(
    cpu_state: TlbCpuState,
    operation: Operation,
    strategy: TlbInvalidationStrategy,
) -> TlbInvalidationPlan {
    TlbInvalidationPlan {
        cpu_state,
        operation,
        strategy,
        _local_cpu: PhantomData,
    }
}

/// Choose a safe invalidation strategy without executing privileged instructions.
///
/// The plan is local to the processor snapshot supplied here. A caller that
/// changes page tables shared with another logical processor must complete a
/// remote shootdown/quiescence protocol as well; this planner does not do that.
pub fn plan_invalidation(
    request: TlbInvalidationRequest,
    cpu: TlbCpuState,
) -> Result<TlbInvalidationPlan, TlbPlanError> {
    if !matches!(cpu.paging_levels(), 4 | 5) {
        return Err(TlbPlanError::InvalidPagingLevels);
    }
    if cpu.pcid_enabled() && !cpu.pcid_supported() {
        return Err(TlbPlanError::InvalidCpuFeatureState);
    }

    match request {
        TlbInvalidationRequest::Page {
            linear_address,
            pcid,
            include_global,
        } => {
            if !is_canonical(linear_address, cpu.paging_levels()) {
                return Err(TlbPlanError::NonCanonicalLinearAddress);
            }
            validate_pcid(pcid, cpu)?;

            if pcid == cpu.current_pcid() {
                if include_global || !cpu.invpcid_supported() {
                    // INVLPG targets the current PCID and also invalidates a
                    // global translation for this linear page, if one exists.
                    Ok(make_plan(
                        cpu,
                        Operation::Invlpg { linear_address },
                        TlbInvalidationStrategy::InvlpgCurrentPage,
                    ))
                } else {
                    Ok(make_plan(
                        cpu,
                        Operation::Invpcid {
                            kind: INVPCID_INDIVIDUAL_ADDRESS,
                            pcid,
                            linear_address,
                        },
                        TlbInvalidationStrategy::InvpcidIndividualAddress,
                    ))
                }
            } else if cpu.invpcid_supported() {
                if include_global && cpu.global_pages_enabled() {
                    Ok(make_plan(
                        cpu,
                        Operation::InvpcidThenInvlpg {
                            pcid,
                            linear_address,
                        },
                        TlbInvalidationStrategy::InvpcidIndividualAddressAndGlobalPage,
                    ))
                } else {
                    Ok(make_plan(
                        cpu,
                        Operation::Invpcid {
                            kind: INVPCID_INDIVIDUAL_ADDRESS,
                            pcid,
                            linear_address,
                        },
                        TlbInvalidationStrategy::InvpcidIndividualAddress,
                    ))
                }
            } else if cpu.global_pages_enabled() {
                // Toggling PGE is broader than requested but safely flushes
                // every local PCID and all global entries.
                Ok(make_plan(
                    cpu,
                    Operation::TogglePge,
                    TlbInvalidationStrategy::TogglePgeAllContexts,
                ))
            } else {
                Err(TlbPlanError::InactivePcidRequiresInvpcid)
            }
        }
        TlbInvalidationRequest::AddressSpace {
            pcid,
            include_global,
        } => {
            validate_pcid(pcid, cpu)?;
            let target_is_current = pcid == cpu.current_pcid();

            if include_global && cpu.global_pages_enabled() {
                if cpu.invpcid_supported() {
                    // Global translations are not PCID-local; type 2 is the
                    // architecturally defined all-context including-globals op.
                    Ok(make_plan(
                        cpu,
                        Operation::Invpcid {
                            kind: INVPCID_ALL_CONTEXTS_INCLUDING_GLOBAL,
                            pcid: 0,
                            linear_address: 0,
                        },
                        TlbInvalidationStrategy::InvpcidAllContextsIncludingGlobal,
                    ))
                } else {
                    Ok(make_plan(
                        cpu,
                        Operation::TogglePge,
                        TlbInvalidationStrategy::TogglePgeAllContexts,
                    ))
                }
            } else if cpu.invpcid_supported() {
                Ok(make_plan(
                    cpu,
                    Operation::Invpcid {
                        kind: INVPCID_SINGLE_CONTEXT,
                        pcid,
                        linear_address: 0,
                    },
                    TlbInvalidationStrategy::InvpcidSingleContext,
                ))
            } else if target_is_current {
                Ok(make_plan(
                    cpu,
                    Operation::ReloadCr3,
                    TlbInvalidationStrategy::ReloadCurrentCr3,
                ))
            } else if cpu.global_pages_enabled() {
                // No INVPCID: flushing all local translations is the only
                // safe fallback for a non-current PCID when PGE is available.
                Ok(make_plan(
                    cpu,
                    Operation::TogglePge,
                    TlbInvalidationStrategy::TogglePgeAllContexts,
                ))
            } else {
                Err(TlbPlanError::InactivePcidRequiresInvpcid)
            }
        }
        TlbInvalidationRequest::AllNonGlobal => {
            if cpu.invpcid_supported() {
                Ok(make_plan(
                    cpu,
                    Operation::Invpcid {
                        kind: INVPCID_ALL_CONTEXTS_NON_GLOBAL,
                        pcid: 0,
                        linear_address: 0,
                    },
                    TlbInvalidationStrategy::InvpcidAllContextsNonGlobal,
                ))
            } else if !cpu.pcid_enabled() {
                Ok(make_plan(
                    cpu,
                    Operation::ReloadCr3,
                    TlbInvalidationStrategy::ReloadCurrentCr3,
                ))
            } else if cpu.global_pages_enabled() {
                // PGE toggle also removes globals; this is a safe over-flush.
                Ok(make_plan(
                    cpu,
                    Operation::TogglePge,
                    TlbInvalidationStrategy::TogglePgeAllContexts,
                ))
            } else {
                Err(TlbPlanError::AllContextsUnavailable)
            }
        }
        TlbInvalidationRequest::AllIncludingGlobal => {
            if cpu.invpcid_supported() {
                Ok(make_plan(
                    cpu,
                    Operation::Invpcid {
                        kind: INVPCID_ALL_CONTEXTS_INCLUDING_GLOBAL,
                        pcid: 0,
                        linear_address: 0,
                    },
                    TlbInvalidationStrategy::InvpcidAllContextsIncludingGlobal,
                ))
            } else if cpu.global_pages_enabled() {
                Ok(make_plan(
                    cpu,
                    Operation::TogglePge,
                    TlbInvalidationStrategy::TogglePgeAllContexts,
                ))
            } else if !cpu.pcid_enabled() {
                // With PGE clear there are no cached global translations and
                // PCID 0 is the only context, so reloading CR3 is sufficient.
                Ok(make_plan(
                    cpu,
                    Operation::ReloadCr3,
                    TlbInvalidationStrategy::ReloadCurrentCr3,
                ))
            } else {
                Err(TlbPlanError::AllContextsUnavailable)
            }
        }
    }
}

#[repr(C, align(16))]
struct InvpcidDescriptor {
    pcid: u64,
    linear_address: u64,
}

unsafe fn execute_invlpg(linear_address: u64) {
    unsafe {
        asm!(
            "invlpg [{address}]",
            address = in(reg) linear_address,
            options(nostack, preserves_flags)
        );
    }
}

unsafe fn execute_invpcid(kind: u64, pcid: u16, linear_address: u64) {
    let descriptor = InvpcidDescriptor {
        pcid: pcid as u64,
        linear_address,
    };
    let descriptor_pointer = &descriptor as *const InvpcidDescriptor;
    unsafe {
        asm!(
            "invpcid {kind}, [{descriptor}]",
            kind = in(reg) kind,
            descriptor = in(reg) descriptor_pointer,
            options(nostack, preserves_flags)
        );
    }
}

unsafe fn reload_current_cr3(raw_cr3: u64) {
    // Clear bit 63 so a PCID-enabled processor is required to invalidate the
    // selected context rather than honoring the no-flush request.
    let value = raw_cr3 & !CR3_NO_FLUSH;
    unsafe {
        asm!(
            "mov cr3, {value}",
            value = in(reg) value,
            options(nostack, preserves_flags)
        );
    }
}

unsafe fn toggle_pge(raw_cr4: u64) {
    // MOV CR4 with PGE changed invalidates all local TLB and paging-structure
    // cache entries, including globals; restore the exact original CR4 value.
    unsafe {
        asm!(
            "mov cr4, {value}",
            value = in(reg) (raw_cr4 & !CR4_PGE),
            options(nostack, preserves_flags)
        );
        asm!(
            "mov cr4, {value}",
            value = in(reg) raw_cr4,
            options(nostack, preserves_flags)
        );
    }
}

/// Execute a planned invalidation on the current logical processor only.
///
/// # Safety
/// The caller must ensure that no other logical processor can continue using
/// translations affected by the page-table change, or must complete a separate
/// remote TLB shootdown before reclaiming any backing frame. The plan must be
/// created and executed on the same logical processor; its marker type prevents
/// ordinary safe transfer between threads/CPUs. The caller must publish
/// page-table writes before this operation, keep the executing code/stack and
/// exception-entry dependencies mapped, and prevent any asynchronous handler
/// from changing CR3/CR4 during execution. This function additionally requires
/// RFLAGS.IF=0 and rejects a plan if the captured CR3/CR4/feature state changed.
/// It does not make active-root teardown or SMP reclamation safe.
pub unsafe fn execute_local(
    plan: &TlbInvalidationPlan,
) -> Result<TlbInvalidationStrategy, TlbExecuteError> {
    if activation::interrupts_enabled() {
        return Err(TlbExecuteError::InterruptsEnabled);
    }

    let current = unsafe { TlbCpuState::capture() };
    if current != plan.cpu_state {
        return Err(TlbExecuteError::CpuStateChanged);
    }

    match plan.operation {
        Operation::Invlpg { linear_address } => {
            unsafe { execute_invlpg(linear_address) };
        }
        Operation::Invpcid {
            kind,
            pcid,
            linear_address,
        } => {
            unsafe { execute_invpcid(kind, pcid, linear_address) };
        }
        Operation::InvpcidThenInvlpg {
            pcid,
            linear_address,
        } => unsafe {
            execute_invpcid(INVPCID_INDIVIDUAL_ADDRESS, pcid, linear_address);
            execute_invlpg(linear_address);
        },
        Operation::ReloadCr3 => {
            unsafe { reload_current_cr3(plan.cpu_state.raw_cr3()) };
        }
        Operation::TogglePge => {
            unsafe { toggle_pge(plan.cpu_state.raw_cr4()) };
        }
    }

    Ok(plan.strategy)
}

/// Deterministic policy tests. No CR3/CR4 writes or TLB instructions execute.
pub fn test_contract() -> bool {
    let pcid_state = TlbCpuState::from_snapshot(0x1000 | 0x123, CR4_PCIDE | CR4_PGE, true, true, 4);

    let current_page = plan_invalidation(
        TlbInvalidationRequest::Page {
            linear_address: 0xffff_8000_0000_1234,
            pcid: 0x123,
            include_global: false,
        },
        pcid_state,
    );
    if !matches!(
        current_page,
        Ok(plan) if plan.strategy() == TlbInvalidationStrategy::InvpcidIndividualAddress
    ) {
        return false;
    }

    let current_global_page = plan_invalidation(
        TlbInvalidationRequest::Page {
            linear_address: 0xffff_8000_0000_1234,
            pcid: 0x123,
            include_global: true,
        },
        pcid_state,
    );
    if !matches!(
        current_global_page,
        Ok(plan) if plan.strategy() == TlbInvalidationStrategy::InvlpgCurrentPage
    ) {
        return false;
    }

    let remote_global_page = plan_invalidation(
        TlbInvalidationRequest::Page {
            linear_address: 0xffff_8000_0000_1234,
            pcid: 0x124,
            include_global: true,
        },
        pcid_state,
    );
    if !matches!(
        remote_global_page,
        Ok(plan) if plan.strategy()
            == TlbInvalidationStrategy::InvpcidIndividualAddressAndGlobalPage
    ) {
        return false;
    }

    let remote_space = plan_invalidation(
        TlbInvalidationRequest::AddressSpace {
            pcid: 0x124,
            include_global: false,
        },
        pcid_state,
    );
    if !matches!(
        remote_space,
        Ok(plan) if plan.strategy() == TlbInvalidationStrategy::InvpcidSingleContext
    ) {
        return false;
    }

    if !matches!(
        plan_invalidation(TlbInvalidationRequest::AllNonGlobal, pcid_state),
        Ok(plan) if plan.strategy() == TlbInvalidationStrategy::InvpcidAllContextsNonGlobal
    ) || !matches!(
        plan_invalidation(TlbInvalidationRequest::AllIncludingGlobal, pcid_state),
        Ok(plan) if plan.strategy()
            == TlbInvalidationStrategy::InvpcidAllContextsIncludingGlobal
    ) {
        return false;
    }

    let legacy_state = TlbCpuState::from_snapshot(0x2000 | (1 << 3) | (1 << 4), 0, false, false, 4);
    if !matches!(
        plan_invalidation(
            TlbInvalidationRequest::Page {
                linear_address: 0xffff_8000_0000_2000,
                pcid: 0,
                include_global: false,
            },
            legacy_state,
        ),
        Ok(plan) if plan.strategy() == TlbInvalidationStrategy::InvlpgCurrentPage
    ) || !matches!(
        plan_invalidation(
            TlbInvalidationRequest::AddressSpace {
                pcid: 0,
                include_global: false,
            },
            legacy_state,
        ),
        Ok(plan) if plan.strategy() == TlbInvalidationStrategy::ReloadCurrentCr3
    ) || !matches!(
        plan_invalidation(TlbInvalidationRequest::AllNonGlobal, legacy_state),
        Ok(plan) if plan.strategy() == TlbInvalidationStrategy::ReloadCurrentCr3
    ) || !matches!(
        plan_invalidation(TlbInvalidationRequest::AllIncludingGlobal, legacy_state),
        Ok(plan) if plan.strategy() == TlbInvalidationStrategy::ReloadCurrentCr3
    ) {
        return false;
    }

    let pge_fallback_state =
        TlbCpuState::from_snapshot(0x3000 | 0x007, CR4_PCIDE | CR4_PGE, true, false, 4);
    if !matches!(
        plan_invalidation(
            TlbInvalidationRequest::Page {
                linear_address: 0xffff_8000_0000_3000,
                pcid: 0x008,
                include_global: false,
            },
            pge_fallback_state,
        ),
        Ok(plan) if plan.strategy() == TlbInvalidationStrategy::TogglePgeAllContexts
    ) || !matches!(
        plan_invalidation(TlbInvalidationRequest::AllNonGlobal, pge_fallback_state),
        Ok(plan) if plan.strategy() == TlbInvalidationStrategy::TogglePgeAllContexts
    ) {
        return false;
    }

    let no_safe_fallback = TlbCpuState::from_snapshot(0x4000 | 0x001, CR4_PCIDE, true, false, 4);
    if !matches!(
        plan_invalidation(
            TlbInvalidationRequest::AddressSpace {
                pcid: 0x002,
                include_global: false,
            },
            no_safe_fallback,
        ),
        Err(TlbPlanError::InactivePcidRequiresInvpcid)
    ) || !matches!(
        plan_invalidation(TlbInvalidationRequest::AllNonGlobal, no_safe_fallback),
        Err(TlbPlanError::AllContextsUnavailable)
    ) {
        return false;
    }

    if !matches!(
        plan_invalidation(
            TlbInvalidationRequest::Page {
                linear_address: 0x0000_8000_0000_0000,
                pcid: 0x123,
                include_global: false,
            },
            pcid_state,
        ),
        Err(TlbPlanError::NonCanonicalLinearAddress)
    ) || !matches!(
        plan_invalidation(
            TlbInvalidationRequest::Page {
                linear_address: 0xffff_8000_0000_1234,
                pcid: 0x1000,
                include_global: false,
            },
            pcid_state,
        ),
        Err(TlbPlanError::PcidOutOfRange)
    ) {
        return false;
    }

    let pcid_disabled = TlbCpuState::from_snapshot(0x6000, 0, false, true, 4);
    if !matches!(
        plan_invalidation(
            TlbInvalidationRequest::AddressSpace {
                pcid: 1,
                include_global: false,
            },
            pcid_disabled,
        ),
        Err(TlbPlanError::PcidUnavailable)
    ) {
        return false;
    }

    let inconsistent_features =
        TlbCpuState::from_snapshot(0x7000 | 0x001, CR4_PCIDE, false, false, 4);
    if !matches!(
        plan_invalidation(TlbInvalidationRequest::AllNonGlobal, inconsistent_features),
        Err(TlbPlanError::InvalidCpuFeatureState)
    ) {
        return false;
    }

    let invalid_depth = TlbCpuState::from_snapshot(0x8000, 0, false, false, 3);
    if !matches!(
        plan_invalidation(TlbInvalidationRequest::AllNonGlobal, invalid_depth),
        Err(TlbPlanError::InvalidPagingLevels)
    ) {
        return false;
    }

    let five_level_state = TlbCpuState::from_snapshot(0x5000, 0, false, false, 5);
    plan_invalidation(
        TlbInvalidationRequest::Page {
            linear_address: 0x00ff_ffff_ffff_f000,
            pcid: 0,
            include_global: false,
        },
        five_level_state,
    )
    .is_ok()
        && matches!(
            plan_invalidation(
                TlbInvalidationRequest::Page {
                    linear_address: 0x0100_0000_0000_0000,
                    pcid: 0,
                    include_global: false,
                },
                five_level_state,
            ),
            Err(TlbPlanError::NonCanonicalLinearAddress)
        )
}

/// Execute a safe smoke test against the currently executing code page.
///
/// This invalidates only the local CPU's translation for this function's page.
/// If INVPCID is supported, it also exercises type 0 for the current PCID.
///
/// # Safety
/// The caller must ensure no other logical processor is relying on a mapping
/// being changed or reclaimed. This probe does not modify page tables or free
/// memory; it only invalidates the current CPU's translation for this code page.
pub unsafe fn test_local_page_invalidation() -> bool {
    if activation::interrupts_enabled() {
        return false;
    }

    let cpu = unsafe { TlbCpuState::capture() };
    let probe_function: unsafe fn() -> bool = test_local_page_invalidation;
    let probe_address = probe_function as usize as u64;

    let invlpg_plan = match plan_invalidation(
        TlbInvalidationRequest::Page {
            linear_address: probe_address,
            pcid: cpu.current_pcid(),
            include_global: true,
        },
        cpu,
    ) {
        Ok(plan) if plan.strategy() == TlbInvalidationStrategy::InvlpgCurrentPage => plan,
        _ => return false,
    };
    if unsafe { execute_local(&invlpg_plan) }.is_err() {
        return false;
    }

    if cpu.invpcid_supported() {
        let invpcid_plan = match plan_invalidation(
            TlbInvalidationRequest::Page {
                linear_address: probe_address,
                pcid: cpu.current_pcid(),
                include_global: false,
            },
            cpu,
        ) {
            Ok(plan) if plan.strategy() == TlbInvalidationStrategy::InvpcidIndividualAddress => {
                plan
            }
            _ => return false,
        };
        if unsafe { execute_local(&invpcid_plan) }.is_err() {
            return false;
        }
    }

    true
}
