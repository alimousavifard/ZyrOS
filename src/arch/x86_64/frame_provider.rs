// SPDX-License-Identifier: MIT OR Apache-2.0
//! Kernel-facing adapter for frame-granular physical-memory backends.
//!
//! The provider normalizes access to PMM and claimed Buddy through
//! `PhysicalFrameBackend`, while preserving each backend's concrete token and
//! release-error types. It does not activate Buddy, provide synchronization,
//! map arbitrary memory, or manage TLB/DMA/device lifetimes.

use crate::memory::{
    PhysicalFrameBackend, PhysicalFrameBackendAccounting, PhysicalFrameToken,
};

use super::direct_map::{DirectMapError, DirectMapView};

/// Audit failures reported by the kernel frame-provider adapter.
#[derive(Debug)]
pub enum KernelFrameProviderAuditError<E> {
    Backend(E),
    FrameSizeMismatch,
    InconsistentAccounting,
}

/// Recoverable failure while requesting one frame from a backend.
///
/// If the backend returns a token with invalid geometry, the token is retained
/// in the error and can be returned to the same backend with `into_frame`.
#[must_use = "recover an invalid frame token or investigate the backend error"]
#[derive(Debug)]
pub enum KernelFrameProviderAllocationError<E, T> {
    Backend(E),
    InvalidFrameAddress { address: u64, frame: T },
}

impl<E, T> KernelFrameProviderAllocationError<E, T> {
    /// Recover the token when allocation succeeded but its geometry was invalid.
    /// Backend allocation errors do not contain a frame.
    pub fn into_frame(self) -> Option<T> {
        match self {
            Self::Backend(_) => None,
            Self::InvalidFrameAddress { frame, .. } => Some(frame),
        }
    }
}

/// A workspace-release failure that retains the rejected backend token.
///
/// Frames released before `index` remain released. The slot at `index` is
/// empty because its token is held by `error`; later workspace slots are not
/// processed. Recover the token with `into_parts`, restore it to that slot,
/// and retry after handling the backend-specific error.
#[must_use = "recover the rejected frame token before retrying workspace release"]
#[derive(Debug)]
pub struct KernelFrameProviderWorkspaceReleaseError<E> {
    index: usize,
    error: E,
}

impl<E> KernelFrameProviderWorkspaceReleaseError<E> {
    pub const fn index(&self) -> usize {
        self.index
    }

    pub fn into_parts(self) -> (usize, E) {
        (self.index, self.error)
    }
}

/// Errors encountered while accessing a backend-owned frame through the HHDM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KernelFrameProviderAccessError {
    FrameSizeMismatch,
    DirectMap(DirectMapError),
}

impl KernelFrameProviderAccessError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FrameSizeMismatch => {
                "physical-frame backend and direct-map view use different frame sizes"
            }
            Self::DirectMap(error) => error.as_str(),
        }
    }
}

/// Exclusive kernel-side access to one frame-granular backend.
///
/// The mutable backend borrow serializes allocation, release, and auditing
/// through this adapter. The associated token remains backend-specific and is
/// never converted into an unowned physical address.
pub struct KernelFrameProvider<'backend, B: PhysicalFrameBackend> {
    backend: &'backend mut B,
}

impl<'backend, B: PhysicalFrameBackend> KernelFrameProvider<'backend, B> {
    pub fn new(backend: &'backend mut B) -> Self {
        Self { backend }
    }

    pub fn frame_size(&self) -> crate::memory::FrameSize {
        self.backend.frame_size()
    }

    /// Check whether the backend can accept a bounded batch of frame releases
    /// without partially mutating its free metadata workspace.
    pub fn has_release_capacity(&self, frames: &[Option<B::FrameToken>]) -> bool {
        self.backend.has_release_capacity(frames)
    }

    /// Return a normalized, internally consistent backend inventory snapshot.
    pub fn audit(
        &self,
    ) -> Result<PhysicalFrameBackendAccounting, KernelFrameProviderAuditError<B::AuditError>> {
        let snapshot = self
            .backend
            .audit()
            .map_err(KernelFrameProviderAuditError::Backend)?;
        if snapshot.frame_size() != self.backend.frame_size() {
            return Err(KernelFrameProviderAuditError::FrameSizeMismatch);
        }
        if !snapshot.is_consistent() {
            return Err(KernelFrameProviderAuditError::InconsistentAccounting);
        }
        Ok(snapshot)
    }

    /// Allocate one frame while retaining the backend's move-only token.
    pub fn allocate_frame(
        &mut self,
    ) -> Result<
        Option<B::FrameToken>,
        KernelFrameProviderAllocationError<B::AllocationError, B::FrameToken>,
    > {
        let frame = match self
            .backend
            .allocate_frame()
            .map_err(KernelFrameProviderAllocationError::Backend)?
        {
            Some(frame) => frame,
            None => return Ok(None),
        };

        let address = frame.start_address();
        if address == 0 || address % self.backend.frame_size().bytes() != 0 {
            return Err(KernelFrameProviderAllocationError::InvalidFrameAddress {
                address,
                frame,
            });
        }
        Ok(Some(frame))
    }

    /// Return a token to the exact backend that issued it.
    ///
    /// The backend's release error preserves the original token for retry.
    pub fn free_frame(&mut self, frame: B::FrameToken) -> Result<(), B::FreeError> {
        self.backend.free_frame(frame)
    }

    /// Release every present token in a detached page-table frame workspace.
    ///
    /// Successful slots become `None`. If one release fails, earlier slots
    /// remain released, the failing slot is left `None` while its token is
    /// returned inside the error, and later slots remain untouched. Restore
    /// the token to the reported index before retrying. Every token must have
    /// been issued by the exact backend instance borrowed by this provider.
    pub fn free_frame_workspace(
        &mut self,
        frames: &mut [Option<B::FrameToken>],
    ) -> Result<usize, KernelFrameProviderWorkspaceReleaseError<B::FreeError>> {
        let mut released = 0usize;
        for (index, slot) in frames.iter_mut().enumerate() {
            let Some(frame) = slot.take() else {
                continue;
            };

            match self.backend.free_frame(frame) {
                Ok(()) => released += 1,
                Err(error) => {
                    return Err(KernelFrameProviderWorkspaceReleaseError { index, error });
                }
            }
        }
        Ok(released)
    }

    /// Explicitly zero one frame through the active direct map.
    ///
    /// # Safety
    /// `frame` must be a live token issued by the exact backend instance
    /// currently borrowed by this provider. The caller must prove that the
    /// active HHDM covers the complete physical frame, that the view and
    /// backend refer to the same validated physical-memory domain, and that
    /// no CPU alias, DMA operation, or device reference can access the frame
    /// during this exclusive operation. The frame must not be released while
    /// the returned internal window is live; this method enforces that borrow.
    pub unsafe fn zero_frame(
        &self,
        direct_map: &DirectMapView,
        frame: &mut B::FrameToken,
    ) -> Result<(), KernelFrameProviderAccessError> {
        if direct_map.frame_size() != self.backend.frame_size() {
            return Err(KernelFrameProviderAccessError::FrameSizeMismatch);
        }
        let mut window = unsafe { direct_map.view_frame(frame) }
            .map_err(KernelFrameProviderAccessError::DirectMap)?;
        window.zero_fill();
        Ok(())
    }
}
