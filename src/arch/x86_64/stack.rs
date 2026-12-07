// SPDX-License-Identifier: MIT OR Apache-2.0
//! Bootstrap-stack watermark and canary-zone diagnostics.
//!
//! The entry trampoline fills the linker-defined stack with a fixed pattern
//! before switching RSP. This module measures the deepest observed stack use
//! and checks a reserved bottom canary zone. It is diagnostic hardening, not a
//! hardware guard page: the current Limine-provided active page tables are not
//! modified here.

use core::arch::asm;

/// Must match the fill pattern written by `_start` in `src/main.rs`.
pub const BOOTSTRAP_STACK_FILL_PATTERN: u64 = crate::BOOTSTRAP_STACK_FILL_PATTERN;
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
) -> Result<BootstrapStackReport, BootstrapStackError> {
    if end <= start {
        return Err(BootstrapStackError::InvalidBounds);
    }
    if (start | end) & 0xfff != 0 || (start | end) & (WORD_BYTES - 1) != 0 {
        return Err(BootstrapStackError::MisalignedBounds);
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
        return Err(BootstrapStackError::InvalidBounds);
    }

    let current_rsp: u64;
    unsafe {
        asm!("mov {value}, rsp", value = out(reg) current_rsp, options(nomem, nostack, preserves_flags));
    }
    let canary_end = start
        .checked_add(BOOTSTRAP_STACK_CANARY_BYTES)
        .ok_or(BootstrapStackError::SizeOverflow)?;
    if current_rsp <= canary_end || current_rsp >= end {
        return Err(BootstrapStackError::StackPointerOutsideRange);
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
        return Err(BootstrapStackError::CanaryCorrupted);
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
        return Err(BootstrapStackError::StackPointerOutsideRange);
    }
    if headroom_bytes < MIN_BOOTSTRAP_STACK_HEADROOM_BYTES {
        return Err(BootstrapStackError::InsufficientHeadroom);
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
