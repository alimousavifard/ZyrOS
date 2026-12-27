// SPDX-License-Identifier: MIT OR Apache-2.0
use super::*;
// Range contracts differ, but both interfaces require writable user leaves.
pub(super) fn copyin128(
    c: &UnifiedContext,
    root: u64,
    ptr: u64,
    len: u64,
) -> Option<[u8; IPC_MSG_BYTES]> {
    validate_write_range(ptr, len).ok()?;
    copy_in(c, root, ptr, len)
}
/// FIX-05 (ADR-113): console writes up to one node line
/// (256 bytes) copy in whole; the kernel chunks them
/// into <=128-byte console IPC messages.
pub(super) fn copyin256(
    c: &UnifiedContext,
    root: u64,
    ptr: u64,
    len: u64,
) -> Option<[u8; NODE_LINE_BYTES]> {
    validate_write_range(ptr, len).ok()?;
    copy_in(c, root, ptr, len)
}
pub(super) fn copyin_frame(
    c: &UnifiedContext,
    root: u64,
    ptr: u64,
    len: u64,
) -> Option<[u8; crate::net::MAX_FRAME_BYTES]> {
    validate_frame_range(ptr, len).ok()?;
    copy_in(c, root, ptr, len)
}
fn copy_in<const N: usize>(
    context: &UnifiedContext,
    root: u64,
    ptr: u64,
    len: u64,
) -> Option<[u8; N]> {
    if len == 0 || len > N as u64 {
        return None;
    }
    let (first_page, last_page) = write_page_span(ptr, len);
    let mut buffer = [0u8; N];
    let mut copied = 0u64;
    let mut page = first_page;
    loop {
        let entry = walk_leaf(context.hhdm_offset, root, page)?;
        if !leaf_is_writable_user(entry) {
            return None;
        }
        let physical = entry & ADDR_MASK;
        let page_offset = if page == first_page { ptr - page } else { 0 };
        let chunk = core::cmp::min(PAGE_BYTES - page_offset, len - copied);
        // SAFETY: leaf audited present/U/S/writable; the
        // HHDM names ordinary RAM, so one chunk copy
        // replaces the byte-at-a-time volatile loop
        // (PERF-08, ADR-104). The leaf audit above is the
        // access check; volatility was never load-bearing
        // for a RAM frame the user cannot unmap mid-copy
        // (single BSP, IF clear in the dispatcher).
        unsafe {
            core::ptr::copy_nonoverlapping(
                (context.hhdm_offset + physical + page_offset) as *const u8,
                buffer.as_mut_ptr().add(copied as usize),
                chunk as usize,
            );
        }
        copied += chunk;
        if page == last_page {
            break;
        }
        page += PAGE_BYTES;
    }
    Some(buffer)
}

pub(super) fn recv_buffer_valid(c: &UnifiedContext, root: u64, ptr: u64) -> bool {
    let cap = IPC_MSG_BYTES as u64;
    validate_write_range(ptr, cap).is_ok() && pages_valid(c, root, ptr, cap)
}
/// FIX-05 (ADR-113): the node health/status line buffer
/// is one 256-byte frame, validated over its full span
/// (it may cross into the next writable user page).
pub(super) fn node_buffer_valid(c: &UnifiedContext, root: u64, ptr: u64) -> bool {
    let cap = NODE_LINE_BYTES as u64;
    validate_write_range(ptr, cap).is_ok() && pages_valid(c, root, ptr, cap)
}
pub(super) fn frame_buffer_valid(c: &UnifiedContext, root: u64, ptr: u64) -> bool {
    let cap = crate::net::MAX_FRAME_BYTES as u64;
    validate_frame_range(ptr, cap).is_ok() && pages_valid(c, root, ptr, cap)
}
fn pages_valid(context: &UnifiedContext, root: u64, ptr: u64, cap: u64) -> bool {
    let (first_page, last_page) = write_page_span(ptr, cap);
    let mut page = first_page;
    loop {
        match walk_leaf(context.hhdm_offset, root, page) {
            Some(entry) if leaf_is_writable_user(entry) => {}
            _ => return false,
        }
        if page == last_page {
            return true;
        }
        page += PAGE_BYTES;
    }
}

/// Copy a delivered message into the receiver's buffer
/// through HHDM. The buffer was validated when recv was
/// issued; the receiver cannot run (or unmap) meanwhile.
pub(super) fn copyout(context: &UnifiedContext, root: u64, ptr: u64, bytes: &[u8]) {
    let (first_page, _) = write_page_span(ptr, bytes.len() as u64);
    let mut copied = 0u64;
    let mut page = first_page;
    while copied < bytes.len() as u64 {
        let entry = match walk_leaf(context.hhdm_offset, root, page) {
            Some(entry) if leaf_is_writable_user(entry) => entry,
            _ => fail("ipc-copyout", ptr),
        };
        let physical = entry & ADDR_MASK;
        let page_offset = if page == first_page { ptr - page } else { 0 };
        let chunk = core::cmp::min(PAGE_BYTES - page_offset, bytes.len() as u64 - copied);
        // SAFETY: leaf audited above; HHDM RAM chunk copy
        // (PERF-08, as copy_in).
        unsafe {
            core::ptr::copy_nonoverlapping(
                bytes.as_ptr().add(copied as usize),
                (context.hhdm_offset + physical + page_offset) as *mut u8,
                chunk as usize,
            );
        }
        copied += chunk;
        page += PAGE_BYTES;
    }
}
