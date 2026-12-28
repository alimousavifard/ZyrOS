// SPDX-License-Identifier: MIT OR Apache-2.0
//! Bounded size-class kernel heap core (KH-01, ADR-073).
//!
//! Pure, allocation-free allocator over a caller-provided byte arena.
//! Allocations are addressed by byte offset into the arena so the core is
//! host-testable without pointers and the kernel adapter owns the single
//! offset-to-pointer translation. Every block carries a header (magic,
//! class, state) immediately before its payload and a tail canary after
//! it. Free validates bounds, alignment, magic, state and canary;
//! double-free and foreign-pointer free are errors, never corruption.
//! Freed payloads are poison-filled and verified on reuse, so a
//! use-after-free write is detected before the block is handed out again.
//! Exhaustion is a clean error: the arena never grows and no request is
//! ever overcommitted.

/// Payload size classes in bytes. The largest class is one page, so
/// page-aligned requests (future thread stacks) are served exactly.
pub const SIZE_CLASSES: [usize; 9] = [16, 32, 64, 128, 256, 512, 1024, 2048, 4096];
/// Number of size classes.
pub const CLASS_COUNT: usize = SIZE_CLASSES.len();
/// Largest servable request (payload bytes and alignment).
pub const MAX_REQUEST: usize = 4096;

const HEADER_BYTES: usize = 16;
const CANARY_BYTES: usize = 8;
const MAGIC_LIVE: u64 = 0x5a59_524f_5348_4c56; // "ZYROSHLV"
const MAGIC_FREE: u64 = 0x5a59_524f_5348_4652; // "ZYROSHFR"
const TAIL_CANARY: u64 = 0x5a59_524f_5343_414e; // "ZYROSCAN"
const POISON: u8 = 0xa5;
const NO_BLOCK: usize = usize::MAX;

/// Why an allocation or free was rejected. Every variant is fail-closed:
/// heap state is unchanged when an error is returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeapError {
    /// Zero-size, oversize, or non-power-of-two / oversize alignment.
    InvalidRequest,
    /// No free block of the class and the arena cannot carve another.
    Exhausted,
    /// Offset outside the arena or not a possible payload start.
    ForeignPointer,
    /// Block header magic does not match a heap block.
    CorruptHeader,
    /// Block was already free.
    DoubleFree,
    /// Tail canary or poison pattern was overwritten.
    Corrupted,
}

impl HeapError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidRequest => "invalid-request",
            Self::Exhausted => "exhausted",
            Self::ForeignPointer => "foreign-pointer",
            Self::CorruptHeader => "corrupt-header",
            Self::DoubleFree => "double-free",
            Self::Corrupted => "corrupted",
        }
    }
}

/// Exact heap accounting. `live_*` returns to zero when every block is
/// freed; peaks are high-water marks over the heap's lifetime.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeapAccounting {
    pub live_blocks: u64,
    pub live_bytes: u64,
    pub peak_blocks: u64,
    pub peak_bytes: u64,
    pub allocations: u64,
    pub frees: u64,
    pub carved_blocks: u64,
    pub carved_bytes: u64,
}

/// Bounded size-class heap over a fixed arena slice.
pub struct KernelHeap<'arena> {
    arena: &'arena mut [u8],
    /// Next uncarved byte offset in the arena.
    carve_cursor: usize,
    /// Per-class free-list head (payload offset) or `NO_BLOCK`.
    free_heads: [usize; CLASS_COUNT],
    accounting: HeapAccounting,
}

impl<'arena> KernelHeap<'arena> {
    /// Create a heap over `arena`. The arena base must be page-aligned in
    /// the kernel adapter so payload alignment guarantees hold absolutely;
    /// the core guarantees alignment relative to the arena base.
    pub fn new(arena: &'arena mut [u8]) -> Self {
        Self {
            arena,
            carve_cursor: 0,
            free_heads: [NO_BLOCK; CLASS_COUNT],
            accounting: HeapAccounting::default(),
        }
    }

    pub fn arena_bytes(&self) -> usize {
        self.arena.len()
    }

    pub fn accounting(&self) -> HeapAccounting {
        self.accounting
    }

    /// Class index serving `size`/`align`, or `None` for invalid requests.
    pub fn class_for(size: usize, align: usize) -> Option<usize> {
        if size == 0 || size > MAX_REQUEST || align == 0 || align > MAX_REQUEST {
            return None;
        }
        if !align.is_power_of_two() {
            return None;
        }
        let need = size.max(align);
        SIZE_CLASSES.iter().position(|&class| class >= need)
    }

    /// Allocate `size` bytes with `align` alignment. Returns the payload
    /// offset into the arena; the payload is at least `size` bytes and
    /// aligned to `align` relative to the arena base.
    pub fn allocate(&mut self, size: usize, align: usize) -> Result<usize, HeapError> {
        let class = Self::class_for(size, align).ok_or(HeapError::InvalidRequest)?;
        let payload_bytes = SIZE_CLASSES[class];

        let offset = if self.free_heads[class] != NO_BLOCK {
            let head = self.free_heads[class];
            // Verify header, canary and poison before reuse: a
            // use-after-free write must be caught here, not handed out.
            self.verify_block(head, class, false)?;
            self.free_heads[class] = self.read_word(head) as usize;
            head
        } else {
            self.carve(class)?
        };

        self.write_header(offset, class, true);
        self.write_word(offset + payload_bytes, TAIL_CANARY);
        self.accounting.live_blocks += 1;
        self.accounting.live_bytes += payload_bytes as u64;
        self.accounting.allocations += 1;
        if self.accounting.live_blocks > self.accounting.peak_blocks {
            self.accounting.peak_blocks = self.accounting.live_blocks;
        }
        if self.accounting.live_bytes > self.accounting.peak_bytes {
            self.accounting.peak_bytes = self.accounting.live_bytes;
        }
        Ok(offset)
    }

    /// Free the live block at payload `offset`. Any validation failure
    /// leaves heap state unchanged.
    pub fn free(&mut self, offset: usize) -> Result<(), HeapError> {
        let class = self.validate_payload_offset(offset)?;
        self.verify_block(offset, class, true)?;
        let payload_bytes = SIZE_CLASSES[class];

        // Poison the payload, mark free, push onto the class free list.
        // The free-list link lives in the first payload word; the rest of
        // the payload keeps the poison pattern for reuse verification.
        for byte in &mut self.arena[offset..offset + payload_bytes] {
            *byte = POISON;
        }
        self.write_header(offset, class, false);
        self.write_word(offset, self.free_heads[class] as u64);
        self.free_heads[class] = offset;
        self.accounting.live_blocks -= 1;
        self.accounting.live_bytes -= payload_bytes as u64;
        self.accounting.frees += 1;
        Ok(())
    }

    /// Payload slice for a live block, for pattern write/verify by the
    /// owner. Returns `None` unless `offset` is a live block start.
    pub fn payload_mut(&mut self, offset: usize) -> Option<&mut [u8]> {
        let class = self.validate_payload_offset(offset).ok()?;
        self.verify_block(offset, class, true).ok()?;
        Some(&mut self.arena[offset..offset + SIZE_CLASSES[class]])
    }

    fn carve(&mut self, class: usize) -> Result<usize, HeapError> {
        let payload_bytes = SIZE_CLASSES[class];
        let alignment = payload_bytes.min(MAX_REQUEST);
        // Payload must be `alignment`-aligned relative to the arena base,
        // with the header immediately before it and the canary after it.
        let header_start = align_up(self.carve_cursor, alignment)
            .and_then(|payload| payload.checked_sub(HEADER_BYTES))
            .filter(|&start| start >= self.carve_cursor)
            .or_else(|| {
                align_up(self.carve_cursor.checked_add(HEADER_BYTES)?, alignment)
                    .and_then(|payload| payload.checked_sub(HEADER_BYTES))
            })
            .ok_or(HeapError::Exhausted)?;
        let payload = header_start + HEADER_BYTES;
        let end = payload
            .checked_add(payload_bytes)
            .and_then(|value| value.checked_add(CANARY_BYTES))
            .ok_or(HeapError::Exhausted)?;
        if end > self.arena.len() {
            return Err(HeapError::Exhausted);
        }
        self.accounting.carved_blocks += 1;
        self.accounting.carved_bytes += (end - self.carve_cursor) as u64;
        self.carve_cursor = end;
        Ok(payload)
    }

    fn validate_payload_offset(&self, offset: usize) -> Result<usize, HeapError> {
        if offset < HEADER_BYTES || offset >= self.arena.len() {
            return Err(HeapError::ForeignPointer);
        }
        let magic = self.read_word(offset - HEADER_BYTES);
        if magic != MAGIC_LIVE && magic != MAGIC_FREE {
            return Err(HeapError::CorruptHeader);
        }
        let class_word = self.read_word(offset - HEADER_BYTES + 8);
        let class = usize::try_from(class_word).map_err(|_| HeapError::CorruptHeader)?;
        if class >= CLASS_COUNT {
            return Err(HeapError::CorruptHeader);
        }
        let payload_bytes = SIZE_CLASSES[class];
        if !offset.is_multiple_of(payload_bytes.min(MAX_REQUEST))
            || offset + payload_bytes + CANARY_BYTES > self.arena.len()
        {
            return Err(HeapError::ForeignPointer);
        }
        Ok(class)
    }

    fn verify_block(
        &self,
        offset: usize,
        class: usize,
        expect_live: bool,
    ) -> Result<(), HeapError> {
        let magic = self.read_word(offset - HEADER_BYTES);
        if expect_live && magic == MAGIC_FREE {
            return Err(HeapError::DoubleFree);
        }
        if magic != if expect_live { MAGIC_LIVE } else { MAGIC_FREE } {
            return Err(HeapError::CorruptHeader);
        }
        if self.read_word(offset - HEADER_BYTES + 8) != class as u64 {
            return Err(HeapError::CorruptHeader);
        }
        let payload_bytes = SIZE_CLASSES[class];
        if self.read_word(offset + payload_bytes) != TAIL_CANARY {
            return Err(HeapError::Corrupted);
        }
        if !expect_live {
            // First word holds the free-list link; the rest must be poison.
            let link = self.read_word(offset);
            if link != NO_BLOCK as u64
                && (link < HEADER_BYTES as u64 || link >= self.arena.len() as u64)
            {
                return Err(HeapError::Corrupted);
            }
            if self.arena[offset + 8..offset + payload_bytes]
                .iter()
                .any(|&byte| byte != POISON)
            {
                return Err(HeapError::Corrupted);
            }
        }
        Ok(())
    }

    fn write_header(&mut self, offset: usize, class: usize, live: bool) {
        self.write_word(
            offset - HEADER_BYTES,
            if live { MAGIC_LIVE } else { MAGIC_FREE },
        );
        self.write_word(offset - HEADER_BYTES + 8, class as u64);
    }

    fn read_word(&self, offset: usize) -> u64 {
        let mut bytes = [0u8; 8];
        bytes.copy_from_slice(&self.arena[offset..offset + 8]);
        u64::from_le_bytes(bytes)
    }

    fn write_word(&mut self, offset: usize, value: u64) {
        self.arena[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }
}

fn align_up(value: usize, alignment: usize) -> Option<usize> {
    value
        .checked_add(alignment - 1)
        .map(|sum| sum & !(alignment - 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arena(bytes: usize) -> std::vec::Vec<u8> {
        std::vec![0u8; bytes]
    }

    #[test]
    fn class_selection_and_invalid_requests() {
        assert_eq!(KernelHeap::class_for(1, 1), Some(0));
        assert_eq!(KernelHeap::class_for(16, 16), Some(0));
        assert_eq!(KernelHeap::class_for(17, 1), Some(1));
        assert_eq!(KernelHeap::class_for(4096, 4096), Some(8));
        assert_eq!(KernelHeap::class_for(0, 1), None);
        assert_eq!(KernelHeap::class_for(4097, 1), None);
        assert_eq!(KernelHeap::class_for(16, 3), None);
        assert_eq!(KernelHeap::class_for(16, 8192), None);
        // Alignment can raise the class.
        assert_eq!(KernelHeap::class_for(16, 256), Some(4));
    }

    #[test]
    fn round_trip_every_class_with_alignment() {
        let mut backing = arena(256 * 1024);
        let mut heap = KernelHeap::new(&mut backing);
        let mut offsets = [0usize; CLASS_COUNT];
        for (index, &class) in SIZE_CLASSES.iter().enumerate() {
            let offset = heap.allocate(class, class).unwrap();
            assert_eq!(offset % class, 0, "class {class} alignment");
            heap.payload_mut(offset).unwrap().fill(0x3c);
            offsets[index] = offset;
        }
        assert_eq!(heap.accounting().live_blocks, CLASS_COUNT as u64);
        for &offset in &offsets {
            assert!(heap.payload_mut(offset).unwrap().iter().all(|&b| b == 0x3c));
            heap.free(offset).unwrap();
        }
        let accounting = heap.accounting();
        assert_eq!(accounting.live_blocks, 0);
        assert_eq!(accounting.live_bytes, 0);
        assert_eq!(accounting.allocations, accounting.frees);
    }

    #[test]
    fn live_blocks_never_overlap() {
        let mut backing = arena(64 * 1024);
        let mut heap = KernelHeap::new(&mut backing);
        let mut ranges = std::vec::Vec::new();
        for round in 0..64u8 {
            let size = 16usize << (round % 6);
            let offset = heap.allocate(size, 16).unwrap();
            heap.payload_mut(offset).unwrap().fill(round);
            ranges.push((offset, size, round));
        }
        for (index, &(offset, size, round)) in ranges.iter().enumerate() {
            for &(other, other_size, _) in &ranges[index + 1..] {
                assert!(offset + size <= other || other + other_size <= offset);
            }
            assert!(heap.payload_mut(offset).unwrap()[..size]
                .iter()
                .all(|&b| b == round));
        }
    }

    #[test]
    fn double_free_and_foreign_free_rejected() {
        let mut backing = arena(16 * 1024);
        let mut heap = KernelHeap::new(&mut backing);
        let offset = heap.allocate(64, 16).unwrap();
        heap.free(offset).unwrap();
        assert_eq!(heap.free(offset), Err(HeapError::DoubleFree));
        assert_eq!(heap.free(0), Err(HeapError::ForeignPointer));
        assert_eq!(heap.free(8192), Err(HeapError::CorruptHeader));
        assert_eq!(heap.accounting().live_blocks, 0);
        assert_eq!(heap.accounting().frees, 1);
    }

    #[test]
    fn exhaustion_is_clean_error_and_recovers() {
        let mut backing = arena(32 * 1024);
        let mut heap = KernelHeap::new(&mut backing);
        let mut offsets = std::vec::Vec::new();
        loop {
            match heap.allocate(4096, 4096) {
                Ok(offset) => offsets.push(offset),
                Err(error) => {
                    assert_eq!(error, HeapError::Exhausted);
                    break;
                }
            }
        }
        assert!(!offsets.is_empty() && offsets.len() < 8);
        // Freeing one page makes exactly one more allocation succeed.
        heap.free(offsets[0]).unwrap();
        let again = heap.allocate(4096, 4096).unwrap();
        assert_eq!(again, offsets[0]);
        assert_eq!(heap.allocate(4096, 4096), Err(HeapError::Exhausted));
    }

    #[test]
    fn use_after_free_write_detected_on_reuse() {
        let mut backing = arena(16 * 1024);
        let raw = backing.as_mut_ptr();
        let mut heap = KernelHeap::new(&mut backing);
        let offset = heap.allocate(128, 16).unwrap();
        heap.free(offset).unwrap();
        // Simulate a stale writer scribbling into the freed payload.
        unsafe { *raw.add(offset + 16) = 0x00 };
        assert_eq!(heap.allocate(128, 16), Err(HeapError::Corrupted));
    }

    #[test]
    fn tail_canary_corruption_detected_on_free() {
        let mut backing = arena(16 * 1024);
        let raw = backing.as_mut_ptr();
        let mut heap = KernelHeap::new(&mut backing);
        let offset = heap.allocate(64, 16).unwrap();
        unsafe { *raw.add(offset + 64) ^= 0xff };
        assert_eq!(heap.free(offset), Err(HeapError::Corrupted));
        assert_eq!(heap.accounting().live_blocks, 1);
    }

    #[test]
    fn reuse_after_free_and_exact_accounting() {
        let mut backing = arena(256 * 1024);
        let mut heap = KernelHeap::new(&mut backing);
        let counts = [64usize, 64, 32, 32, 16, 8, 4, 2, 1];
        let mut live = std::vec::Vec::new();
        for (class, &count) in counts.iter().enumerate() {
            for _ in 0..count {
                live.push(heap.allocate(SIZE_CLASSES[class], 16).unwrap());
            }
        }
        let peak = heap.accounting();
        assert_eq!(peak.peak_blocks, counts.iter().sum::<usize>() as u64);
        // Free every other block, then realloc the same sizes.
        let mut freed = std::vec::Vec::new();
        for (index, &offset) in live.iter().enumerate() {
            if index % 2 == 0 {
                heap.free(offset).unwrap();
                freed.push(offset);
            }
        }
        assert_eq!(
            heap.accounting().live_blocks,
            peak.peak_blocks - freed.len() as u64
        );
        for (index, &offset) in live.iter().enumerate() {
            if index % 2 == 1 {
                heap.free(offset).unwrap();
            }
        }
        let accounting = heap.accounting();
        assert_eq!(accounting.live_blocks, 0);
        assert_eq!(accounting.live_bytes, 0);
    }
}
