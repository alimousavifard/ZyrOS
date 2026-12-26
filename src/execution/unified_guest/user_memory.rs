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
        for index in 0..chunk {
            // SAFETY: leaf audited present/U/S/writable;
            // byte read through HHDM from the leaf frame.
            buffer[(copied + index) as usize] = unsafe {
                core::ptr::read_volatile(
                    (context.hhdm_offset + physical + page_offset + index) as *const u8,
                )
            };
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
        for index in 0..chunk {
            // SAFETY: leaf audited above; write via HHDM.
            unsafe {
                core::ptr::write_volatile(
                    (context.hhdm_offset + physical + page_offset + index) as *mut u8,
                    bytes[(copied + index) as usize],
                );
            }
        }
        copied += chunk;
        page += PAGE_BYTES;
    }
}
