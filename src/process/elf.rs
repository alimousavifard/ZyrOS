// SPDX-License-Identifier: MIT OR Apache-2.0
//! ELF64 loader model and embedded workload images (ARCH-01 split of `process.rs`; behavior unchanged).
//!
//! Declared from `src/process.rs` with `#[path]` and
//! re-exported at the process root, so the standalone
//! `MODEL=src/process.rs` host steps and every caller
//! path (`crate::process::...`) are unchanged.
use super::*;

/// NV-04 embedded ELF image ids (ADR-089): a valid static
/// ELF64 workload and a deliberately malformed twin whose text
/// segment is RWX, so spawn-time rejection is proven in normal
/// boot without killing init. Blob images remain for
/// kernel-adjacent services; ELF images load through
/// `parse_elf` plus the guest segment copy.
pub const IMAGE_ELF: u64 = 6;
pub const IMAGE_ELF_MALFORMED: u64 = 7;
/// ELF loader caps: file size, program headers and PT_LOAD
/// segments. AD-07 (ADR-099) widens placement from the two
/// blob pages to the whole user window (guard/stack pages
/// excluded) so a segment may span many pages, and replaces
/// the flat mapped-memory cap with a per-process quota:
/// total segment `memsz`, distinct segment pages, and the
/// resulting child frame claim are all quota-checked before
/// any frame is claimed. Allocation is proportional: a
/// child claims its page tables, its stack, the data page
/// (magic/pid slots, when no segment covers it) and exactly
/// the distinct pages its segments cover -- 10 frames for a
/// blob or the hand-laid ELF, more for a multi-page Rust
/// program, never a flat reservation. LOG-01
/// (ADR-160) raised the file cap 64 -> 72 KiB;
/// USR-05 (ADR-161) raises it 72 -> 80 KiB: the
/// init file with the group commands is ~74 KiB
/// while its mapped memsz stays under the 68 KiB
/// quota.
pub const ELF_MAX_FILE_BYTES: usize = 81920;
pub const ELF_MAX_PHDRS: usize = 8;
pub const ELF_MAX_SEGMENTS: usize = 4;
/// Per-process quota: total mapped segment bytes.
/// NET-03 (ADR-130) raised 32 -> 40 KiB for netsvc;
/// SHL-01 (ADR-156) raised 40 -> 48 KiB for the
/// shell; SVC-02 (ADR-159) raised 48 -> 60 KiB;
/// LOG-01 (ADR-160) kept 60 KiB over 16 segment
/// pages. USR-05 (ADR-161) raises 60 -> 68 KiB:
/// init with the group commands is ~65 KiB total
/// memsz over 18 segment pages (text 12 -> 14), so
/// the page bound rises 16 -> 18 and the
/// child-frame bound 25 -> 27.
pub const ELF_QUOTA_MEM_BYTES: u64 = 69632;
/// Per-process quota: distinct mapped segment pages.
pub const ELF_QUOTA_PAGES: u64 = 18;
/// Per-process quota: total Buddy frames one child may
/// claim (tables + stack + data page + segment pages).
pub const PROCESS_FRAME_QUOTA: u64 = 27;
/// Frames every child claims for its cloned page tables
/// (root, PDPT, PD, PT).
pub const PROCESS_TABLE_FRAMES: u64 = 4;
/// Frames every child claims for its user stack.
pub const PROCESS_STACK_FRAMES: u64 = 4;
/// Frames a blob child claims: tables + code + data +
/// stack. The proportional identity every spawn/reap pair
/// is audited against.
pub const BLOB_CHILD_FRAMES: u64 = PROCESS_TABLE_FRAMES + PROCESS_STACK_FRAMES + 2;
/// Exit code the embedded ELF workload computes (sum 1..=8,
/// plus 6) after getpid and a console write.
#[allow(dead_code)]
pub const ELF_EXPECTED_EXIT: u64 = 42;
/// Message the ELF workload writes through the console
/// service from its RW segment.
pub const ELF_MESSAGE: &[u8] = b"elf-ok\n";

/// Why an ELF image was rejected. Every class is a spawn-time
/// `-EINVAL` with an `[RT-ELF-REJECT]` record; no frames are
/// claimed and init survives. Validation order is fixed so a
/// malformed image always reports the same first class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElfError {
    /// Shorter than an ELF64 header, or above the file cap.
    Size,
    /// Missing `\x7fELF` magic.
    Magic,
    /// EI_CLASS is not ELFCLASS64.
    Class,
    /// EI_DATA is not little-endian.
    Data,
    /// EI_VERSION / e_version / EI_OSABI / e_flags unsupported.
    Version,
    /// e_type is not ET_EXEC (PIE/shared objects rejected).
    Type,
    /// e_machine is not EM_X86_64.
    Machine,
    /// Program-header table bounds, entry size or count.
    Phdr,
    /// Non-PT_LOAD header other than PT_NULL (no PT_INTERP or
    /// PT_DYNAMIC: static images only), or no PT_LOAD at all.
    PhdrType,
    /// More PT_LOAD segments than the cap.
    Segments,
    /// Segment field violation: flags outside R/W/X, missing
    /// read, filesz above memsz, zero memsz, file range past
    /// the image, bad p_align or alignment congruence.
    Segment,
    /// Writable and executable segment (W^X violation).
    Wx,
    /// Two PT_LOAD memory ranges overlap.
    Overlap,
    /// Entry point outside the file-backed part of an
    /// executable segment.
    Entry,
    /// Segment outside the user window, overlapping the
    /// guard/stack pages or the reserved data-page slots,
    /// or two segments sharing a page with different flags.
    Placement,
    /// Mapped memory, segment pages or the resulting frame
    /// claim above the per-process quota (AD-07). The one
    /// `-ENOMEM` rejection; every other class is `-EINVAL`.
    Quota,
}

impl ElfError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Size => "size",
            Self::Magic => "magic",
            Self::Class => "class",
            Self::Data => "data",
            Self::Version => "version",
            Self::Type => "type",
            Self::Machine => "machine",
            Self::Phdr => "phdr",
            Self::PhdrType => "phdr-type",
            Self::Segments => "segments",
            Self::Segment => "segment",
            Self::Wx => "wx",
            Self::Overlap => "overlap",
            Self::Entry => "entry",
            Self::Placement => "placement",
            Self::Quota => "quota",
        }
    }

    /// Spawn errno for this class: quota is `-ENOMEM`,
    /// every other rejection is `-EINVAL`.
    pub const fn errno(self) -> i64 {
        match self {
            Self::Quota => ENOMEM,
            _ => EINVAL,
        }
    }
}

/// One validated PT_LOAD segment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ElfSegment {
    pub offset: u64,
    pub vaddr: u64,
    pub filesz: u64,
    pub memsz: u64,
    /// PF_R=4, PF_W=2, PF_X=1; only R, RX and RW survive.
    pub flags: u32,
}

/// A validated ELF64 image: entry point plus PT_LOAD segments
/// in program-header order. Entry ABI v1 (versioned with this
/// loader): rsp = STACK_TOP, rdi = pid, rsi = process magic,
/// no argv/envp/auxv on the stack; other registers zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ElfImage {
    pub entry: u64,
    pub segments: [Option<ElfSegment>; ELF_MAX_SEGMENTS],
    pub segment_count: usize,
    /// PERF-08 (ADR-104): distinct segment pages, computed
    /// once by `parse_elf`. `page_count`/`child_frames` and
    /// the quota check used to rescan every segment page
    /// (quadratic via `page_at`) on each call.
    pub pages: u64,
}

impl ElfImage {
    #[allow(dead_code)]
    pub fn filesz_total(&self) -> u64 {
        self.segments
            .iter()
            .filter_map(|segment| *segment)
            .map(|segment| segment.filesz)
            .sum()
    }

    #[allow(dead_code)]
    pub fn memsz_total(&self) -> u64 {
        self.segments
            .iter()
            .filter_map(|segment| *segment)
            .map(|segment| segment.memsz)
            .sum()
    }

    /// Distinct pages the segments cover (AD-07): a
    /// multi-page segment contributes every page it spans,
    /// a page shared by two segments counts once.
    pub fn page_count(&self) -> u64 {
        self.pages
    }

    /// Every distinct segment page as (page base VA,
    /// flags) in segment order, computed in one pass
    /// (PERF-08): the guest leaf plan used to call
    /// `page_at(index)` per page, rescanning all earlier
    /// segments each time. Slots past `pages` are zero.
    pub fn page_plan(&self) -> [(u64, u32); ELF_QUOTA_PAGES as usize] {
        let mut plan = [(0u64, 0u32); ELF_QUOTA_PAGES as usize];
        let mut count = 0usize;
        for (position, segment) in self
            .segments
            .iter()
            .filter_map(|segment| *segment)
            .enumerate()
        {
            let first = segment.vaddr & !0xfff;
            let last = (segment.vaddr + segment.memsz - 1) & !0xfff;
            let mut page = first;
            loop {
                if !elf_page_seen_before(&self.segments, position, page) && count < plan.len() {
                    plan[count] = (page, segment.flags);
                    count += 1;
                }
                if page == last {
                    break;
                }
                page += 4096;
            }
        }
        plan
    }

    /// True when segment file bytes cover every byte of
    /// `page` (PERF-08): the guest segment copy then
    /// overwrites the whole claimed frame, so pre-zeroing
    /// it is redundant. Partial pages (bss tail, segment
    /// edges) still need the zero for the uncovered part,
    /// so this is exact-cover only, never approximate.
    pub fn page_fully_file_backed(&self, page: u64) -> bool {
        self.segments
            .iter()
            .filter_map(|segment| *segment)
            .any(|segment| segment.vaddr <= page && page + 4096 <= segment.vaddr + segment.filesz)
    }

    /// The `index`-th distinct segment page as
    /// (page base VA, segment flags), in segment order.
    /// The guest claims and maps exactly these pages.
    pub fn page_at(&self, index: u64) -> Option<(u64, u32)> {
        let mut seen = 0u64;
        for (position, segment) in self
            .segments
            .iter()
            .filter_map(|segment| *segment)
            .enumerate()
        {
            let first = segment.vaddr & !0xfff;
            let last = (segment.vaddr + segment.memsz - 1) & !0xfff;
            let mut page = first;
            loop {
                if !elf_page_seen_before(&self.segments, position, page) {
                    if seen == index {
                        return Some((page, segment.flags));
                    }
                    seen += 1;
                }
                if page == last {
                    break;
                }
                page += 4096;
            }
        }
        None
    }

    /// Buddy frames this image's child claims (AD-07
    /// proportional allocation): page tables + stack +
    /// the data page when no segment covers it + distinct
    /// segment pages. Quota-checked in `parse_elf`.
    pub fn child_frames(&self) -> u64 {
        let data_covered = self
            .segments
            .iter()
            .filter_map(|segment| *segment)
            .any(|segment| {
                segment.vaddr & !0xfff <= DATA_VA
                    && DATA_VA <= (segment.vaddr + segment.memsz - 1) & !0xfff
            });
        PROCESS_TABLE_FRAMES + PROCESS_STACK_FRAMES + u64::from(!data_covered) + self.page_count()
    }
}

/// True when an earlier segment (program-header order)
/// already covers `page`, so distinct-page accounting
/// counts a shared page once, under the first segment's
/// flags (a flags conflict is a placement rejection).
fn elf_page_seen_before(
    segments: &[Option<ElfSegment>; ELF_MAX_SEGMENTS],
    current_position: usize,
    page: u64,
) -> bool {
    for segment in segments
        .iter()
        .filter_map(|segment| *segment)
        .take(current_position)
    {
        if segment.vaddr & !0xfff <= page && page <= (segment.vaddr + segment.memsz - 1) & !0xfff {
            return true;
        }
    }
    false
}

fn elf_page_count(segments: &[Option<ElfSegment>; ELF_MAX_SEGMENTS], segment_count: usize) -> u64 {
    let image = ElfImage {
        entry: 0,
        segments: *segments,
        segment_count,
        pages: 0,
    };
    let mut count = 0u64;
    while image.page_at(count).is_some() {
        count += 1;
    }
    count
}

fn elf_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn elf_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn elf_u64(bytes: &[u8], offset: usize) -> u64 {
    let mut value = [0u8; 8];
    value.copy_from_slice(&bytes[offset..offset + 8]);
    u64::from_le_bytes(value)
}

/// Parse and validate a static, non-PIE ELF64 x86-64 image.
/// Pure and allocation-free: the guest claims exactly the
/// distinct segment pages (plus tables, stack and the data
/// page), copies each segment's file bytes into the claimed
/// frames and zeroes the memsz tail (bss). Validation order
/// is fixed: header classes, per-segment classes, quota,
/// overlap, placement, entry -- so an over-quota image is
/// classed `quota` even when its span would also fail
/// placement, and no rejection claims a frame.
pub fn parse_elf(bytes: &[u8]) -> Result<ElfImage, ElfError> {
    if bytes.len() < 64 || bytes.len() > ELF_MAX_FILE_BYTES {
        return Err(ElfError::Size);
    }
    if bytes[0..4] != [0x7f, b'E', b'L', b'F'] {
        return Err(ElfError::Magic);
    }
    if bytes[4] != 2 {
        return Err(ElfError::Class);
    }
    if bytes[5] != 1 {
        return Err(ElfError::Data);
    }
    if bytes[6] != 1 || bytes[7] != 0 || elf_u32(bytes, 20) != 1 || elf_u32(bytes, 48) != 0 {
        return Err(ElfError::Version);
    }
    if elf_u16(bytes, 16) != 2 {
        return Err(ElfError::Type);
    }
    if elf_u16(bytes, 18) != 62 {
        return Err(ElfError::Machine);
    }
    let entry = elf_u64(bytes, 24);
    let phoff = elf_u64(bytes, 32);
    let ehsize = elf_u16(bytes, 52);
    let phentsize = elf_u16(bytes, 54);
    let phnum = elf_u16(bytes, 56) as usize;
    if ehsize != 64 || phentsize != 56 || phnum == 0 || phnum > ELF_MAX_PHDRS {
        return Err(ElfError::Phdr);
    }
    let phdr_end = phoff
        .checked_add((phnum as u64) * 56)
        .ok_or(ElfError::Phdr)?;
    if phoff < 64 || phdr_end > bytes.len() as u64 {
        return Err(ElfError::Phdr);
    }
    let mut segments: [Option<ElfSegment>; ELF_MAX_SEGMENTS] = [None; ELF_MAX_SEGMENTS];
    let mut segment_count = 0usize;
    let mut mem_total = 0u64;
    for index in 0..phnum {
        let base = phoff as usize + index * 56;
        let p_type = elf_u32(bytes, base);
        if p_type == 0 {
            continue; // PT_NULL: ignored, documented.
        }
        if p_type != 1 {
            return Err(ElfError::PhdrType);
        }
        if segment_count >= ELF_MAX_SEGMENTS {
            return Err(ElfError::Segments);
        }
        let segment = ElfSegment {
            flags: elf_u32(bytes, base + 4),
            offset: elf_u64(bytes, base + 8),
            vaddr: elf_u64(bytes, base + 16),
            filesz: elf_u64(bytes, base + 32),
            memsz: elf_u64(bytes, base + 40),
        };
        let align = elf_u64(bytes, base + 48);
        if segment.flags & !0x7 != 0 || segment.flags & 0x4 == 0 {
            return Err(ElfError::Segment);
        }
        if segment.flags & 0x3 == 0x3 {
            return Err(ElfError::Wx);
        }
        if segment.memsz == 0 || segment.filesz > segment.memsz {
            return Err(ElfError::Segment);
        }
        let file_end = segment
            .offset
            .checked_add(segment.filesz)
            .ok_or(ElfError::Segment)?;
        if file_end > bytes.len() as u64 {
            return Err(ElfError::Segment);
        }
        if segment.vaddr.checked_add(segment.memsz).is_none() {
            return Err(ElfError::Segment);
        }
        if align > 4096 || (align > 1 && !align.is_power_of_two()) {
            return Err(ElfError::Segment);
        }
        if align > 1 && segment.vaddr % align != segment.offset % align {
            return Err(ElfError::Segment);
        }
        mem_total = mem_total.saturating_add(segment.memsz);
        segments[segment_count] = Some(segment);
        segment_count += 1;
    }
    if segment_count == 0 {
        return Err(ElfError::PhdrType);
    }
    // AD-07 per-process quota, before overlap/placement:
    // mapped bytes, distinct pages and the proportional
    // frame claim must all fit, or the spawn is a classed
    // `-ENOMEM` with no frame claimed.
    let candidate = ElfImage {
        entry,
        segments,
        segment_count,
        pages: elf_page_count(&segments, segment_count),
    };
    if mem_total > ELF_QUOTA_MEM_BYTES
        || candidate.page_count() > ELF_QUOTA_PAGES
        || candidate.child_frames() > PROCESS_FRAME_QUOTA
    {
        return Err(ElfError::Quota);
    }
    for left in 0..segment_count {
        for right in left + 1..segment_count {
            let a = segments[left].unwrap();
            let b = segments[right].unwrap();
            if a.vaddr < b.vaddr + b.memsz && b.vaddr < a.vaddr + a.memsz {
                return Err(ElfError::Overlap);
            }
        }
    }
    for segment in segments.iter().filter_map(|segment| *segment) {
        let end = segment.vaddr + segment.memsz;
        // AD-07 placement: anywhere in the user window
        // except the guard/stack pages, which stay the
        // loader's, and except the first 16 data-page
        // bytes (the reserved magic/pid slots the guest
        // writes after loading). A segment may span many
        // pages; W^X was already enforced per segment.
        let placed = segment.vaddr >= WINDOW_BASE
            && end <= WINDOW_END
            && (end <= GUARD_VA || segment.vaddr >= STACK_TOP)
            && (end <= DATA_VA || segment.vaddr >= DATA_VA + 16)
            && (segment.flags & 0x1 == 0 || end <= DATA_VA || segment.vaddr >= GUARD_VA);
        if !placed {
            return Err(ElfError::Placement);
        }
    }
    // Two segments sharing a page must agree on its flags:
    // one leaf carries one permission set, so a conflict
    // is a placement rejection, never a silent widening.
    for left in 0..segment_count {
        for right in left + 1..segment_count {
            let a = segments[left].unwrap();
            let b = segments[right].unwrap();
            let a_first = a.vaddr & !0xfff;
            let a_last = (a.vaddr + a.memsz - 1) & !0xfff;
            let b_first = b.vaddr & !0xfff;
            let b_last = (b.vaddr + b.memsz - 1) & !0xfff;
            if a_first <= b_last && b_first <= a_last && a.flags != b.flags {
                return Err(ElfError::Placement);
            }
        }
    }
    let entry_ok = segments
        .iter()
        .filter_map(|segment| *segment)
        .any(|segment| {
            segment.flags & 0x1 != 0
                && entry >= segment.vaddr
                && entry < segment.vaddr + segment.filesz
        });
    if !entry_ok {
        return Err(ElfError::Entry);
    }
    Ok(candidate)
}

/// Embedded ELF image table: image id to file bytes. The
/// workload source is the assembly documented in ADR-089
/// (getpid verified, RW-segment magic and bss verified,
/// console write of `elf-ok\n`, exit 42 computed); the bytes
/// below are that program in a hand-laid-out ELF64 container
/// (RX text at CODE_VA, RW data at DATA_VA + 0x200), checked
/// with readelf at authoring time. The malformed twin differs
/// only in its text segment flags (RWX).
pub fn elf_image_bytes(image: u64) -> Option<&'static [u8]> {
    match image {
        IMAGE_ELF => Some(&ELF_WORKLOAD_IMAGE),
        IMAGE_ELF_MALFORMED => Some(&ELF_MALFORMED_IMAGE),
        IMAGE_ELF_QUOTA => Some(&ELF_QUOTA_IMAGE),
        // IMAGE_HELLO/IMAGE_INIT bytes are built by the
        // userspace workspace and embedded by the kernel
        // build; the guest resolves them beside this
        // table so this model stays host-testable.
        _ => None,
    }
}

/// Valid embedded ELF64 workload (image 6), 535 bytes.
pub static ELF_WORKLOAD_IMAGE: [u8; 535] = [
    0x7f, 0x45, 0x4c, 0x46, 0x02, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x02, 0x00, 0x3e, 0x00, 0x01, 0x00, 0x00, 0x00, 0xb0, 0x00, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x40, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x40, 0x00, 0x38, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x3b, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x3b, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00, 0x00,
    0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x12, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x12, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00, 0x17, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x48, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x48, 0x39, 0x34, 0x25, 0x00, 0x10, 0x40, 0x00, 0x75, 0x7f, 0x48, 0x39, 0x3c, 0x25, 0x08, 0x10,
    0x40, 0x00, 0x75, 0x75, 0x49, 0x89, 0xfd, 0xb8, 0x03, 0x00, 0x00, 0x00, 0xcd, 0x80, 0x4c, 0x39,
    0xe8, 0x75, 0x66, 0x48, 0xb8, 0x46, 0x4c, 0x45, 0x53, 0x4f, 0x52, 0x59, 0x5a, 0x48, 0x39, 0x04,
    0x25, 0x00, 0x12, 0x40, 0x00, 0x75, 0x52, 0x48, 0x83, 0x3c, 0x25, 0x40, 0x12, 0x40, 0x00, 0x00,
    0x75, 0x47, 0x4c, 0x89, 0x2c, 0x25, 0x40, 0x12, 0x40, 0x00, 0x4c, 0x39, 0x2c, 0x25, 0x40, 0x12,
    0x40, 0x00, 0x75, 0x35, 0xb8, 0x01, 0x00, 0x00, 0x00, 0xbf, 0x10, 0x12, 0x40, 0x00, 0xbe, 0x07,
    0x00, 0x00, 0x00, 0xcd, 0x80, 0x48, 0x83, 0xf8, 0x07, 0x75, 0x1e, 0x31, 0xc0, 0xb9, 0x01, 0x00,
    0x00, 0x00, 0x48, 0x01, 0xc8, 0x48, 0xff, 0xc1, 0x48, 0x83, 0xf9, 0x09, 0x75, 0xf4, 0x48, 0x83,
    0xc0, 0x06, 0x48, 0x89, 0xc7, 0x31, 0xc0, 0xcd, 0x80, 0x0f, 0x0b, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x46, 0x4c, 0x45, 0x53, 0x4f, 0x52, 0x59, 0x5a, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x65, 0x6c, 0x66, 0x2d, 0x6f, 0x6b, 0x0a,
];

/// Malformed twin (image 7): text segment flags RWX.
pub static ELF_MALFORMED_IMAGE: [u8; 535] = [
    0x7f, 0x45, 0x4c, 0x46, 0x02, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x02, 0x00, 0x3e, 0x00, 0x01, 0x00, 0x00, 0x00, 0xb0, 0x00, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x40, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x40, 0x00, 0x38, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x07, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x3b, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x3b, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00, 0x00,
    0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x12, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x12, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00, 0x17, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x48, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x48, 0x39, 0x34, 0x25, 0x00, 0x10, 0x40, 0x00, 0x75, 0x7f, 0x48, 0x39, 0x3c, 0x25, 0x08, 0x10,
    0x40, 0x00, 0x75, 0x75, 0x49, 0x89, 0xfd, 0xb8, 0x03, 0x00, 0x00, 0x00, 0xcd, 0x80, 0x4c, 0x39,
    0xe8, 0x75, 0x66, 0x48, 0xb8, 0x46, 0x4c, 0x45, 0x53, 0x4f, 0x52, 0x59, 0x5a, 0x48, 0x39, 0x04,
    0x25, 0x00, 0x12, 0x40, 0x00, 0x75, 0x52, 0x48, 0x83, 0x3c, 0x25, 0x40, 0x12, 0x40, 0x00, 0x00,
    0x75, 0x47, 0x4c, 0x89, 0x2c, 0x25, 0x40, 0x12, 0x40, 0x00, 0x4c, 0x39, 0x2c, 0x25, 0x40, 0x12,
    0x40, 0x00, 0x75, 0x35, 0xb8, 0x01, 0x00, 0x00, 0x00, 0xbf, 0x10, 0x12, 0x40, 0x00, 0xbe, 0x07,
    0x00, 0x00, 0x00, 0xcd, 0x80, 0x48, 0x83, 0xf8, 0x07, 0x75, 0x1e, 0x31, 0xc0, 0xb9, 0x01, 0x00,
    0x00, 0x00, 0x48, 0x01, 0xc8, 0x48, 0xff, 0xc1, 0x48, 0x83, 0xf9, 0x09, 0x75, 0xf4, 0x48, 0x83,
    0xc0, 0x06, 0x48, 0x89, 0xc7, 0x31, 0xc0, 0xcd, 0x80, 0x0f, 0x0b, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x46, 0x4c, 0x45, 0x53, 0x4f, 0x52, 0x59, 0x5a, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x65, 0x6c, 0x66, 0x2d, 0x6f, 0x6b, 0x0a,
];

/// Over-quota twin (image 12, AD-07): one RX segment at
/// 0x410000 claiming 70,000 mapped bytes against the
/// 69,632-byte per-process quota (USR-05 raised it). Spawn must reject it
/// classed `quota` (`-ENOMEM`) before any frame claim;
/// init survives and spawns the Rust hello program next.
pub static ELF_QUOTA_IMAGE: [u8; 192] = [
    0x7f, 0x45, 0x4c, 0x46, 0x02, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x02, 0x00, 0x3e, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x41, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x40, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x40, 0x00, 0x38, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00, 0xb0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x41, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x41, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x70, 0x11, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x31, 0xc0, 0x31, 0xff, 0xcd, 0x80, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];
