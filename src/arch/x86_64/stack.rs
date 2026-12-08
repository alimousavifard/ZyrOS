// SPDX-License-Identifier: MIT OR Apache-2.0
//! Bootstrap-stack watermark and canary-zone diagnostics.
//!
//! The entry trampoline fills the linker-defined stack with a fixed pattern
//! before switching RSP. This module measures the deepest observed stack use
//! and checks a reserved bottom canary zone. It is diagnostic hardening, not a
//! hardware guard page: the current Limine-provided active page tables are not
//! modified here.

use core::arch::asm;

/// Must match the fill pattern written by `_start` in `src/arch/x86_64/entry.rs`.
pub const BOOTSTRAP_STACK_FILL_PATTERN: u64 =
    crate::arch::x86_64::entry::BOOTSTRAP_STACK_FILL_PATTERN;
pub const BOOTSTRAP_STACK_CANARY_BYTES: u64 = 256;
pub const MIN_BOOTSTRAP_STACK_HEADROOM_BYTES: u64 = 2048;
const WORD_BYTES: u64 = core::mem::size_of::<u64>() as u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootstrapStackError {
    InvalidBounds,
    MisalignedBounds,
    StackPointerOutsideRange,
    CanaryCorrupted,
    InsufficientHeadroom,
    SizeOverflow,
}

impl BootstrapStackError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidBounds => "bootstrap stack bounds are empty or too small",
            Self::MisalignedBounds => "bootstrap stack bounds are not word/page aligned",
            Self::StackPointerOutsideRange => "current RSP is outside the usable bootstrap stack",
            Self::CanaryCorrupted => "bootstrap stack bottom canary area was overwritten",
            Self::InsufficientHeadroom => {
                "bootstrap stack has less than the required safe headroom"
            }
            Self::SizeOverflow => "bootstrap stack size or watermark calculation overflowed",
        }
    }
}

/// Exact addresses captured by the runtime audit when RSP is outside the
/// linker-defined usable bootstrap-stack range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootstrapStackPointerDiagnostic {
    start: u64,
    end: u64,
    current_rsp: u64,
    canary_end: u64,
}

impl BootstrapStackPointerDiagnostic {
    pub const fn start(self) -> u64 {
        self.start
    }

    pub const fn end(self) -> u64 {
        self.end
    }

    pub const fn current_rsp(self) -> u64 {
        self.current_rsp
    }

    pub const fn canary_end(self) -> u64 {
        self.canary_end
    }
}

/// Runtime audit failure. Most validation errors have no RSP context; the
/// out-of-range failure carries the exact values captured before returning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootstrapStackAuditFailure {
    error: BootstrapStackError,
    pointer: Option<BootstrapStackPointerDiagnostic>,
}

impl BootstrapStackAuditFailure {
    const fn new(error: BootstrapStackError) -> Self {
        Self {
            error,
            pointer: None,
        }
    }

    const fn with_pointer(
        error: BootstrapStackError,
        pointer: BootstrapStackPointerDiagnostic,
    ) -> Self {
        Self {
            error,
            pointer: Some(pointer),
        }
    }

    pub const fn as_str(self) -> &'static str {
        self.error.as_str()
    }

    pub const fn pointer_diagnostic(self) -> Option<BootstrapStackPointerDiagnostic> {
        self.pointer
    }
}

impl From<BootstrapStackError> for BootstrapStackAuditFailure {
    fn from(error: BootstrapStackError) -> Self {
        Self::new(error)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootstrapStackReport {
    start: u64,
    end: u64,
    current_rsp: u64,
    stack_bytes: u64,
    high_water_bytes: u64,
    headroom_bytes: u64,
    canary_bytes: u64,
}

impl BootstrapStackReport {
    pub const fn start(self) -> u64 {
        self.start
    }
    pub const fn end(self) -> u64 {
        self.end
    }
    pub const fn current_rsp(self) -> u64 {
        self.current_rsp
    }
    pub const fn stack_bytes(self) -> u64 {
        self.stack_bytes
    }
    /// Conservative observed usage, combining the lowest changed fill word
    /// with the current RSP. It may overestimate by up to one machine word.
    pub const fn high_water_bytes(self) -> u64 {
        self.high_water_bytes
    }
    /// Remaining bytes between the observed low-water mark and the reserved
    /// bottom canary zone.
    pub const fn headroom_bytes(self) -> u64 {
        self.headroom_bytes
    }
    pub const fn canary_bytes(self) -> u64 {
        self.canary_bytes
    }
}

/// Analyze synthetic stack words. This is also used by the boot-time contract
/// test so watermark and canary-zone arithmetic is exercised without hardware.
pub fn analyze_words(
    words: &[u64],
    current_rsp_offset: usize,
    canary_words: usize,
) -> Result<(u64, u64, u64), BootstrapStackError> {
    if words.is_empty() || canary_words == 0 || canary_words >= words.len() {
        return Err(BootstrapStackError::InvalidBounds);
    }
    let stack_bytes = words
        .len()
        .checked_mul(WORD_BYTES as usize)
        .ok_or(BootstrapStackError::SizeOverflow)? as u64;
    let canary_bytes = canary_words
        .checked_mul(WORD_BYTES as usize)
        .ok_or(BootstrapStackError::SizeOverflow)? as u64;
    if current_rsp_offset as u64 <= canary_bytes || current_rsp_offset as u64 >= stack_bytes {
        return Err(BootstrapStackError::StackPointerOutsideRange);
    }
    if words[..canary_words]
        .iter()
        .any(|word| *word != BOOTSTRAP_STACK_FILL_PATTERN)
    {
        return Err(BootstrapStackError::CanaryCorrupted);
    }

    let first_changed_word = words
        .iter()
        .position(|word| *word != BOOTSTRAP_STACK_FILL_PATTERN)
        .unwrap_or(words.len());
    let first_changed_offset = (first_changed_word as u64)
        .checked_mul(WORD_BYTES)
        .ok_or(BootstrapStackError::SizeOverflow)?;
    let deepest_offset = core::cmp::min(first_changed_offset, current_rsp_offset as u64);
    let high_water_bytes = stack_bytes
        .checked_sub(deepest_offset)
        .ok_or(BootstrapStackError::SizeOverflow)?;
    let headroom_bytes = deepest_offset
        .checked_sub(canary_bytes)
        .ok_or(BootstrapStackError::SizeOverflow)?;
    Ok((high_water_bytes, headroom_bytes, canary_bytes))
}

/// Inspect the active linker-defined bootstrap stack using volatile reads.
/// The function captures RSP after its own prologue, so its diagnostic frame is
/// included in the measured high-water mark.
pub fn audit_bootstrap_stack(
    start: u64,
    end: u64,
) -> Result<BootstrapStackReport, BootstrapStackAuditFailure> {
    if end <= start {
        return Err(BootstrapStackError::InvalidBounds.into());
    }
    if (start | end) & 0xfff != 0 || (start | end) & (WORD_BYTES - 1) != 0 {
        return Err(BootstrapStackError::MisalignedBounds.into());
    }
    let stack_bytes = end
        .checked_sub(start)
        .ok_or(BootstrapStackError::SizeOverflow)?;
    if stack_bytes
        < BOOTSTRAP_STACK_CANARY_BYTES
            .checked_add(MIN_BOOTSTRAP_STACK_HEADROOM_BYTES)
            .and_then(|value| value.checked_add(WORD_BYTES))
            .ok_or(BootstrapStackError::SizeOverflow)?
        || stack_bytes % WORD_BYTES != 0
    {
        return Err(BootstrapStackError::InvalidBounds.into());
    }

    let current_rsp: u64;
    unsafe {
        asm!("mov {value}, rsp", value = out(reg) current_rsp, options(nomem, nostack, preserves_flags));
    }
    let canary_end = start
        .checked_add(BOOTSTRAP_STACK_CANARY_BYTES)
        .ok_or(BootstrapStackError::SizeOverflow)?;
    if current_rsp <= canary_end || current_rsp >= end {
        return Err(BootstrapStackAuditFailure::with_pointer(
            BootstrapStackError::StackPointerOutsideRange,
            BootstrapStackPointerDiagnostic {
                start,
                end,
                current_rsp,
                canary_end,
            },
        ));
    }

    let word_count = stack_bytes / WORD_BYTES;
    let canary_words = BOOTSTRAP_STACK_CANARY_BYTES / WORD_BYTES;
    let mut first_changed_word = word_count;
    for index in 0..word_count {
        let address = start
            .checked_add(
                index
                    .checked_mul(WORD_BYTES)
                    .ok_or(BootstrapStackError::SizeOverflow)?,
            )
            .ok_or(BootstrapStackError::SizeOverflow)?;
        let observed = unsafe { core::ptr::read_volatile(address as *const u64) };
        if observed != BOOTSTRAP_STACK_FILL_PATTERN {
            first_changed_word = index;
            break;
        }
    }
    if first_changed_word < canary_words {
        return Err(BootstrapStackAuditFailure::with_pointer(
            BootstrapStackError::CanaryCorrupted,
            BootstrapStackPointerDiagnostic {
                start,
                end,
                current_rsp,
                canary_end,
            },
        ));
    }

    let current_rsp_offset =
        usize::try_from(current_rsp - start).map_err(|_| BootstrapStackError::SizeOverflow)?;
    let first_changed_offset = first_changed_word
        .checked_mul(WORD_BYTES)
        .ok_or(BootstrapStackError::SizeOverflow)?;
    let deepest_offset = core::cmp::min(first_changed_offset, current_rsp - start);
    let high_water_bytes = stack_bytes
        .checked_sub(deepest_offset)
        .ok_or(BootstrapStackError::SizeOverflow)?;
    let headroom_bytes = deepest_offset
        .checked_sub(BOOTSTRAP_STACK_CANARY_BYTES)
        .ok_or(BootstrapStackError::SizeOverflow)?;
    if current_rsp_offset as u64 <= BOOTSTRAP_STACK_CANARY_BYTES {
        return Err(BootstrapStackAuditFailure::with_pointer(
            BootstrapStackError::StackPointerOutsideRange,
            BootstrapStackPointerDiagnostic {
                start,
                end,
                current_rsp,
                canary_end,
            },
        ));
    }
    if headroom_bytes < MIN_BOOTSTRAP_STACK_HEADROOM_BYTES {
        return Err(BootstrapStackAuditFailure::with_pointer(
            BootstrapStackError::InsufficientHeadroom,
            BootstrapStackPointerDiagnostic {
                start,
                end,
                current_rsp,
                canary_end,
            },
        ));
    }

    Ok(BootstrapStackReport {
        start,
        end,
        current_rsp,
        stack_bytes,
        high_water_bytes,
        headroom_bytes,
        canary_bytes: BOOTSTRAP_STACK_CANARY_BYTES,
    })
}

/// Deterministic contract tests for watermark calculation and canary-zone checks.
pub fn test_contract() -> bool {
    let pointer = BootstrapStackPointerDiagnostic {
        start: 0x1000,
        end: 0x11000,
        current_rsp: 0x800,
        canary_end: 0x1100,
    };
    let failure = BootstrapStackAuditFailure::with_pointer(
        BootstrapStackError::StackPointerOutsideRange,
        pointer,
    );
    if failure.as_str() != BootstrapStackError::StackPointerOutsideRange.as_str()
        || failure.pointer_diagnostic() != Some(pointer)
    {
        return false;
    }

    let mut words = [BOOTSTRAP_STACK_FILL_PATTERN; 64];
    words[60] = 0;
    let (used, headroom, canary) = match analyze_words(&words, 58 * 8, 4) {
        Ok(report) => report,
        Err(_) => return false,
    };
    if used != 48 || headroom != 432 || canary != 32 {
        return false;
    }

    let mut corrupted = [BOOTSTRAP_STACK_FILL_PATTERN; 64];
    corrupted[3] = 0;
    if !matches!(
        analyze_words(&corrupted, 58 * 8, 4),
        Err(BootstrapStackError::CanaryCorrupted)
    ) {
        return false;
    }

    matches!(
        analyze_words(&words, 2 * 8, 4),
        Err(BootstrapStackError::StackPointerOutsideRange)
    )
}
