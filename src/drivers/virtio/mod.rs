// SPDX-License-Identifier: MIT OR Apache-2.0
pub(crate) mod block;
mod layout;
pub(crate) mod net;
mod queue;
const PAGE_BYTES: u64 = 4096;
use crate::memory::{ClaimedBuddyZoneAllocation, MemoryRegionSource};

/// DMA is owned by the kernel for the whole boot. A service termination
/// may never reclaim these tokens while the device is still bus mastering.
#[must_use]
pub(crate) struct DeviceDma<'a, 'b, 'c, 'd, S: MemoryRegionSource, const N: usize>(
    [ClaimedBuddyZoneAllocation<'a, 'b, 'c, 'd, S>; N],
);
impl<'a, 'b, 'c, 'd, S: MemoryRegionSource, const N: usize> DeviceDma<'a, 'b, 'c, 'd, S, N> {
    pub(crate) fn new(tokens: [ClaimedBuddyZoneAllocation<'a, 'b, 'c, 'd, S>; N]) -> Self {
        Self(tokens)
    }
    pub(crate) fn address(&self, index: usize) -> u64 {
        self.0[index].physical_start()
    }
    pub(crate) fn retain_until_reset(self) {
        // Intentional permanent retention of a
        // non-Drop ownership token (QUAL-01).
        #[allow(clippy::forget_non_drop)]
        core::mem::forget(self)
    }
}
