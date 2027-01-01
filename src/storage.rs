// SPDX-License-Identifier: MIT OR Apache-2.0
//! NV-07/NV-08/FS-01 persistent storage model
//! (ADR-092/093/118): block layer, ramdisk and a
//! deliberately tiny append-slot filesystem.
//!
//! Pure, allocation-free host model, standalone via
//! `rustc --test` (new `MODEL=` CI step; see the prepared
//! `nv07-ci.yml` marker in the package report). The guest
//! adapter owns PCI discovery, legacy virtio-blk port I/O and
//! DMA buffers; this core decides record legality, slot
//! selection, CRC validation and exact request accounting.
//!
//! Filesystem shape: `SLOT_COUNT` fixed 512-byte slots at
//! sectors `0..SLOT_COUNT`. Every state change (boot-counter
//! increment at mount, `write note`) appends one whole record
//! to the next slot with a monotonically increasing sequence
//! number and a CRC-32 over the sector; the device is flushed
//! after each append. Mount scans every slot and the valid
//! record with the highest sequence wins, so a torn write
//! (partial sector, bad CRC) is ignored and the last-good
//! record survives. Slots wrap: the oldest slot is overwritten
//! only after every other slot holds a newer record, so the
//! last-good record is never the slot being written. A record
//! carries the boot counter and the single `note` value
//! (bounded, printable ASCII). FS-01 (ADR-118) adds
//! named objects (small files) inside the same record:
//! a v3 record packs up to `MAX_OBJECTS` name/data
//! entries into the sector tail (bytes 108..512), so
//! every object change is the same crash-safe whole-
//! state append (torn newest falls back to last-good
//! objects, identity, note and boot count together).
//! A record with no objects is still written as v2, so
//! disks that never used objects stay byte-compatible
//! with older kernels; a v3 disk is an intact unknown
//! version to an older kernel, which serves it
//! read-only recovery and never overwrites the newer
//! identity (FIX-02). There are no directories and no
//! multi-sector files: objects share the 404-byte
//! packed region, the honest FS-01 bound. STO-19
//! (ADR-152) adds one multi-sector object: a v4 record
//! carries its descriptor in the packed-region tail and
//! up to `BIG_OBJECT_MAX_CHUNKS` chunk sectors follow
//! the header slot; chunks are written and flushed
//! first, the header record last, so a torn put leaves
//! the previous last-good record (and object) intact.

/// Sector size of the block layer (virtio-blk logical block).
pub const SECTOR_BYTES: usize = 512;
/// Legacy append slots (sectors 0..16): raw disks and
/// pre-STO-18 formatted data partitions, whose journal
/// headers record no capacity, mount with exactly this.
pub const SLOT_COUNT: usize = 16;
/// STO-18 (ADR-151): hard cap on data-partition store
/// slots. Capacity derives from partition size and is
/// recorded in the journal header; scan, format-erase
/// and session budgets stay bounded by this cap.
pub const MAX_SLOT_COUNT: u32 = 1024;

/// STO-18: slot capacity for a data partition of
/// `size_sectors` (two journal header sectors first),
/// bounded by `MAX_SLOT_COUNT`.
pub const fn slot_capacity_for_partition(size_sectors: u64) -> u32 {
    let usable = size_sectors.saturating_sub(2);
    if usable > MAX_SLOT_COUNT as u64 {
        MAX_SLOT_COUNT
    } else {
        usable as u32
    }
}
/// Maximum note length in bytes.
pub const NOTE_MAX_BYTES: usize = 64;
/// Bounded block request queue depth. The guest executes one
/// request at a time (polling completion) through this queue,
/// so submission beyond the depth is a classed refusal, never
/// an unbounded wait.
pub const QUEUE_DEPTH: usize = 4;
/// Baseline DMA frames for up to 256 descriptors. Larger rings use
/// eight queue frames plus one bounce frame. The baseline uses
/// an order-2 virtqueue (4 frames) plus one bounce frame for
/// the request header, data sector and status byte.
pub const DMA_FRAMES: u64 = 5;
/// Record magic, sector bytes 0..8.
pub const RECORD_MAGIC: &[u8; 8] = b"ZYROSFS1";
/// Record format version stored at bytes 8..12. NV-08
/// writes version 2 (adds the persistent node identity at
/// bytes 100..108, formerly zero padding); version 1
/// records from NV-07 disks still decode, with node_id 0
/// meaning "identity not yet generated". FS-01 writes
/// version 3 only when the record carries at least one
/// named object (packed at bytes 108..512, formerly zero
/// padding); an object-free record stays version 2.
pub const RECORD_VERSION: u32 = 2;
/// FS-01 (ADR-118) record version carrying named objects.
pub const RECORD_VERSION_V3: u32 = 3;
/// Byte offset of the packed object region in a v3 sector.
pub const OBJECTS_OFFSET: usize = 108;
/// Packed object region capacity (sector tail).
pub const OBJECT_REGION_BYTES: usize = SECTOR_BYTES - OBJECTS_OFFSET;
/// Maximum named objects in one record.
pub const MAX_OBJECTS: usize = 8;
/// Maximum object name length in bytes.
pub const OBJECT_NAME_MAX_BYTES: usize = 16;
/// Maximum object data length in bytes (the packed
/// region is the tighter bound when objects coexist).
pub const OBJECT_DATA_MAX_BYTES: usize = 192;
/// STO-19 (ADR-152) record version carrying a
/// multi-sector object descriptor in the packed-region
/// tail. Older kernels class it unsupported (FIX-02)
/// and never overwrite it.
pub const RECORD_VERSION_V4: u32 = 4;
/// STO-19: hard cap on chunk sectors per big object.
pub const BIG_OBJECT_MAX_CHUNKS: usize = 8;
/// STO-19: chunk sector header bytes; the rest is data.
pub const CHUNK_HEADER_BYTES: usize = 32;
/// STO-19: payload bytes per chunk sector.
pub const CHUNK_DATA_BYTES: usize = SECTOR_BYTES - CHUNK_HEADER_BYTES;
/// STO-19: maximum multi-sector object length.
pub const BIG_OBJECT_MAX_BYTES: usize = BIG_OBJECT_MAX_CHUNKS * CHUNK_DATA_BYTES;
/// STO-19 chunk sector magic, bytes 0..8.
pub const CHUNK_MAGIC: &[u8; 8] = b"ZYROSOB1";
/// VFS-01 (ADR-154) record version carrying a directory
/// table tail after the small entries and the optional
/// big-object descriptor. Older kernels class it
/// unsupported (FIX-02) and never overwrite it.
pub const RECORD_VERSION_V5: u32 = 5;
/// VFS-01: maximum absolute path length in bytes.
pub const VFS_PATH_MAX_BYTES: usize = 63;
/// VFS-01: maximum path components below the root.
pub const VFS_MAX_DEPTH: usize = 4;
/// VFS-01: maximum persisted directory/file entries.
pub const VFS_MAX_ENTRIES: usize = 12;
/// VFS-01 directory-table marker. It cannot collide
/// with a big-object descriptor name length (<= 16).
pub const VFS_TABLE_MARKER: u8 = 0x56;
/// USR-02 (ADR-155) record version carrying a user
/// table and a file-metadata table after the v5
/// directory table. Older kernels class it
/// unsupported (FIX-02) and never overwrite it.
pub const RECORD_VERSION_V6: u32 = 6;
/// USR-02: maximum persisted users, including the
/// built-in root and operator identities.
pub const MAX_USERS: usize = 6;
/// USR-02: maximum user name length in bytes.
pub const USER_NAME_MAX_BYTES: usize = 16;
/// USR-02 user-table marker after the directory table.
pub const USER_TABLE_MARKER: u8 = 0x55;
/// USR-02: maximum persisted owner/mode entries. The
/// 404-byte packed region is the tighter bound when
/// long paths, users and objects coexist.
pub const MAX_META_ENTRIES: usize = 12;
/// USR-02 metadata-table marker after the user table.
pub const META_TABLE_MARKER: u8 = 0x4d;
/// USR-04 (ADR-158) record version carrying a
/// password table after the metadata table. Older
/// kernels class it unsupported (FIX-02) and never
/// overwrite it, so a downgrade cannot strip or
/// expose credentials.
pub const RECORD_VERSION_V7: u32 = 7;
/// USR-04 password-table marker after the metadata
/// table.
pub const PASSWD_TABLE_MARKER: u8 = 0x50;
/// USR-04 per-user salt length in bytes (64-bit
/// uniqueness per set; the 404-byte record region
/// bounds the table, see ADR-158).
pub const PASSWD_SALT_BYTES: usize = 8;
/// USR-04 stored digest length: the first 16 bytes
/// of the iterated SHA-256 (128-bit preimage
/// bound), so all 6 users can hold a password
/// beside the user/metadata tables.
pub const PASSWD_HASH_BYTES: usize = 16;
/// USR-04 iterated SHA-256 rounds: first round is
/// SHA256(salt || password), each later round is
/// SHA256(digest || salt). Bounded so one verify is
/// a fixed, small kernel cost; raise only with a
/// format-version bump so old records still verify.
pub const PASSWD_ITERATIONS: u32 = 4096;
/// USR-04 password length contract in bytes.
pub const PASSWD_MIN_BYTES: usize = 4;
pub const PASSWD_MAX_BYTES: usize = 64;
/// SVC-02 (ADR-159) record version carrying a
/// service-unit table after the password table.
/// Older kernels class it unsupported (FIX-02) and
/// never overwrite it. A v8 record always carries
/// the password table too (possibly empty, when no
/// password is set yet) so the unit tail offset is
/// unambiguous; v7 keeps its at-least-one-digest
/// form and decodes with zero units.
pub const RECORD_VERSION_V8: u32 = 8;
/// SVC-02 unit-table marker after the password table.
pub const UNIT_TABLE_MARKER: u8 = 0x53;
/// SVC-02: maximum persisted service units. The
/// 404-byte packed region is the tighter bound when
/// objects, users, digests and units coexist.
pub const MAX_UNITS: usize = 4;
/// SVC-02: maximum unit name length in bytes
/// (sanitized like user names, see
/// [`unit_name_is_valid`]).
pub const UNIT_NAME_MAX_BYTES: usize = 12;
/// SVC-02 restart policies: never restart, or
/// restart on a failure exit (nonzero or killed).
pub const UNIT_POLICY_NEVER: u8 = 0;
pub const UNIT_POLICY_ON_FAILURE: u8 = 1;
/// SVC-02: maximum bounded restarts per start.
pub const UNIT_MAX_RESTARTS: u8 = 3;
/// SVC-02 `last_exit` sentinel: the unit never ran.
pub const UNIT_NEVER_RAN: i16 = -1;
/// SVC-02 spawnable image set (fixed grants live in
/// init, never user-controlled): once=1, fault=2,
/// ok=8, waiter=9, hello=11. The kernel validates
/// the define image byte against this set and the
/// record validator rejects any other byte, so a
/// unit can never name an arbitrary image.
pub const UNIT_IMAGES: [u8; 5] = [1, 2, 8, 9, 11];
/// LOG-01 (ADR-160) record version carrying a
/// bounded system-log ring after the unit table.
/// Older kernels class it unsupported (FIX-02) and
/// never overwrite it. A v9 record always carries
/// every earlier tail table (password and unit
/// tables possibly empty) plus at least one log
/// entry, so the log tail offset is unambiguous.
pub const RECORD_VERSION_V9: u32 = 9;
/// LOG-01 log-table marker after the unit table.
pub const LOG_TABLE_MARKER: u8 = 0x4c;
/// LOG-01: ring capacity. The 404-byte packed
/// region is the tighter bound when objects,
/// users, digests and units coexist; an append
/// that cannot fit is classed Full and the event
/// is dropped, never a partial write.
pub const MAX_LOG_ENTRIES: usize = 6;
/// LOG-01: maximum sanitized message length. The
/// message charset is `[a-z0-9._-]` (anything else
/// is folded to `_` at append), so a log line can
/// never carry a secret, a space-separated field
/// injection, or console escapes.
pub const LOG_MSG_MAX_BYTES: usize = 20;
/// LOG-01 levels.
pub const LOG_LEVEL_INFO: u8 = 0;
#[allow(dead_code)] // record contract; init emits these sources
pub const LOG_LEVEL_WARN: u8 = 1;
pub const LOG_LEVEL_ERROR: u8 = 2;
/// LOG-01 sources.
#[allow(dead_code)] // record contract; init emits these sources
pub const LOG_SRC_KERNEL: u8 = 0;
pub const LOG_SRC_BOOT: u8 = 1;
#[allow(dead_code)] // record contract; init emits these sources
pub const LOG_SRC_LOGIN: u8 = 2;
#[allow(dead_code)] // record contract; init emits these sources
pub const LOG_SRC_SERVICE: u8 = 3;
#[allow(dead_code)] // record contract; init emits these sources
pub const LOG_SRC_PERM: u8 = 4;
pub const LOG_SRC_INSTALL: u8 = 5;
/// USR-05 (ADR-161) record version carrying a
/// group table between the user table and the
/// metadata table. Metadata entries gain a group
/// id; older kernels class v10 unsupported
/// (FIX-02) and never overwrite it. A v10 record
/// always carries every earlier tail table
/// (password/unit/log possibly empty in the v10
/// form) so offsets stay unambiguous.
pub const RECORD_VERSION_V10: u32 = 10;
/// USR-05 group-table marker after the user table.
pub const GROUP_TABLE_MARKER: u8 = 0x47;
/// USR-05: maximum persisted groups, including the
/// built-in root and operator groups. The 404-byte
/// packed region is the tighter bound when objects,
/// users, digests, units and log entries coexist.
pub const MAX_GROUPS: usize = 8;
/// USR-05: maximum group name length (the user-name
/// contract, so a personal group can share its
/// user's name).
pub const GROUP_NAME_MAX_BYTES: usize = 16;
/// USR-05 built-in root gid.
pub const ROOT_GID: u16 = 0;
/// USR-05 built-in operator gid.
pub const OPERATOR_GID: u16 = 1;
/// USR-02 built-in root uid. Root bypasses mode bits
/// in access checks; it cannot be disabled.
pub const ROOT_UID: u16 = 0;
/// USR-02 built-in operator uid: the identity the
/// operator shell selects by default. Selection is
/// not authentication (there are no passwords).
pub const OPERATOR_UID: u16 = 1;
/// USR-02 legacy/default file mode (owner rw, other r).
pub const DEFAULT_FILE_MODE: u16 = 0o644;
/// USR-02 legacy/default directory mode (owner rwx,
/// other rx).
pub const DEFAULT_DIR_MODE: u16 = 0o755;
/// USR-03 (ADR-157): reserved object basename holding
/// the provisioned fabric key (SEC-01). It is
/// root-only for every store/VFS operation, whatever
/// its owner/mode metadata says: a non-root caller
/// uid is denied read/write/create/delete/rename/
/// stat/list visibility in the kernel, not only by
/// the operator surface refusing the name.
pub const FABRIC_KEY_BASENAME: &[u8] = b"fabric.key";
/// Legacy NV-07 record version, still accepted on decode.
pub const RECORD_VERSION_V1: u32 = 1;
/// Byte offset of the node identity inside a v2 record.
pub const NODE_ID_OFFSET: usize = 100;
/// Byte offset of the note payload inside a record sector.
pub const NOTE_OFFSET: usize = 32;
/// Byte offset of the CRC-32 inside a record sector. The CRC
/// covers every other byte of the sector.
pub const CRC_OFFSET: usize = NOTE_OFFSET + NOTE_MAX_BYTES;

/// CRC-32 (IEEE 802.3, reflected) over `bytes`, continuing a
/// running value so the guest and the model agree byte-exactly
/// with the Python checker (`binascii.crc32`).
pub fn crc32_update(mut crc: u32, bytes: &[u8]) -> u32 {
    crc = !crc;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & (0u32.wrapping_sub(crc & 1)));
        }
    }
    !crc
}

/// CRC-32 of one record sector with the CRC field excluded.
pub fn sector_crc(sector: &[u8; SECTOR_BYTES]) -> u32 {
    let crc = crc32_update(0, &sector[..CRC_OFFSET]);
    crc32_update(crc, &sector[CRC_OFFSET + 4..])
}

/// One decoded filesystem record: the whole persistent state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Record {
    pub seq: u64,
    pub boot_count: u64,
    /// Persistent node identity (NV-08); 0 only in a v1
    /// record or before first-boot generation.
    pub node_id: u64,
    pub note_len: usize,
    pub note: [u8; NOTE_MAX_BYTES],
    /// FS-01 packed object region verbatim (count byte
    /// plus name/data entries); `objects_len` 0 means no
    /// objects and the record encodes as v2. Keeping the
    /// packed form in the record makes boot/note appends
    /// preserve objects by construction.
    pub objects_len: usize,
    pub objects: [u8; OBJECT_REGION_BYTES],
}

impl Record {
    pub const EMPTY: Self = Self {
        seq: 0,
        boot_count: 0,
        node_id: 0,
        note_len: 0,
        note: [0; NOTE_MAX_BYTES],
        objects_len: 0,
        objects: [0; OBJECT_REGION_BYTES],
    };

    pub fn note_bytes(&self) -> &[u8] {
        &self.note[..self.note_len]
    }

    /// Number of named objects (0 when the region is empty).
    pub fn object_count(&self) -> usize {
        if self.objects_len == 0 {
            0
        } else {
            usize::from(self.objects[0])
        }
    }

    /// The `index`-th object as (name, data), in packed
    /// (insertion) order. The region is validated at
    /// decode and at every mutation, so walking it here
    /// cannot run past `objects_len`.
    pub fn object_at(&self, index: usize) -> Option<(&[u8], &[u8])> {
        if index >= self.object_count() {
            return None;
        }
        let mut cursor = 1usize;
        for _ in 0..index {
            cursor += 2 + usize::from(self.objects[cursor]) + usize::from(self.objects[cursor + 1]);
        }
        let name_len = usize::from(self.objects[cursor]);
        let data_len = usize::from(self.objects[cursor + 1]);
        let name = &self.objects[cursor + 2..cursor + 2 + name_len];
        let data = &self.objects[cursor + 2 + name_len..cursor + 2 + name_len + data_len];
        Some((name, data))
    }

    /// Data of the named object, if present.
    pub fn object_get(&self, name: &[u8]) -> Option<&[u8]> {
        (0..self.object_count()).find_map(|index| {
            let (entry_name, data) = self.object_at(index)?;
            (entry_name == name).then_some(data)
        })
    }

    /// STO-19: the multi-sector object descriptor in
    /// the packed-region tail, if this record carries
    /// one. The region is validated at decode/mutation,
    /// so parsing here cannot run past `objects_len`.
    pub fn big_object(&self) -> Option<BigObject> {
        parse_big_descriptor(&self.objects, self.objects_len)
    }

    /// VFS-01: byte offset of the directory table in
    /// the packed region, if present. The region is
    /// validated at decode/mutation, so walking the
    /// small entries and descriptor cannot overrun.
    pub fn vfs_table_offset(&self) -> Option<usize> {
        if self.objects_len == 0 {
            return None;
        }
        let mut cursor = 1usize;
        for index in 0..self.object_count() {
            let (name, data) = self.object_at(index)?;
            cursor += 2 + name.len() + data.len();
        }
        if let Some(big) = self.big_object() {
            cursor += big_descriptor_len(big.name_len, big.chunk_count);
        }
        (cursor < self.objects_len && self.objects[cursor] == VFS_TABLE_MARKER).then_some(cursor)
    }

    /// VFS-01: number of directory-table entries.
    pub fn vfs_entry_count(&self) -> usize {
        self.vfs_table_offset()
            .map_or(0, |at| usize::from(self.objects[at + 1]))
    }

    /// VFS-01: the `index`-th entry as (kind, path).
    pub fn vfs_entry_at(&self, index: usize) -> Option<(VfsKind, &[u8])> {
        let mut cursor = self.vfs_table_offset()? + 2;
        for entry in 0..self.vfs_entry_count() {
            let kind = VfsKind::from_byte(self.objects[cursor])?;
            let path_len = usize::from(self.objects[cursor + 1]);
            let path = &self.objects[cursor + 2..cursor + 2 + path_len];
            if entry == index {
                return Some((kind, path));
            }
            cursor += 2 + path_len;
        }
        None
    }

    fn vfs_find(&self, path: &[u8]) -> Option<VfsKind> {
        (0..self.vfs_entry_count()).find_map(|index| {
            let (kind, entry_path) = self.vfs_entry_at(index)?;
            (entry_path == path).then_some(kind)
        })
    }

    fn object_size(&self, name: &[u8]) -> Option<usize> {
        if let Some(data) = self.object_get(name) {
            return Some(data.len());
        }
        self.big_object()
            .filter(|big| big.name_bytes() == name)
            .map(|big| big.total_len)
    }

    /// VFS-01: stat one absolute path. Legacy flat
    /// objects (no table entry) appear in the root.
    pub fn vfs_stat(&self, path: &[u8]) -> Option<VfsStat> {
        if path == b"/" {
            return Some(VfsStat {
                kind: VfsKind::Dir,
                size: 0,
            });
        }
        if !vfs_path_is_valid(path) {
            return None;
        }
        match self.vfs_find(path) {
            Some(VfsKind::Dir) => Some(VfsStat {
                kind: VfsKind::Dir,
                size: 0,
            }),
            Some(VfsKind::File) => Some(VfsStat {
                kind: VfsKind::File,
                size: self.object_size(vfs_basename(path))?,
            }),
            None if vfs_parent(path) == b"/" => {
                self.object_size(vfs_basename(path)).map(|size| VfsStat {
                    kind: VfsKind::File,
                    size,
                })
            }
            None => None,
        }
    }

    /// VFS-01: number of direct children of a directory.
    pub fn vfs_child_count(&self, dir: &[u8]) -> usize {
        let mut count = 0;
        while self.vfs_child_at(dir, count).is_some() {
            count += 1;
        }
        count
    }

    /// VFS-01: the `index`-th direct child of `dir` as
    /// (kind, basename, size). Table entries come
    /// first in persisted order, then legacy root
    /// objects when listing `/`.
    pub fn vfs_child_at(&self, dir: &[u8], index: usize) -> Option<(VfsKind, &[u8], usize)> {
        if self.vfs_stat(dir).map(|stat| stat.kind) != Some(VfsKind::Dir) {
            return None;
        }
        let mut seen = 0usize;
        for entry in 0..self.vfs_entry_count() {
            let (kind, path) = self.vfs_entry_at(entry)?;
            if vfs_parent(path) != dir {
                continue;
            }
            if seen == index {
                let size = if kind == VfsKind::File {
                    self.object_size(vfs_basename(path))?
                } else {
                    0
                };
                return Some((kind, vfs_basename(path), size));
            }
            seen += 1;
        }
        if dir == b"/" {
            for object in 0..self.object_count() {
                let (name, data) = self.object_at(object)?;
                if self.vfs_file_path_for(name).is_some() {
                    continue;
                }
                if seen == index {
                    return Some((VfsKind::File, name, data.len()));
                }
                seen += 1;
            }
            if let Some(big) = self.big_object() {
                if self.vfs_file_path_for(big.name_bytes()).is_none() && seen == index {
                    // Name slice borrowed from the region,
                    // not from the parsed descriptor copy.
                    let mut at = 1usize;
                    for object in 0..self.object_count() {
                        let (name, data) = self.object_at(object)?;
                        at += 2 + name.len() + data.len();
                    }
                    let name = &self.objects[at + 1..at + 1 + big.name_len];
                    return Some((VfsKind::File, name, big.total_len));
                }
            }
        }
        None
    }

    /// VFS-01: persisted path of the file object
    /// `name`, if it has a table entry.
    pub fn vfs_file_path_for(&self, name: &[u8]) -> Option<&[u8]> {
        (0..self.vfs_entry_count()).find_map(|index| {
            let (kind, path) = self.vfs_entry_at(index)?;
            (kind == VfsKind::File && vfs_basename(path) == name).then_some(path)
        })
    }

    /// USR-02: byte offset of the user table in the
    /// packed region, if this record carries the v6
    /// tail (directory table, then user table, then
    /// metadata table). Validated at decode/mutation.
    pub fn user_table_offset(&self) -> Option<usize> {
        let mut cursor = self.vfs_table_offset()? + 2;
        for _ in 0..self.vfs_entry_count() {
            cursor += 2 + usize::from(self.objects[cursor + 1]);
        }
        (cursor < self.objects_len && self.objects[cursor] == USER_TABLE_MARKER).then_some(cursor)
    }

    /// USR-02: whether the v6 user/metadata tail is
    /// persisted in this record.
    pub fn has_user_table(&self) -> bool {
        self.user_table_offset().is_some()
    }

    /// USR-02: logical user count. Legacy records
    /// (no v6 tail) still have the two built-ins.
    pub fn user_count(&self) -> usize {
        self.user_table_offset()
            .map_or(2, |at| usize::from(self.objects[at + 1]))
    }

    /// USR-02: the `index`-th user (built-ins first).
    pub fn user_at(&self, index: usize) -> Option<UserInfo> {
        if index >= self.user_count() {
            return None;
        }
        let Some(mut cursor) = self.user_table_offset().map(|at| at + 2) else {
            return Some(builtin_user(index));
        };
        for entry in 0..self.user_count() {
            let uid = u16::from_le_bytes([self.objects[cursor], self.objects[cursor + 1]]);
            let disabled = self.objects[cursor + 2] & 1 != 0;
            let name_len = usize::from(self.objects[cursor + 3]);
            let name_at = cursor + 4;
            let home_len = usize::from(self.objects[name_at + name_len]);
            let home_at = name_at + name_len + 1;
            if entry == index {
                let mut user = UserInfo {
                    uid,
                    disabled,
                    name_len,
                    name: [0; USER_NAME_MAX_BYTES],
                    home_len,
                    home: [0; VFS_PATH_MAX_BYTES],
                };
                user.name[..name_len].copy_from_slice(&self.objects[name_at..name_at + name_len]);
                user.home[..home_len].copy_from_slice(&self.objects[home_at..home_at + home_len]);
                return Some(user);
            }
            cursor = home_at + home_len;
        }
        None
    }

    /// USR-02: user with this exact name, if any.
    pub fn user_by_name(&self, name: &[u8]) -> Option<UserInfo> {
        (0..self.user_count()).find_map(|index| {
            let user = self.user_at(index)?;
            (user.name_bytes() == name).then_some(user)
        })
    }

    /// USR-02: user with this uid, if any.
    pub fn user_by_uid(&self, uid: u16) -> Option<UserInfo> {
        (0..self.user_count()).find_map(|index| {
            let user = self.user_at(index)?;
            (user.uid == uid).then_some(user)
        })
    }

    /// USR-05: byte offset of the group table
    /// (v10 tail between the user and metadata
    /// tables), if persisted. Legacy records have
    /// no group table and decode with synthesized
    /// built-in/personal groups (see `group_at`).
    pub fn group_table_offset(&self) -> Option<usize> {
        let mut cursor = self.user_table_offset()? + 2;
        for _ in 0..self.user_count() {
            let name_len = usize::from(self.objects[cursor + 3]);
            let home_len = usize::from(self.objects[cursor + 4 + name_len]);
            cursor += 5 + name_len + home_len;
        }
        (cursor < self.objects_len && self.objects[cursor] == GROUP_TABLE_MARKER).then_some(cursor)
    }

    /// USR-05: whether the v10 group table is
    /// persisted in this record.
    pub fn has_group_table(&self) -> bool {
        self.group_table_offset().is_some()
    }

    /// USR-05: logical group count. Legacy records
    /// synthesize one personal group per user
    /// (root/operator built-ins included).
    pub fn group_count(&self) -> usize {
        self.group_table_offset()
            .map_or(self.user_count(), |at| usize::from(self.objects[at + 1]))
    }

    /// USR-05: the `index`-th group. Entry layout:
    /// gid u16, member mask u8 (over user-table
    /// indices), primary mask u8 (subset of member;
    /// exactly one primary per user), name_len u8,
    /// name. Legacy synthesis: gid = uid, name =
    /// user name, sole member/primary is that user.
    pub fn group_at(&self, index: usize) -> Option<GroupInfo> {
        if index >= self.group_count() {
            return None;
        }
        let Some(mut cursor) = self.group_table_offset().map(|at| at + 2) else {
            let user = self.user_at(index)?;
            let mut group = GroupInfo {
                gid: user.uid,
                member_mask: 1u8 << index,
                primary_mask: 1u8 << index,
                name_len: user.name_len,
                name: [0; GROUP_NAME_MAX_BYTES],
            };
            group.name[..user.name_len].copy_from_slice(user.name_bytes());
            return Some(group);
        };
        for entry in 0..self.group_count() {
            let name_len = usize::from(self.objects[cursor + 4]);
            if entry == index {
                let mut group = GroupInfo {
                    gid: u16::from_le_bytes([self.objects[cursor], self.objects[cursor + 1]]),
                    member_mask: self.objects[cursor + 2],
                    primary_mask: self.objects[cursor + 3],
                    name_len,
                    name: [0; GROUP_NAME_MAX_BYTES],
                };
                group.name[..name_len]
                    .copy_from_slice(&self.objects[cursor + 5..cursor + 5 + name_len]);
                return Some(group);
            }
            cursor += 5 + name_len;
        }
        None
    }

    /// USR-05: group with this exact name, if any.
    pub fn group_by_name(&self, name: &[u8]) -> Option<GroupInfo> {
        (0..self.group_count()).find_map(|index| {
            let group = self.group_at(index)?;
            (group.name_bytes() == name).then_some(group)
        })
    }

    /// USR-05: group with this gid, if any.
    pub fn group_by_gid(&self, gid: u16) -> Option<GroupInfo> {
        (0..self.group_count()).find_map(|index| {
            let group = self.group_at(index)?;
            (group.gid == gid).then_some(group)
        })
    }

    /// USR-05: user-table index of `uid`, the
    /// membership-mask coordinate.
    pub fn user_index(&self, uid: u16) -> Option<usize> {
        (0..self.user_count())
            .find(|&index| self.user_at(index).is_some_and(|user| user.uid == uid))
    }

    /// USR-05: primary gid of `uid` (the default
    /// group for paths it creates), if known.
    pub fn user_primary_gid(&self, uid: u16) -> Option<u16> {
        let bit = 1u8 << self.user_index(uid)?;
        (0..self.group_count()).find_map(|index| {
            let group = self.group_at(index)?;
            (group.primary_mask & bit != 0).then_some(group.gid)
        })
    }

    /// USR-05: whether `uid` is a member (primary
    /// or additional) of group `gid`.
    pub fn user_is_member(&self, uid: u16, gid: u16) -> bool {
        let Some(index) = self.user_index(uid) else {
            return false;
        };
        self.group_by_gid(gid)
            .is_some_and(|group| group.member_mask & (1u8 << index) != 0)
    }

    /// USR-02: byte offset of the metadata table.
    /// USR-05: a persisted group table sits between
    /// the user table and this table.
    pub fn meta_table_offset(&self) -> Option<usize> {
        let mut cursor = self.user_table_offset()? + 2;
        for _ in 0..self.user_count() {
            let name_len = usize::from(self.objects[cursor + 3]);
            let home_len = usize::from(self.objects[cursor + 4 + name_len]);
            cursor += 5 + name_len + home_len;
        }
        if cursor < self.objects_len && self.objects[cursor] == GROUP_TABLE_MARKER {
            let groups = usize::from(self.objects[cursor + 1]);
            cursor += 2;
            for _ in 0..groups {
                cursor += 5 + usize::from(self.objects[cursor + 4]);
            }
        }
        (cursor < self.objects_len && self.objects[cursor] == META_TABLE_MARKER).then_some(cursor)
    }

    /// USR-02: number of persisted owner/mode entries.
    pub fn meta_count(&self) -> usize {
        self.meta_table_offset()
            .map_or(0, |at| usize::from(self.objects[at + 1]))
    }

    /// USR-02/USR-05: the `index`-th metadata entry
    /// as (path, owner uid, group gid, mode). A
    /// legacy entry (no group table) carries no gid
    /// on disk; its effective gid is the owner's
    /// primary group, exactly the default a new
    /// path would receive.
    pub fn meta_at(&self, index: usize) -> Option<(&[u8], u16, u16, u16)> {
        let grouped = self.has_group_table();
        let mut cursor = self.meta_table_offset()? + 2;
        for entry in 0..self.meta_count() {
            let owner = u16::from_le_bytes([self.objects[cursor], self.objects[cursor + 1]]);
            let mode = u16::from_le_bytes([self.objects[cursor + 2], self.objects[cursor + 3]]);
            let (gid, path_len_at) = if grouped {
                (
                    u16::from_le_bytes([self.objects[cursor + 4], self.objects[cursor + 5]]),
                    cursor + 6,
                )
            } else {
                (self.user_primary_gid(owner)?, cursor + 4)
            };
            let path_len = usize::from(self.objects[path_len_at]);
            let path = &self.objects[path_len_at + 1..path_len_at + 1 + path_len];
            if entry == index {
                return Some((path, owner, gid, mode));
            }
            cursor = path_len_at + 1 + path_len;
        }
        None
    }

    /// USR-02/USR-05: persisted (owner, gid, mode)
    /// for `path`, if an explicit metadata entry
    /// exists.
    pub fn meta_for(&self, path: &[u8]) -> Option<(u16, u16, u16)> {
        (0..self.meta_count()).find_map(|index| {
            let (entry_path, owner, gid, mode) = self.meta_at(index)?;
            (entry_path == path).then_some((owner, gid, mode))
        })
    }

    /// USR-04: byte offset of the password table
    /// (v7 tail after the metadata table), if present.
    pub fn passwd_table_offset(&self) -> Option<usize> {
        let grouped = self.has_group_table();
        let mut cursor = self.meta_table_offset()? + 2;
        for _ in 0..self.meta_count() {
            let path_len_at = cursor + if grouped { 6 } else { 4 };
            let path_len = usize::from(self.objects[path_len_at]);
            cursor = path_len_at + 1 + path_len;
        }
        (cursor < self.objects_len && self.objects[cursor] == PASSWD_TABLE_MARKER).then_some(cursor)
    }

    /// USR-04: number of persisted password entries.
    pub fn passwd_count(&self) -> usize {
        self.passwd_table_offset()
            .map_or(0, |at| usize::from(self.objects[at + 1]))
    }

    /// USR-04: the `index`-th password entry as
    /// (uid, salt, digest). Digests never leave the
    /// kernel: no syscall returns them.
    pub fn passwd_at(
        &self,
        index: usize,
    ) -> Option<(u16, [u8; PASSWD_SALT_BYTES], [u8; PASSWD_HASH_BYTES])> {
        let mut cursor = self.passwd_table_offset()? + 2;
        for entry in 0..self.passwd_count() {
            let uid = u16::from_le_bytes([self.objects[cursor], self.objects[cursor + 1]]);
            if entry == index {
                let mut salt = [0u8; PASSWD_SALT_BYTES];
                let mut hash = [0u8; PASSWD_HASH_BYTES];
                salt.copy_from_slice(&self.objects[cursor + 2..cursor + 2 + PASSWD_SALT_BYTES]);
                hash.copy_from_slice(
                    &self.objects[cursor + 2 + PASSWD_SALT_BYTES
                        ..cursor + 2 + PASSWD_SALT_BYTES + PASSWD_HASH_BYTES],
                );
                return Some((uid, salt, hash));
            }
            cursor += 2 + PASSWD_SALT_BYTES + PASSWD_HASH_BYTES;
        }
        None
    }

    /// USR-04: persisted (salt, digest) for `uid`.
    pub fn passwd_for(
        &self,
        uid: u16,
    ) -> Option<([u8; PASSWD_SALT_BYTES], [u8; PASSWD_HASH_BYTES])> {
        (0..self.passwd_count()).find_map(|index| {
            let (entry_uid, salt, hash) = self.passwd_at(index)?;
            (entry_uid == uid).then_some((salt, hash))
        })
    }

    /// SVC-02: byte offset of the unit table (v8
    /// tail after the password table), if present.
    /// Legacy records (v7 and older) have no unit
    /// table and decode with zero units.
    pub fn unit_table_offset(&self) -> Option<usize> {
        let mut cursor = self.passwd_table_offset()? + 2;
        cursor += self.passwd_count() * (2 + PASSWD_SALT_BYTES + PASSWD_HASH_BYTES);
        (cursor < self.objects_len && self.objects[cursor] == UNIT_TABLE_MARKER).then_some(cursor)
    }

    /// SVC-02: number of persisted service units.
    pub fn unit_count(&self) -> usize {
        self.unit_table_offset()
            .map_or(0, |at| usize::from(self.objects[at + 1]))
    }

    /// SVC-02: the `index`-th unit, in define order.
    /// Entry layout: owner uid u16, image u8, flags
    /// u8 (bit 0 autostart), policy u8, max_restarts
    /// u8, depends_mask u8 (over unit indices),
    /// last_exit i16, name_len u8, name.
    pub fn unit_at(&self, index: usize) -> Option<UnitInfo> {
        let mut cursor = self.unit_table_offset()? + 2;
        for entry in 0..self.unit_count() {
            let name_len = usize::from(self.objects[cursor + 9]);
            if entry == index {
                let mut unit = UnitInfo {
                    owner_uid: u16::from_le_bytes([self.objects[cursor], self.objects[cursor + 1]]),
                    image: self.objects[cursor + 2],
                    autostart: self.objects[cursor + 3] & 1 != 0,
                    policy: self.objects[cursor + 4],
                    max_restarts: self.objects[cursor + 5],
                    depends_mask: self.objects[cursor + 6],
                    last_exit: i16::from_le_bytes([
                        self.objects[cursor + 7],
                        self.objects[cursor + 8],
                    ]),
                    name_len,
                    name: [0; UNIT_NAME_MAX_BYTES],
                };
                unit.name[..name_len]
                    .copy_from_slice(&self.objects[cursor + 10..cursor + 10 + name_len]);
                return Some(unit);
            }
            cursor += 10 + name_len;
        }
        None
    }

    /// SVC-02: unit with this exact name, and its
    /// index (the dependency-mask coordinate).
    pub fn unit_by_name(&self, name: &[u8]) -> Option<(usize, UnitInfo)> {
        (0..self.unit_count()).find_map(|index| {
            let unit = self.unit_at(index)?;
            (unit.name_bytes() == name).then_some((index, unit))
        })
    }

    /// LOG-01: byte offset of the log table (v9 tail
    /// after the unit table), if present. Legacy
    /// records (v8 and older) have no log table and
    /// decode with zero entries.
    pub fn log_table_offset(&self) -> Option<usize> {
        let mut cursor = self.unit_table_offset()? + 2;
        for _ in 0..self.unit_count() {
            cursor += 10 + usize::from(self.objects[cursor + 9]);
        }
        (cursor < self.objects_len && self.objects[cursor] == LOG_TABLE_MARKER).then_some(cursor)
    }

    /// LOG-01: number of persisted log entries.
    pub fn log_count(&self) -> usize {
        self.log_table_offset()
            .map_or(0, |at| usize::from(self.objects[at + 1]))
    }

    /// LOG-01: the `index`-th log entry, oldest
    /// first. Entry layout: seq u32, boot u16,
    /// level u8, source u8, msg_len u8, msg.
    pub fn log_at(&self, index: usize) -> Option<LogEntry> {
        let mut cursor = self.log_table_offset()? + 2;
        for entry in 0..self.log_count() {
            let msg_len = usize::from(self.objects[cursor + 8]);
            if entry == index {
                let mut log = LogEntry {
                    seq: u32::from_le_bytes(self.objects[cursor..cursor + 4].try_into().ok()?),
                    boot: u16::from_le_bytes([self.objects[cursor + 4], self.objects[cursor + 5]]),
                    level: self.objects[cursor + 6],
                    source: self.objects[cursor + 7],
                    msg_len,
                    msg: [0; LOG_MSG_MAX_BYTES],
                };
                log.msg[..msg_len].copy_from_slice(&self.objects[cursor + 9..cursor + 9 + msg_len]);
                return Some(log);
            }
            cursor += 9 + msg_len;
        }
        None
    }

    /// USR-04: verify `password` for `name` against
    /// the persisted digest, constant-time. A user
    /// with no digest (every legacy v6 user) classes
    /// `MustSet`, never a silent pass.
    pub fn authenticate(&self, name: &[u8], password: &[u8]) -> AuthOutcome {
        let Some(user) = self.user_by_name(name) else {
            return AuthOutcome::Missing;
        };
        if user.disabled {
            return AuthOutcome::Disabled;
        }
        let Some((salt, hash)) = self.passwd_for(user.uid) else {
            return AuthOutcome::MustSet;
        };
        if !(PASSWD_MIN_BYTES..=PASSWD_MAX_BYTES).contains(&password.len()) {
            return AuthOutcome::Denied;
        }
        let candidate = password_digest(&salt, password);
        if digest_eq(&candidate, &hash) {
            AuthOutcome::Ok(user.uid)
        } else {
            AuthOutcome::Denied
        }
    }

    /// USR-02: effective (owner, mode) for an existing
    /// path. Kept for callers that do not need the
    /// group; see `path_owner_group_mode`.
    pub fn path_owner_mode(&self, path: &[u8]) -> Option<(u16, u16)> {
        self.path_owner_group_mode(path)
            .map(|(owner, _, mode)| (owner, mode))
    }

    /// USR-05: effective (owner, gid, mode) for an
    /// existing path: the metadata entry, else the
    /// legacy default (root owner, root group, 644
    /// file / 755 dir). `None` when the path does
    /// not exist.
    pub fn path_owner_group_mode(&self, path: &[u8]) -> Option<(u16, u16, u16)> {
        let stat = self.vfs_stat(path)?;
        Some(self.meta_for(path).unwrap_or((
            ROOT_UID,
            ROOT_GID,
            if stat.kind == VfsKind::Dir {
                DEFAULT_DIR_MODE
            } else {
                DEFAULT_FILE_MODE
            },
        )))
    }

    /// USR-02/USR-05: access decision for `uid` on
    /// `path` (`write` false is read). `None` when
    /// the user or path does not exist. Root bypasses
    /// mode bits; a disabled user is denied
    /// everything; every ancestor directory needs
    /// execute for the caller's class (owner bits
    /// when uid owns it, else group bits when uid is
    /// a member of the path's group, else other
    /// bits). A directory write (creating/removing
    /// entries) needs write+execute on the directory
    /// itself.
    pub fn access_allowed(&self, uid: u16, path: &[u8], write: bool) -> Option<bool> {
        let user = self.user_by_uid(uid)?;
        let stat = self.vfs_stat(path)?;
        if user.disabled {
            return Some(false);
        }
        if uid == ROOT_UID {
            return Some(true);
        }
        // USR-03: fabric.key is root-only regardless
        // of owner/mode (see FABRIC_KEY_BASENAME).
        if vfs_basename(path) == FABRIC_KEY_BASENAME {
            return Some(false);
        }
        // Ancestors: `/`, then each parent prefix.
        let mut ancestor: &[u8] = b"/";
        loop {
            if ancestor == path {
                break;
            }
            let (owner, gid, mode) = self.path_owner_group_mode(ancestor)?;
            if !mode_allows(mode, owner, gid, uid, self.user_is_member(uid, gid), 1) {
                return Some(false);
            }
            if vfs_parent(path) == ancestor {
                break;
            }
            // Next prefix: extend ancestor by one
            // component of `path`.
            let rest = if ancestor == b"/" {
                &path[1..]
            } else {
                &path[ancestor.len() + 1..]
            };
            let component = match rest.iter().position(|&byte| byte == b'/') {
                Some(at) => &rest[..at],
                None => rest,
            };
            let next_len = if ancestor == b"/" {
                1 + component.len()
            } else {
                ancestor.len() + 1 + component.len()
            };
            ancestor = &path[..next_len];
        }
        let (owner, gid, mode) = self.path_owner_group_mode(path)?;
        let bits = match (stat.kind, write) {
            (_, false) => 4,
            (VfsKind::File, true) => 2,
            (VfsKind::Dir, true) => 3,
        };
        Some(mode_allows(
            mode,
            owner,
            gid,
            uid,
            self.user_is_member(uid, gid),
            bits,
        ))
    }

    /// USR-02: access decision by user name, classed
    /// for the operator surface (`as <user> ...`).
    pub fn access_check(
        &self,
        user_name: &[u8],
        path: &[u8],
        write: bool,
    ) -> Result<bool, FsError> {
        if path != b"/" && !vfs_path_is_valid(path) {
            return Err(FsError::InvalidName);
        }
        let user = self.user_by_name(user_name).ok_or(FsError::NotFound)?;
        self.access_allowed(user.uid, path, write)
            .ok_or(FsError::NotFound)
    }
}

/// USR-04 (ADR-158): bounded SHA-256 (FIPS 180-4),
/// implemented here because the kernel has no crypto
/// dependency. Verified against the standard test
/// vectors in the model tests. Used only for the
/// iterated password digest below.
#[inline(never)]
pub fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64) * 8;
    let mut block: [u8; 64];
    let mut offset = 0usize;
    loop {
        let remaining = data.len() - offset;
        let take = remaining.min(64);
        block = [0u8; 64];
        block[..take].copy_from_slice(&data[offset..offset + take]);
        let last = remaining < 64;
        if last {
            block[take] = 0x80;
            if take >= 56 {
                compress(&mut state, &block, &K);
                block = [0u8; 64];
            }
            block[56..64].copy_from_slice(&bit_len.to_be_bytes());
        }
        compress(&mut state, &block, &K);
        if last {
            break;
        }
        offset += 64;
        if offset == data.len() {
            // Exact block multiple: one padding block.
            block = [0u8; 64];
            block[0] = 0x80;
            block[56..64].copy_from_slice(&bit_len.to_be_bytes());
            compress(&mut state, &block, &K);
            break;
        }
    }
    let mut out = [0u8; 32];
    for (index, word) in state.iter().enumerate() {
        out[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn compress(state: &mut [u32; 8], block: &[u8; 64], k: &[u32; 64]) {
    let mut w = [0u32; 64];
    for index in 0..16 {
        w[index] = u32::from_be_bytes([
            block[index * 4],
            block[index * 4 + 1],
            block[index * 4 + 2],
            block[index * 4 + 3],
        ]);
    }
    for index in 16..64 {
        let s0 =
            w[index - 15].rotate_right(7) ^ w[index - 15].rotate_right(18) ^ (w[index - 15] >> 3);
        let s1 =
            w[index - 2].rotate_right(17) ^ w[index - 2].rotate_right(19) ^ (w[index - 2] >> 10);
        w[index] = w[index - 16]
            .wrapping_add(s0)
            .wrapping_add(w[index - 7])
            .wrapping_add(s1);
    }
    let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h) = (
        state[0], state[1], state[2], state[3], state[4], state[5], state[6], state[7],
    );
    for index in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ ((!e) & g);
        let temp1 = h
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(k[index])
            .wrapping_add(w[index]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = s0.wrapping_add(maj);
        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
    }
    for (slot, value) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
        *slot = slot.wrapping_add(value);
    }
}

/// USR-04: iterated salted password digest. The
/// plaintext is consumed here and never stored or
/// logged by any caller.
#[inline(never)]
pub fn password_digest(salt: &[u8; PASSWD_SALT_BYTES], password: &[u8]) -> [u8; PASSWD_HASH_BYTES] {
    let mut input = [0u8; PASSWD_SALT_BYTES + PASSWD_MAX_BYTES];
    input[..PASSWD_SALT_BYTES].copy_from_slice(salt);
    input[PASSWD_SALT_BYTES..PASSWD_SALT_BYTES + password.len()].copy_from_slice(password);
    let mut digest = sha256(&input[..PASSWD_SALT_BYTES + password.len()]);
    let mut round = [0u8; 32 + PASSWD_SALT_BYTES];
    for _ in 1..PASSWD_ITERATIONS {
        round[..32].copy_from_slice(&digest);
        round[32..].copy_from_slice(salt);
        digest = sha256(&round);
    }
    let mut stored = [0u8; PASSWD_HASH_BYTES];
    stored.copy_from_slice(&digest[..PASSWD_HASH_BYTES]);
    stored
}

/// USR-04: constant-time digest comparison (no
/// early exit on the first differing byte).
pub fn digest_eq(a: &[u8; PASSWD_HASH_BYTES], b: &[u8; PASSWD_HASH_BYTES]) -> bool {
    let mut diff = 0u8;
    for index in 0..PASSWD_HASH_BYTES {
        diff |= a[index] ^ b[index];
    }
    diff == 0
}

/// USR-04 authentication outcome, classed for the
/// shell/operator surface. `MustSet` is the legacy
/// state: the user exists but no password digest is
/// persisted yet, so login is refused until the
/// operator sets one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthOutcome {
    Ok(u16),
    Denied,
    MustSet,
    Disabled,
    Missing,
}

/// USR-02: one user identity. This is operator-selected
/// identity, not authentication: no password or secret
/// is stored anywhere in the record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UserInfo {
    pub uid: u16,
    pub disabled: bool,
    pub name_len: usize,
    pub name: [u8; USER_NAME_MAX_BYTES],
    pub home_len: usize,
    pub home: [u8; VFS_PATH_MAX_BYTES],
}

impl UserInfo {
    pub fn name_bytes(&self) -> &[u8] {
        &self.name[..self.name_len]
    }
    pub fn home_bytes(&self) -> &[u8] {
        &self.home[..self.home_len]
    }
}

/// USR-05 (ADR-161): one group identity.
/// `member_mask`/`primary_mask` are over user-table
/// indices (users are append-only, never deleted,
/// so indices are stable); primary is a subset of
/// member and every user has exactly one primary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroupInfo {
    pub gid: u16,
    pub member_mask: u8,
    pub primary_mask: u8,
    pub name_len: usize,
    pub name: [u8; GROUP_NAME_MAX_BYTES],
}

impl GroupInfo {
    pub fn name_bytes(&self) -> &[u8] {
        &self.name[..self.name_len]
    }
}

/// SVC-02 (ADR-159): one persisted service unit.
/// The image byte names a fixed spawnable image
/// (grants are fixed in init); `depends_mask` is
/// over unit indices; `last_exit` is the persisted
/// wait status of the last completed run, or
/// [`UNIT_NEVER_RAN`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnitInfo {
    pub owner_uid: u16,
    pub image: u8,
    pub autostart: bool,
    pub policy: u8,
    pub max_restarts: u8,
    pub depends_mask: u8,
    pub last_exit: i16,
    pub name_len: usize,
    pub name: [u8; UNIT_NAME_MAX_BYTES],
}

impl UnitInfo {
    pub fn name_bytes(&self) -> &[u8] {
        &self.name[..self.name_len]
    }
}

/// LOG-01 (ADR-160): one persisted system-log
/// entry. `seq` is a per-store monotonic counter
/// (never reused within the ring's lifetime),
/// `boot` the boot counter at append time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LogEntry {
    pub seq: u32,
    pub boot: u16,
    pub level: u8,
    pub source: u8,
    pub msg_len: usize,
    pub msg: [u8; LOG_MSG_MAX_BYTES],
}

impl LogEntry {
    pub fn msg_bytes(&self) -> &[u8] {
        &self.msg[..self.msg_len]
    }
}

/// LOG-01: whether a persisted log message byte is
/// in the sanitized charset.
pub fn log_msg_byte_is_valid(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'_' | b'-')
}

/// USR-02 built-in identities, present on every mount
/// (persisted verbatim once a v6 tail is written).
fn builtin_user(index: usize) -> UserInfo {
    let (uid, name, home): (u16, &[u8], &[u8]) = if index == 0 {
        (ROOT_UID, b"root", b"/")
    } else {
        (OPERATOR_UID, b"operator", b"/home/operator")
    };
    let mut user = UserInfo {
        uid,
        disabled: false,
        name_len: name.len(),
        name: [0; USER_NAME_MAX_BYTES],
        home_len: home.len(),
        home: [0; VFS_PATH_MAX_BYTES],
    };
    user.name[..name.len()].copy_from_slice(name);
    user.home[..home.len()].copy_from_slice(home);
    user
}

/// USR-02 user name contract: 1..=16 bytes, first
/// `[a-z]`, rest `[a-z0-9_-]` (a valid home-directory
/// component and console-safe verbatim).
pub fn user_name_is_valid(name: &[u8]) -> bool {
    !name.is_empty()
        && name.len() <= USER_NAME_MAX_BYTES
        && name[0].is_ascii_lowercase()
        && name.iter().all(|&byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-')
        })
}

/// USR-05 group name contract: the user-name
/// contract (1..=16 bytes, first `[a-z]`, rest
/// `[a-z0-9_-]`), so personal groups share names.
pub fn group_name_is_valid(name: &[u8]) -> bool {
    user_name_is_valid(name)
}

/// SVC-02 unit name contract: sanitized like user
/// names but at most 12 bytes: first `[a-z]`, rest
/// `[a-z0-9_-]`, console- and record-safe verbatim.
pub fn unit_name_is_valid(name: &[u8]) -> bool {
    !name.is_empty()
        && name.len() <= UNIT_NAME_MAX_BYTES
        && name[0].is_ascii_lowercase()
        && name.iter().all(|&byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-')
        })
}

/// SVC-02: whether dependency masks over `count`
/// units are acyclic. Bounded walk: repeatedly
/// clear units whose dependencies are all cleared;
/// anything left is on (or below) a cycle. A mask
/// naming an index at or past `count`, or the unit
/// itself, is also rejected. Define only ever adds
/// a new unit depending on an existing one, so a
/// cycle cannot form through the operator surface;
/// this walk is the record validator's and the
/// define path's defensive proof.
pub fn unit_masks_acyclic(masks: &[u8; MAX_UNITS], count: usize) -> bool {
    if count > MAX_UNITS {
        return false;
    }
    let mut remaining: u8 = (1u8 << count) - 1;
    for (index, &mask) in masks.iter().take(count).enumerate() {
        if mask & !remaining != 0 || mask & (1u8 << index) != 0 {
            return false;
        }
    }
    loop {
        let mut progressed = false;
        for (index, &mask) in masks.iter().take(count).enumerate() {
            let bit = 1u8 << index;
            if remaining & bit != 0 && mask & remaining == 0 {
                remaining &= !bit;
                progressed = true;
            }
        }
        if remaining == 0 {
            return true;
        }
        if !progressed {
            return false;
        }
    }
}

/// USR-02/USR-05: whether `mode` grants every bit
/// in `bits` (r=4, w=2, x=1) to `uid`'s class:
/// owner bits when uid owns the path (even when a
/// group member too, the Unix precedence), else
/// group bits for a member of `gid`, else other.
fn mode_allows(mode: u16, owner: u16, _gid: u16, uid: u16, member: bool, bits: u16) -> bool {
    let shift = if uid == owner {
        6
    } else if member {
        3
    } else {
        0
    };
    (mode >> shift) & bits == bits
}

/// VFS-01 (ADR-154): directory-table entry kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VfsKind {
    Dir,
    File,
}

impl VfsKind {
    fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            1 => Some(Self::Dir),
            2 => Some(Self::File),
            _ => None,
        }
    }
    fn to_byte(self) -> u8 {
        match self {
            Self::Dir => 1,
            Self::File => 2,
        }
    }
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dir => "dir",
            Self::File => "file",
        }
    }
}

/// VFS-01: stat result for one path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VfsStat {
    pub kind: VfsKind,
    pub size: usize,
}

/// VFS-01 path contract: absolute, 2..=63 bytes (the
/// root `/` is handled separately), at most 4
/// components, each a valid object name (so no `.`,
/// `..`, empty components, trailing slash or other
/// separators can ever be represented).
pub fn vfs_path_is_valid(path: &[u8]) -> bool {
    if path.len() < 2 || path.len() > VFS_PATH_MAX_BYTES || path[0] != b'/' {
        return false;
    }
    let mut depth = 0usize;
    for component in path[1..].split(|&byte| byte == b'/') {
        depth += 1;
        if depth > VFS_MAX_DEPTH || !object_name_is_valid(component) {
            return false;
        }
    }
    true
}

/// VFS-01: parent directory of a valid non-root path
/// (`/` for a root child).
pub fn vfs_parent(path: &[u8]) -> &[u8] {
    match path.iter().rposition(|&byte| byte == b'/') {
        Some(0) | None => b"/",
        Some(at) => &path[..at],
    }
}

/// VFS-01: final component of a valid non-root path.
pub fn vfs_basename(path: &[u8]) -> &[u8] {
    match path.iter().rposition(|&byte| byte == b'/') {
        Some(at) => &path[at + 1..],
        None => path,
    }
}

/// STO-19 (ADR-152): multi-sector object descriptor.
/// Chunk sectors live at `first_chunk_slot + index`
/// (wrapping at the mounted capacity) and carry
/// `generation` (the sequence of the header record
/// that created the object; later records copy the
/// descriptor verbatim, so the generation is stable).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BigObject {
    pub name_len: usize,
    pub name: [u8; OBJECT_NAME_MAX_BYTES],
    pub total_len: usize,
    pub chunk_count: usize,
    pub generation: u64,
    pub first_chunk_slot: u32,
    pub total_crc: u32,
    pub chunk_crcs: [u32; BIG_OBJECT_MAX_CHUNKS],
}

impl BigObject {
    pub fn name_bytes(&self) -> &[u8] {
        &self.name[..self.name_len]
    }
    /// Payload length of chunk `index`.
    pub fn chunk_len(&self, index: usize) -> usize {
        let start = index * CHUNK_DATA_BYTES;
        self.total_len.saturating_sub(start).min(CHUNK_DATA_BYTES)
    }
}

/// Descriptor tail size for `name_len`/`chunk_count`:
/// name_len byte, name, total_len u16, chunk_count u8,
/// generation u64, first_chunk_slot u32, total_crc u32,
/// then one u32 CRC per chunk.
fn big_descriptor_len(name_len: usize, chunk_count: usize) -> usize {
    1 + name_len + 2 + 1 + 8 + 4 + 4 + 4 * chunk_count
}

/// Parse the descriptor tail after the small entries.
/// `objects_len` 0 or a tail exactly at the small-entry
/// end means no big object.
fn parse_big_descriptor(
    region: &[u8; OBJECT_REGION_BYTES],
    objects_len: usize,
) -> Option<BigObject> {
    if objects_len == 0 {
        return None;
    }
    let count = usize::from(region[0]);
    let mut cursor = 1usize;
    for _ in 0..count {
        cursor += 2 + usize::from(region[cursor]) + usize::from(region[cursor + 1]);
    }
    if cursor >= objects_len || region[cursor] == VFS_TABLE_MARKER {
        return None;
    }
    let name_len = usize::from(region[cursor]);
    if name_len == 0 || name_len > OBJECT_NAME_MAX_BYTES {
        return None;
    }
    let mut at = cursor + 1;
    let mut name = [0u8; OBJECT_NAME_MAX_BYTES];
    name[..name_len].copy_from_slice(&region[at..at + name_len]);
    at += name_len;
    let total_len = usize::from(u16::from_le_bytes([region[at], region[at + 1]]));
    at += 2;
    let chunk_count = usize::from(region[at]);
    at += 1;
    let generation = u64::from_le_bytes(region[at..at + 8].try_into().ok()?);
    at += 8;
    let first_chunk_slot = u32::from_le_bytes(region[at..at + 4].try_into().ok()?);
    at += 4;
    let total_crc = u32::from_le_bytes(region[at..at + 4].try_into().ok()?);
    at += 4;
    let mut chunk_crcs = [0u32; BIG_OBJECT_MAX_CHUNKS];
    for crc in chunk_crcs.iter_mut().take(chunk_count) {
        *crc = u32::from_le_bytes(region[at..at + 4].try_into().ok()?);
        at += 4;
    }
    Some(BigObject {
        name_len,
        name,
        total_len,
        chunk_count,
        generation,
        first_chunk_slot,
        total_crc,
        chunk_crcs,
    })
}

/// STO-19 deterministic generated payload (the operator
/// input surface is a 256-byte line, so `fs putbig`
/// materialises this pattern kernel-side; the guest
/// proof recomputes it byte-exactly): byte `index` is
/// `seed + index * 31` wrapping, seed = first name byte.
pub fn big_pattern_byte(seed: u8, index: usize) -> u8 {
    seed.wrapping_add((index as u8).wrapping_mul(31))
        .wrapping_add((index >> 8) as u8)
}

/// CRC-32 of pattern bytes `start..start + len`.
pub fn big_pattern_crc(seed: u8, start: usize, len: usize) -> u32 {
    let mut crc = 0u32;
    for index in start..start + len {
        crc = crc32_update(crc, &[big_pattern_byte(seed, index)]);
    }
    crc
}

/// Encode one chunk sector. Layout: magic 0..8,
/// generation 8..16, index 16, count 17, len 18..20,
/// total_len 20..22, reserved 22..28 zero, sector CRC
/// 28..32 (over the sector with that field zeroed),
/// payload 32..32+len, zero padding after.
pub fn encode_chunk(
    generation: u64,
    index: usize,
    chunk_count: usize,
    total_len: usize,
    data: &[u8],
) -> [u8; SECTOR_BYTES] {
    let mut sector = [0u8; SECTOR_BYTES];
    sector[..8].copy_from_slice(CHUNK_MAGIC);
    sector[8..16].copy_from_slice(&generation.to_le_bytes());
    sector[16] = index as u8;
    sector[17] = chunk_count as u8;
    sector[18..20].copy_from_slice(&(data.len() as u16).to_le_bytes());
    sector[20..22].copy_from_slice(&(total_len as u16).to_le_bytes());
    sector[CHUNK_HEADER_BYTES..CHUNK_HEADER_BYTES + data.len()].copy_from_slice(data);
    let crc = crc32_update(0, &sector);
    sector[28..32].copy_from_slice(&crc.to_le_bytes());
    sector
}

/// One validated chunk sector header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkInfo {
    pub generation: u64,
    pub index: usize,
    pub chunk_count: usize,
    pub len: usize,
    pub total_len: usize,
}

/// Validate a chunk sector: magic, bounds, reserved and
/// padding zero, sector CRC. `None` is torn/corrupt.
pub fn decode_chunk(sector: &[u8; SECTOR_BYTES]) -> Option<ChunkInfo> {
    if &sector[..8] != CHUNK_MAGIC {
        return None;
    }
    let stored = u32::from_le_bytes(sector[28..32].try_into().ok()?);
    // CRC over the sector with the CRC field zeroed,
    // chained in place: no 512-byte stack copy in the
    // mount-scan call chain (bootstrap-stack gate).
    let crc = crc32_update(0, &sector[..28]);
    let crc = crc32_update(crc, &[0u8; 4]);
    if stored != crc32_update(crc, &sector[32..]) {
        return None;
    }
    let generation = u64::from_le_bytes(sector[8..16].try_into().ok()?);
    let index = usize::from(sector[16]);
    let chunk_count = usize::from(sector[17]);
    let len = usize::from(u16::from_le_bytes(sector[18..20].try_into().ok()?));
    let total_len = usize::from(u16::from_le_bytes(sector[20..22].try_into().ok()?));
    if generation == 0
        || chunk_count == 0
        || chunk_count > BIG_OBJECT_MAX_CHUNKS
        || index >= chunk_count
        || total_len == 0
        || total_len > BIG_OBJECT_MAX_BYTES
        || chunk_count != total_len.div_ceil(CHUNK_DATA_BYTES)
        || len
            != total_len
                .saturating_sub(index * CHUNK_DATA_BYTES)
                .min(CHUNK_DATA_BYTES)
        || sector[22..28].iter().any(|&byte| byte != 0)
        || sector[CHUNK_HEADER_BYTES + len..]
            .iter()
            .any(|&byte| byte != 0)
    {
        return None;
    }
    Some(ChunkInfo {
        generation,
        index,
        chunk_count,
        len,
        total_len,
    })
}

/// STO-19: validated chunk payload cache, fed sector by
/// sector during the mount scan and kept in the static
/// install workspace (never on the bootstrap stack or
/// in the dispatcher context). Only the newest
/// generation is retained; a descriptor validates
/// against it exactly (mask, lengths, per-chunk and
/// total CRCs) or the object is classed unavailable.
pub struct BigObjectCache {
    generation: u64,
    mask: u8,
    lens: [u16; BIG_OBJECT_MAX_CHUNKS],
    data: [[u8; CHUNK_DATA_BYTES]; BIG_OBJECT_MAX_CHUNKS],
}

impl Default for BigObjectCache {
    fn default() -> Self {
        Self::new()
    }
}

impl BigObjectCache {
    pub const fn new() -> Self {
        Self {
            generation: 0,
            mask: 0,
            lens: [0; BIG_OBJECT_MAX_CHUNKS],
            data: [[0; CHUNK_DATA_BYTES]; BIG_OBJECT_MAX_CHUNKS],
        }
    }
    pub fn reset(&mut self) {
        self.generation = 0;
        self.mask = 0;
        self.lens = [0; BIG_OBJECT_MAX_CHUNKS];
    }
    /// Fold one scanned sector in; non-chunk and torn
    /// chunk sectors are ignored (the scan classifies
    /// them separately).
    pub fn observe(&mut self, sector: &[u8; SECTOR_BYTES]) {
        let Some(info) = decode_chunk(sector) else {
            return;
        };
        if info.generation > self.generation {
            self.reset();
            self.generation = info.generation;
        }
        if info.generation == self.generation {
            self.data[info.index][..info.len]
                .copy_from_slice(&sector[CHUNK_HEADER_BYTES..CHUNK_HEADER_BYTES + info.len]);
            self.lens[info.index] = info.len as u16;
            self.mask |= 1 << info.index;
        }
    }
    /// Replace the cache with a just-committed pattern
    /// object (same-boot `fs getbig` after `fs putbig`).
    pub fn store_pattern(&mut self, descriptor: &BigObject, seed: u8) {
        self.reset();
        self.generation = descriptor.generation;
        for index in 0..descriptor.chunk_count {
            let len = descriptor.chunk_len(index);
            for offset in 0..len {
                self.data[index][offset] =
                    big_pattern_byte(seed, index * CHUNK_DATA_BYTES + offset);
            }
            self.lens[index] = len as u16;
            self.mask |= 1 << index;
        }
    }
    /// Exact chain validation against a descriptor.
    pub fn validates(&self, descriptor: &BigObject) -> bool {
        if self.generation != descriptor.generation
            || self.mask != ((1u16 << descriptor.chunk_count) - 1) as u8
        {
            return false;
        }
        let mut total = 0u32;
        for index in 0..descriptor.chunk_count {
            let len = descriptor.chunk_len(index);
            if usize::from(self.lens[index]) != len
                || crc32_update(0, &self.data[index][..len]) != descriptor.chunk_crcs[index]
            {
                return false;
            }
            total = crc32_update(total, &self.data[index][..len]);
        }
        total == descriptor.total_crc
    }
}

/// FS-01 object mutation refusal classes. The guest maps
/// them to `-EPERM`/`-EINVAL`/`-ENOSPC`/`-ENOENT`; a
/// refused mutation appends nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FsError {
    /// Recovery/read-only mount (FIX-02/REC-01).
    ReadOnly,
    /// Name outside the object name contract.
    InvalidName,
    /// Data longer than `OBJECT_DATA_MAX_BYTES`.
    InvalidData,
    /// Object count or packed-region capacity reached.
    Full,
    /// Delete of a name that is not present.
    NotFound,
    /// FIX-STO-01 (ADR-126): the persisted sequence
    /// counter is exhausted (`u64::MAX`); appending
    /// would wrap to the invalid sequence 0, so the
    /// append refuses and nothing is written. The
    /// syscall surface answers `-ENOSPC`.
    SequenceExhausted,
    /// VFS-01: path already exists.
    Exists,
    /// VFS-01: a path component is a file.
    NotDir,
    /// VFS-01: the path is a directory.
    IsDir,
    /// VFS-01: directory still has children.
    NotEmpty,
    /// USR-02: mode bits / disabled identity deny the
    /// selected user, or a built-in identity was asked
    /// to change state it cannot (disable root).
    PermissionDenied,
}

/// Object name contract: 1..=16 bytes, first byte
/// `[a-z0-9]`, rest `[a-z0-9._-]`. Flat namespace, no
/// path separators, console- and record-safe verbatim.
pub fn object_name_is_valid(name: &[u8]) -> bool {
    !name.is_empty()
        && name.len() <= OBJECT_NAME_MAX_BYTES
        && (name[0].is_ascii_lowercase() || name[0].is_ascii_digit())
        && name.iter().all(|&byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'_' | b'-')
        })
}

/// USR-02: validate the v6 user + metadata tables at
/// `cursor` (after the directory table) exactly:
/// built-ins first and enabled, unique uid/name/home,
/// metadata owners known, modes within 0o777, unique
/// paths that exist (table entry, legacy root object
/// or `/`). Returns the end cursor. Separate frame:
/// the mount-scan call chain is bootstrap-stack gated.
#[inline(never)]
fn validate_user_meta_tail(
    region: &[u8; OBJECT_REGION_BYTES],
    mut cursor: usize,
    names: &[(&[u8], usize)],
    big_name: &[u8],
    table: &[(VfsKind, &[u8])],
    // Tail form: 0 = v6 (user/meta only), 1 = v7
    // (+ password table, at least one digest),
    // 2 = v8 (+ password table, possibly empty,
    // + unit table with at least one unit),
    // 3 = v9 (+ password/unit tables, possibly
    // empty, + log ring with at least one entry),
    // 4 = v10 (group table after the user table,
    // metadata entries carry a gid, password/unit/
    // log tables possibly empty).
    tail_form: u8,
) -> Option<usize> {
    if cursor + 2 > OBJECT_REGION_BYTES || region[cursor] != USER_TABLE_MARKER {
        return None;
    }
    let users = usize::from(region[cursor + 1]);
    if !(2..=MAX_USERS).contains(&users) {
        return None;
    }
    cursor += 2;
    let mut user_table: [(u16, &[u8], &[u8], bool); MAX_USERS] = [(0, &[], &[], false); MAX_USERS];
    for (index, slot) in user_table.iter_mut().take(users).enumerate() {
        if cursor + 4 > OBJECT_REGION_BYTES {
            return None;
        }
        let uid = u16::from_le_bytes([region[cursor], region[cursor + 1]]);
        let flags = region[cursor + 2];
        let name_len = usize::from(region[cursor + 3]);
        let name_at = cursor + 4;
        if flags & !1 != 0 || name_at + name_len >= OBJECT_REGION_BYTES {
            return None;
        }
        let name = &region[name_at..name_at + name_len];
        let home_len = usize::from(region[name_at + name_len]);
        let home_at = name_at + name_len + 1;
        if home_at + home_len > OBJECT_REGION_BYTES {
            return None;
        }
        let home = &region[home_at..home_at + home_len];
        let builtin_ok = match index {
            0 => uid == ROOT_UID && name == b"root" && home == b"/" && flags == 0,
            1 => {
                uid == OPERATOR_UID
                    && name == b"operator"
                    && home == b"/home/operator"
                    && flags == 0
            }
            _ => uid >= 2 && user_name_is_valid(name) && vfs_path_is_valid(home),
        };
        if !builtin_ok {
            return None;
        }
        *slot = (uid, name, home, flags & 1 != 0);
        cursor = home_at + home_len;
    }
    for index in 0..users {
        for other in index + 1..users {
            let (uid, name, home, _) = user_table[index];
            let (other_uid, other_name, other_home, _) = user_table[other];
            if uid == other_uid || name == other_name || home == other_home {
                return None;
            }
        }
    }
    // USR-05: group table (v10 only). Built-ins
    // first (root gid 0, operator gid 1), unique
    // gid/name, masks only over known user indices,
    // primary a subset of member, exactly one
    // primary per user, and root's primary/member
    // is the root group alone.
    let mut group_table: [(u16, &[u8]); MAX_GROUPS] = [(0, &[]); MAX_GROUPS];
    let mut groups = 0usize;
    if tail_form >= 4 {
        if cursor + 2 > OBJECT_REGION_BYTES || region[cursor] != GROUP_TABLE_MARKER {
            return None;
        }
        groups = usize::from(region[cursor + 1]);
        if !(2..=MAX_GROUPS).contains(&groups) {
            return None;
        }
        cursor += 2;
        let user_bits: u8 = (1u8 << users) - 1;
        let mut primary_seen = 0u8;
        for index in 0..groups {
            if cursor + 5 > OBJECT_REGION_BYTES {
                return None;
            }
            let gid = u16::from_le_bytes([region[cursor], region[cursor + 1]]);
            let member_mask = region[cursor + 2];
            let primary_mask = region[cursor + 3];
            let name_len = usize::from(region[cursor + 4]);
            let end = cursor + 5 + name_len;
            if end > OBJECT_REGION_BYTES
                || member_mask & !user_bits != 0
                || primary_mask & !member_mask != 0
                || primary_seen & primary_mask != 0
            {
                return None;
            }
            let name = &region[cursor + 5..end];
            let builtin_ok = match index {
                0 => gid == ROOT_GID && name == b"root" && member_mask == 1 && primary_mask == 1,
                1 => gid == OPERATOR_GID && name == b"operator",
                _ => gid >= 2 && group_name_is_valid(name),
            };
            if !builtin_ok
                || group_table[..index]
                    .iter()
                    .any(|&(known_gid, known_name)| known_gid == gid || known_name == name)
            {
                return None;
            }
            primary_seen |= primary_mask;
            group_table[index] = (gid, name);
            cursor = end;
        }
        if primary_seen != user_bits {
            return None;
        }
    }
    if cursor + 2 > OBJECT_REGION_BYTES || region[cursor] != META_TABLE_MARKER {
        return None;
    }
    let metas = usize::from(region[cursor + 1]);
    if metas > MAX_META_ENTRIES {
        return None;
    }
    cursor += 2;
    let mut meta_table: [(&[u8], u16, u16); MAX_META_ENTRIES] = [(&[], 0, 0); MAX_META_ENTRIES];
    for slot in meta_table.iter_mut().take(metas) {
        // USR-05: v10 entries carry a gid between
        // mode and path_len; legacy entries do not.
        let header = if tail_form >= 4 { 7 } else { 5 };
        if cursor + header > OBJECT_REGION_BYTES {
            return None;
        }
        let owner = u16::from_le_bytes([region[cursor], region[cursor + 1]]);
        let mode = u16::from_le_bytes([region[cursor + 2], region[cursor + 3]]);
        let gid = if tail_form >= 4 {
            u16::from_le_bytes([region[cursor + 4], region[cursor + 5]])
        } else {
            0
        };
        let path_len = usize::from(region[cursor + header - 1]);
        let end = cursor + header + path_len;
        if end > OBJECT_REGION_BYTES || mode > 0o777 {
            return None;
        }
        if tail_form >= 4
            && !group_table[..groups]
                .iter()
                .any(|&(known_gid, _)| known_gid == gid)
        {
            return None;
        }
        let path = &region[cursor + header..end];
        if path != b"/" && !vfs_path_is_valid(path) {
            return None;
        }
        if !user_table[..users]
            .iter()
            .any(|&(uid, _, _, _)| uid == owner)
        {
            return None;
        }
        // The path must exist: root, a directory-table
        // entry, or a legacy flat object in the root.
        let exists = path == b"/"
            || table.iter().any(|&(_, entry)| entry == path)
            || (vfs_parent(path) == b"/"
                && (names.iter().any(|(name, _)| *name == vfs_basename(path))
                    || big_name == vfs_basename(path)));
        if !exists {
            return None;
        }
        *slot = (path, owner, mode);
        cursor = end;
    }
    for index in 0..metas {
        for other in index + 1..metas {
            if meta_table[index].0 == meta_table[other].0 {
                return None;
            }
        }
    }
    if tail_form >= 1 {
        // USR-04: password table, one entry per known
        // uid at most; a v7 record always carries at
        // least one digest (the writer only upgrades
        // on the first set). SVC-02: a v8 record may
        // carry an empty password table before its
        // unit table (units defined before any
        // password was set).
        if cursor + 2 > OBJECT_REGION_BYTES || region[cursor] != PASSWD_TABLE_MARKER {
            return None;
        }
        let entries = usize::from(region[cursor + 1]);
        if entries > users || (tail_form == 1 && entries == 0) {
            return None;
        }
        cursor += 2;
        let mut seen = [u16::MAX; MAX_USERS];
        for index in 0..entries {
            let end = cursor + 2 + PASSWD_SALT_BYTES + PASSWD_HASH_BYTES;
            if end > OBJECT_REGION_BYTES {
                return None;
            }
            let uid = u16::from_le_bytes([region[cursor], region[cursor + 1]]);
            if !user_table[..users]
                .iter()
                .any(|&(known, _, _, _)| known == uid)
                || seen.contains(&uid)
            {
                return None;
            }
            seen[index] = uid;
            cursor = end;
        }
    }
    if tail_form >= 2 {
        // SVC-02: unit table. The writer only
        // upgrades on the first define, so a v8
        // record always carries at least one unit
        // (a v9 record may carry an empty unit table
        // before its log ring); owners are known
        // users, images are in the spawnable set,
        // names unique, dependency masks acyclic
        // (self-dep included).
        if cursor + 2 > OBJECT_REGION_BYTES || region[cursor] != UNIT_TABLE_MARKER {
            return None;
        }
        let units = usize::from(region[cursor + 1]);
        if units > MAX_UNITS || (tail_form == 2 && units == 0) {
            return None;
        }
        cursor += 2;
        let mut unit_names: [&[u8]; MAX_UNITS] = [&[]; MAX_UNITS];
        let mut masks = [0u8; MAX_UNITS];
        for index in 0..units {
            if cursor + 10 > OBJECT_REGION_BYTES {
                return None;
            }
            let owner = u16::from_le_bytes([region[cursor], region[cursor + 1]]);
            let image = region[cursor + 2];
            let flags = region[cursor + 3];
            let policy = region[cursor + 4];
            let max_restarts = region[cursor + 5];
            let mask = region[cursor + 6];
            let last_exit = i16::from_le_bytes([region[cursor + 7], region[cursor + 8]]);
            let name_len = usize::from(region[cursor + 9]);
            let end = cursor + 10 + name_len;
            if end > OBJECT_REGION_BYTES
                || flags & !1 != 0
                || policy != UNIT_POLICY_NEVER && policy != UNIT_POLICY_ON_FAILURE
                || max_restarts > UNIT_MAX_RESTARTS
                || last_exit < UNIT_NEVER_RAN
                || !UNIT_IMAGES.contains(&image)
                || !user_table[..users]
                    .iter()
                    .any(|&(known, _, _, _)| known == owner)
            {
                return None;
            }
            let name = &region[cursor + 10..end];
            if !unit_name_is_valid(name) || unit_names[..index].contains(&name) {
                return None;
            }
            unit_names[index] = name;
            masks[index] = mask;
            cursor = end;
        }
        if !unit_masks_acyclic(&masks, units) {
            return None;
        }
    }
    if tail_form >= 3 {
        // LOG-01: log ring. The writer only upgrades
        // on the first event, so a v9 record always
        // carries at least one entry (a v10 record
        // may carry an empty ring before its group
        // semantics are the newest tail); sequences are
        // strictly increasing (oldest first), levels
        // and sources are in range, and every message
        // byte is in the sanitized charset, so a
        // torn or forged tail cannot smuggle console
        // escapes or a secret into `log` output.
        if cursor + 2 > OBJECT_REGION_BYTES || region[cursor] != LOG_TABLE_MARKER {
            return None;
        }
        let entries = usize::from(region[cursor + 1]);
        if entries > MAX_LOG_ENTRIES || (tail_form == 3 && entries == 0) {
            return None;
        }
        cursor += 2;
        let mut last_seq = 0u32;
        for _ in 0..entries {
            if cursor + 9 > OBJECT_REGION_BYTES {
                return None;
            }
            let seq = u32::from_le_bytes(region[cursor..cursor + 4].try_into().ok()?);
            let boot = u16::from_le_bytes([region[cursor + 4], region[cursor + 5]]);
            let level = region[cursor + 6];
            let source = region[cursor + 7];
            let msg_len = usize::from(region[cursor + 8]);
            let end = cursor + 9 + msg_len;
            if end > OBJECT_REGION_BYTES
                || seq <= last_seq
                || boot == 0
                || level > LOG_LEVEL_ERROR
                || source > LOG_SRC_INSTALL
                || msg_len == 0
                || msg_len > LOG_MSG_MAX_BYTES
                || !region[cursor + 9..end]
                    .iter()
                    .all(|&byte| log_msg_byte_is_valid(byte))
            {
                return None;
            }
            last_seq = seq;
            cursor = end;
        }
    }
    Some(cursor)
}

/// Validate a packed object region (the bytes after the
/// count byte are entries; the rest of the sector tail
/// must be zero padding). Returns the used length.
fn validate_object_region(region: &[u8; OBJECT_REGION_BYTES], version: u32) -> Option<usize> {
    let allow_big = version >= RECORD_VERSION_V4;
    let count = usize::from(region[0]);
    if count > MAX_OBJECTS || (count == 0 && !allow_big) {
        return None;
    }
    let mut cursor = 1usize;
    let mut names: [(&[u8], usize); MAX_OBJECTS] = [(&[], 0); MAX_OBJECTS];
    for slot in names.iter_mut().take(count) {
        if cursor + 2 > OBJECT_REGION_BYTES {
            return None;
        }
        let name_len = usize::from(region[cursor]);
        let data_len = usize::from(region[cursor + 1]);
        let end = cursor + 2 + name_len + data_len;
        if end > OBJECT_REGION_BYTES || data_len > OBJECT_DATA_MAX_BYTES {
            return None;
        }
        let name = &region[cursor + 2..cursor + 2 + name_len];
        if !object_name_is_valid(name) {
            return None;
        }
        *slot = (name, name_len);
        cursor = end;
    }
    for index in 0..count {
        for other in index + 1..count {
            if names[index].0 == names[other].0 {
                return None;
            }
        }
    }
    // STO-19: a v4 region may carry one big-object
    // descriptor tail after the small entries; a v3
    // region must end exactly at the small entries.
    let mut big_name: &[u8] = &[];
    if cursor < OBJECT_REGION_BYTES
        && region[cursor] != 0
        && !(version >= RECORD_VERSION_V5 && region[cursor] == VFS_TABLE_MARKER)
    {
        if !allow_big {
            return None;
        }
        let name_len = usize::from(region[cursor]);
        if name_len == 0 || name_len > OBJECT_NAME_MAX_BYTES {
            return None;
        }
        // Fixed fields after the name: total_len u16,
        // chunk_count u8, generation u64,
        // first_chunk_slot u32, total_crc u32.
        let fixed = cursor + 1 + name_len + 2 + 1 + 8 + 4 + 4;
        if fixed > OBJECT_REGION_BYTES {
            return None;
        }
        let name = &region[cursor + 1..cursor + 1 + name_len];
        if !object_name_is_valid(name) || names[..count].iter().any(|(entry, _)| *entry == name) {
            return None;
        }
        let at = cursor + 1 + name_len;
        let total_len = usize::from(u16::from_le_bytes([region[at], region[at + 1]]));
        let chunk_count = usize::from(region[at + 2]);
        let generation = u64::from_le_bytes(region[at + 3..at + 11].try_into().ok()?);
        let first_chunk_slot = u32::from_le_bytes(region[at + 11..at + 15].try_into().ok()?);
        if total_len == 0
            || total_len > BIG_OBJECT_MAX_BYTES
            || chunk_count == 0
            || chunk_count > BIG_OBJECT_MAX_CHUNKS
            || chunk_count != total_len.div_ceil(CHUNK_DATA_BYTES)
            || generation == 0
            || first_chunk_slot >= MAX_SLOT_COUNT
        {
            return None;
        }
        big_name = name;
        cursor = fixed + 4 * chunk_count;
        if cursor > OBJECT_REGION_BYTES {
            return None;
        }
    } else if version == RECORD_VERSION_V4 && count == 0 {
        // v4 with neither small objects nor a descriptor
        // is not a form this writer produces.
        return None;
    }
    // VFS-01: a v5 region carries a directory table
    // after the small entries/descriptor; earlier
    // versions must end exactly there. USR-02: a v6
    // region carries the same table (possibly empty,
    // when only users/metadata remain) followed by
    // the user and metadata tables.
    if version >= RECORD_VERSION_V5 {
        if cursor + 2 > OBJECT_REGION_BYTES || region[cursor] != VFS_TABLE_MARKER {
            return None;
        }
        let entries = usize::from(region[cursor + 1]);
        if entries > VFS_MAX_ENTRIES || (version == RECORD_VERSION_V5 && entries == 0) {
            return None;
        }
        cursor += 2;
        // Bounded entry index for cross-checks; paths
        // borrow the region, nothing is copied.
        let mut table: [(VfsKind, &[u8]); VFS_MAX_ENTRIES] = [(VfsKind::Dir, &[]); VFS_MAX_ENTRIES];
        for slot in table.iter_mut().take(entries) {
            if cursor + 2 > OBJECT_REGION_BYTES {
                return None;
            }
            let kind = VfsKind::from_byte(region[cursor])?;
            let path_len = usize::from(region[cursor + 1]);
            let end = cursor + 2 + path_len;
            if end > OBJECT_REGION_BYTES {
                return None;
            }
            let path = &region[cursor + 2..end];
            if !vfs_path_is_valid(path) {
                return None;
            }
            *slot = (kind, path);
            cursor = end;
        }
        for index in 0..entries {
            let (kind, path) = table[index];
            // Unique paths; unique file basenames (the
            // flat object namespace underneath).
            for &(other_kind, other_path) in &table[index + 1..entries] {
                if path == other_path
                    || (kind == VfsKind::File
                        && other_kind == VfsKind::File
                        && vfs_basename(path) == vfs_basename(other_path))
                {
                    return None;
                }
            }
            // A non-root parent must be a directory entry.
            let parent = vfs_parent(path);
            if parent != b"/"
                && !table[..entries]
                    .iter()
                    .any(|&(k, p)| k == VfsKind::Dir && p == parent)
            {
                return None;
            }
            match kind {
                VfsKind::File => {
                    // The backing object must exist.
                    let base = vfs_basename(path);
                    let backed =
                        names[..count].iter().any(|(name, _)| *name == base) || big_name == base;
                    if !backed {
                        return None;
                    }
                }
                VfsKind::Dir => {
                    // A root directory must not shadow a
                    // legacy flat object of the same name.
                    if parent == b"/" {
                        let base = vfs_basename(path);
                        if names[..count].iter().any(|(name, _)| *name == base) || big_name == base
                        {
                            return None;
                        }
                    }
                }
            }
        }
        if version >= RECORD_VERSION_V6 {
            cursor = validate_user_meta_tail(
                region,
                cursor,
                &names[..count],
                big_name,
                &table[..entries],
                match version {
                    RECORD_VERSION_V10 => 4,
                    RECORD_VERSION_V9 => 3,
                    RECORD_VERSION_V8 => 2,
                    RECORD_VERSION_V7 => 1,
                    _ => 0,
                },
            )?;
        }
    }
    if region[cursor..].iter().any(|&byte| byte != 0) {
        return None;
    }
    Some(cursor)
}

/// Why a sector is not a usable record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotClass {
    /// All-zero sector: never written (fresh disk).
    Empty,
    /// Valid magic, version, bounds and CRC.
    Valid,
    /// Non-zero but rejected: torn write or corruption. The
    /// slot is ignored and counted; last-good wins.
    Corrupt,
    /// FIX-02 (ADR-108): intact record (magic and CRC
    /// valid) in a format version this kernel does not
    /// understand. Never overwritten: it may carry a
    /// newer node's identity.
    Unsupported,
    /// STO-19: intact multi-sector object chunk sector
    /// (magic, bounds and sector CRC valid). Not a
    /// record; the descriptor in the last-good record
    /// decides whether the chain is usable.
    Chunk,
}

/// FIX-02 (ADR-108) mount classification. A disk with no
/// valid record is not automatically fresh: corruption and
/// unknown format versions must never silently mint a new
/// node identity over the old one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MountState {
    /// Every slot empty: initialise and generate identity.
    Fresh,
    /// Last-good present, no corrupt/unsupported slots.
    Healthy,
    /// Last-good present with corrupt slots (torn append):
    /// recover last-good, appends overwrite the torn slot.
    Degraded,
    /// No valid record and at least one corrupt slot:
    /// recovery only; no append, no new identity.
    Corrupt,
    /// No valid record and at least one intact record of
    /// an unknown version: recovery only, never overwrite.
    UnsupportedVersion,
    /// Last-good present but an unsupported-version record
    /// also exists: serve last-good read-only so the newer
    /// record is never overwritten by this kernel.
    ReadOnly,
    /// STO-02 (ADR-135): the disk carries a protective
    /// MBR (valid GPT or a GPT that failed validation).
    /// It is never used as the raw append-slot store:
    /// no append, no format, no new identity. Partition
    /// discovery is read-only; mounting a partition
    /// filesystem is future work.
    Partitioned,
    /// STO-01 (ADR-124): no usable block device was
    /// discovered at boot. The node runs degraded:
    /// identity unknown, every append refused classed,
    /// nothing claimed or written. Distinct from
    /// `Corrupt` (a device exists but its slots are bad).
    Absent,
}

impl MountState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fresh => "fresh",
            Self::Healthy => "healthy",
            Self::Degraded => "degraded",
            Self::Corrupt => "corrupt",
            Self::UnsupportedVersion => "unsupported-version",
            Self::ReadOnly => "read-only",
            Self::Partitioned => "partitioned",
            Self::Absent => "absent",
        }
    }

    /// Whether appends (boot record, note, identity
    /// generation) may write to this disk.
    pub const fn writable(self) -> bool {
        matches!(self, Self::Fresh | Self::Healthy | Self::Degraded)
    }

    /// STO-01 (ADR-124): whether the operator may
    /// explicitly format this disk (`format confirm`).
    /// Only recovery mounts qualify: corrupt,
    /// unsupported-version and read-only disks have no
    /// append path, so erasing them is the repair. A
    /// writable disk keeps its identity (format is
    /// refused, never a silent identity reset), a fresh
    /// disk needs no format, and an absent device has
    /// nothing to erase.
    pub const fn format_eligible(self) -> bool {
        matches!(
            self,
            Self::Corrupt | Self::UnsupportedVersion | Self::ReadOnly
        )
    }
}

/// Note payload legality: bounded printable ASCII (space
/// through tilde), so console replies stay byte-exact.
pub fn note_is_valid(note: &[u8]) -> bool {
    !note.is_empty()
        && note.len() <= NOTE_MAX_BYTES
        && note.iter().all(|&byte| (0x20..=0x7e).contains(&byte))
}

/// Generate a node identity from a guest-supplied entropy
/// seed (TSC mixed with discovered device/root facts at
/// first boot). SplitMix64 finalizer; the result is never
/// zero, so 0 stays the unambiguous "not generated" value.
/// This is an identity, not a secret: it is reported on the
/// console and in records by design.
pub fn generate_node_id(seed: u64) -> u64 {
    let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    if z == 0 {
        0x5a59_524f_5330_3031
    } else {
        z
    }
}

/// Encode one record into a zeroed sector with its CRC.
pub fn encode_record(record: &Record) -> [u8; SECTOR_BYTES] {
    let mut sector = [0u8; SECTOR_BYTES];
    sector[..8].copy_from_slice(RECORD_MAGIC);
    let version = if record.objects_len == 0 {
        RECORD_VERSION
    } else if record.has_group_table() {
        RECORD_VERSION_V10
    } else if record.log_count() > 0 {
        RECORD_VERSION_V9
    } else if record.unit_count() > 0 {
        RECORD_VERSION_V8
    } else if record.passwd_count() > 0 {
        RECORD_VERSION_V7
    } else if record.has_user_table() {
        RECORD_VERSION_V6
    } else if record.vfs_entry_count() > 0 {
        RECORD_VERSION_V5
    } else if record.big_object().is_some() {
        RECORD_VERSION_V4
    } else {
        RECORD_VERSION_V3
    };
    sector[8..12].copy_from_slice(&version.to_le_bytes());
    sector[12..16].copy_from_slice(&(record.note_len as u32).to_le_bytes());
    sector[16..24].copy_from_slice(&record.seq.to_le_bytes());
    sector[24..32].copy_from_slice(&record.boot_count.to_le_bytes());
    sector[NODE_ID_OFFSET..NODE_ID_OFFSET + 8].copy_from_slice(&record.node_id.to_le_bytes());
    sector[NOTE_OFFSET..NOTE_OFFSET + record.note_len]
        .copy_from_slice(&record.note[..record.note_len]);
    sector[OBJECTS_OFFSET..OBJECTS_OFFSET + record.objects_len]
        .copy_from_slice(&record.objects[..record.objects_len]);
    let crc = sector_crc(&sector);
    sector[CRC_OFFSET..CRC_OFFSET + 4].copy_from_slice(&crc.to_le_bytes());
    sector
}

/// Classify and decode one sector. Every field is bounds- and
/// CRC-checked; a single flipped byte anywhere is `Corrupt`.
pub fn decode_sector(sector: &[u8; SECTOR_BYTES]) -> (SlotClass, Option<Record>) {
    if sector.iter().all(|&byte| byte == 0) {
        return (SlotClass::Empty, None);
    }
    // STO-19: chunk sectors are chain members, not
    // records and not corruption. A torn chunk (magic
    // present, CRC/bounds bad) falls through to the
    // record checks and classes corrupt, so the mount
    // degrades and the previous last-good wins.
    if decode_chunk(sector).is_some() {
        return (SlotClass::Chunk, None);
    }
    let stored_crc = u32::from_le_bytes([
        sector[CRC_OFFSET],
        sector[CRC_OFFSET + 1],
        sector[CRC_OFFSET + 2],
        sector[CRC_OFFSET + 3],
    ]);
    let version = u32::from_le_bytes([sector[8], sector[9], sector[10], sector[11]]);
    if &sector[..8] == RECORD_MAGIC
        && version != RECORD_VERSION
        && version != RECORD_VERSION_V1
        && version != RECORD_VERSION_V3
        && version != RECORD_VERSION_V4
        && version != RECORD_VERSION_V5
        && version != RECORD_VERSION_V6
        && version != RECORD_VERSION_V7
        && version != RECORD_VERSION_V8
        && version != RECORD_VERSION_V9
        && version != RECORD_VERSION_V10
        && stored_crc == sector_crc(sector)
    {
        return (SlotClass::Unsupported, None);
    }
    if &sector[..8] != RECORD_MAGIC
        || (version != RECORD_VERSION
            && version != RECORD_VERSION_V1
            && version != RECORD_VERSION_V3
            && version != RECORD_VERSION_V4
            && version != RECORD_VERSION_V5
            && version != RECORD_VERSION_V6
            && version != RECORD_VERSION_V7
            && version != RECORD_VERSION_V8
            && version != RECORD_VERSION_V9
            && version != RECORD_VERSION_V10)
        || stored_crc != sector_crc(sector)
    {
        return (SlotClass::Corrupt, None);
    }
    let node_id = if version != RECORD_VERSION_V1 {
        u64::from_le_bytes([
            sector[NODE_ID_OFFSET],
            sector[NODE_ID_OFFSET + 1],
            sector[NODE_ID_OFFSET + 2],
            sector[NODE_ID_OFFSET + 3],
            sector[NODE_ID_OFFSET + 4],
            sector[NODE_ID_OFFSET + 5],
            sector[NODE_ID_OFFSET + 6],
            sector[NODE_ID_OFFSET + 7],
        ])
    } else {
        0
    };
    let note_len = u32::from_le_bytes([sector[12], sector[13], sector[14], sector[15]]) as usize;
    let seq = u64::from_le_bytes([
        sector[16], sector[17], sector[18], sector[19], sector[20], sector[21], sector[22],
        sector[23],
    ]);
    let boot_count = u64::from_le_bytes([
        sector[24], sector[25], sector[26], sector[27], sector[28], sector[29], sector[30],
        sector[31],
    ]);
    // FS-01: v1/v2 sectors keep a zero object region;
    // v3 must carry a well-formed packed region and a
    // node identity, exactly like v2.
    let mut region = [0u8; OBJECT_REGION_BYTES];
    region.copy_from_slice(&sector[OBJECTS_OFFSET..]);
    let objects_len = if version >= RECORD_VERSION_V3 {
        match validate_object_region(&region, version) {
            Some(used) => used,
            None => return (SlotClass::Corrupt, None),
        }
    } else if region.iter().any(|&byte| byte != 0) {
        return (SlotClass::Corrupt, None);
    } else {
        0
    };
    if note_len > NOTE_MAX_BYTES
        || seq == 0
        || boot_count == 0
        || (note_len > 0 && !note_is_valid(&sector[NOTE_OFFSET..NOTE_OFFSET + note_len]))
        || sector[NOTE_OFFSET + note_len..CRC_OFFSET]
            .iter()
            .any(|&byte| byte != 0)
        || (version != RECORD_VERSION_V1 && node_id == 0)
        || sector[CRC_OFFSET + 4..NODE_ID_OFFSET]
            .iter()
            .any(|&byte| byte != 0)
        || (version == RECORD_VERSION_V1
            && sector[NODE_ID_OFFSET..NODE_ID_OFFSET + 8]
                .iter()
                .any(|&byte| byte != 0))
    {
        return (SlotClass::Corrupt, None);
    }
    let mut record = Record {
        seq,
        boot_count,
        node_id,
        note_len,
        note: [0; NOTE_MAX_BYTES],
        objects_len,
        objects: [0; OBJECT_REGION_BYTES],
    };
    record.note[..note_len].copy_from_slice(&sector[NOTE_OFFSET..NOTE_OFFSET + note_len]);
    record.objects[..objects_len].copy_from_slice(&region[..objects_len]);
    (SlotClass::Valid, Some(record))
}

/// Mount scan result over all slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MountScan {
    /// Highest-sequence valid record and its slot, if any.
    pub best: Option<(usize, Record)>,
    /// STO-09: first nonzero node identity seen among
    /// valid records (0 = none yet).
    pub first_node_id: u64,
    /// STO-09: two valid records carry different nonzero
    /// node identities. On a formatted data store this
    /// is a duplicate-identity refusal, never a silent
    /// highest-sequence win.
    pub identity_conflict: bool,
    pub valid_slots: u64,
    pub empty_slots: u64,
    pub corrupt_slots: u64,
    pub unsupported_slots: u64,
    /// STO-19: intact chunk sectors seen.
    pub chunk_slots: u64,
}

/// Scan every slot; the valid record with the highest
/// sequence is last-good. Ties (impossible from this writer,
/// possible after corruption) keep the lower slot.
impl MountScan {
    pub const fn new() -> Self {
        Self {
            best: None,
            first_node_id: 0,
            identity_conflict: false,
            valid_slots: 0,
            empty_slots: 0,
            corrupt_slots: 0,
            unsupported_slots: 0,
            chunk_slots: 0,
        }
    }

    /// Reset in place: a `MountScan` temporary is ~0.5 KiB
    /// and must not sit on the bootstrap stack in the
    /// dispatcher call chain (32 KiB headroom gate).
    pub fn reset(&mut self) {
        self.best = None;
        self.first_node_id = 0;
        self.identity_conflict = false;
        self.valid_slots = 0;
        self.empty_slots = 0;
        self.corrupt_slots = 0;
        self.unsupported_slots = 0;
        self.chunk_slots = 0;
    }

    /// Fold one slot into the scan; identical accounting to
    /// `scan_slots`, for callers that read slots one at a
    /// time instead of buffering the whole store.
    pub fn observe(&mut self, index: usize, sector: &[u8; SECTOR_BYTES]) {
        match decode_sector(sector) {
            (SlotClass::Empty, _) => self.empty_slots += 1,
            (SlotClass::Corrupt, _) => self.corrupt_slots += 1,
            (SlotClass::Unsupported, _) => self.unsupported_slots += 1,
            (SlotClass::Chunk, _) => self.chunk_slots += 1,
            (SlotClass::Valid, Some(record)) => {
                self.valid_slots += 1;
                if record.node_id != 0 {
                    if self.first_node_id == 0 {
                        self.first_node_id = record.node_id;
                    } else if self.first_node_id != record.node_id {
                        self.identity_conflict = true;
                    }
                }
                let better = match self.best {
                    None => true,
                    Some((_, best)) => record.seq > best.seq,
                };
                if better {
                    self.best = Some((index, record));
                }
            }
            (SlotClass::Valid, None) => self.corrupt_slots += 1,
        }
    }
}

impl MountScan {
    /// FIX-02 classification (see `MountState`).
    pub fn mount_state(&self) -> MountState {
        match (
            self.best.is_some(),
            self.corrupt_slots,
            self.unsupported_slots,
        ) {
            (true, _, unsupported) if unsupported > 0 => MountState::ReadOnly,
            (true, 0, _) => MountState::Healthy,
            (true, _, _) => MountState::Degraded,
            (false, _, unsupported) if unsupported > 0 => MountState::UnsupportedVersion,
            (false, corrupt, _) if corrupt > 0 || self.chunk_slots > 0 => MountState::Corrupt,
            (false, _, _) => MountState::Fresh,
        }
    }
}

/// STO-09 (ADR-142): store-identity classification on a
/// formatted, identity-matching data partition. The
/// provisioned store identity is the install-plan target
/// identity itself (which already binds capacity, GPT
/// GUIDs/ranges and bootloader facts), persisted as the
/// record node identity by the first boot append.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreIdentity {
    /// No valid identity yet (empty store, or only torn
    /// slots from a power-lost provision append): the
    /// boot append provisions the plan identity. Only
    /// legal because the consent format erased the slots
    /// and the journal identity already matched.
    Provision,
    /// Last-good identity equals the plan identity:
    /// reuse verbatim, never rewrite.
    Reuse,
    /// Last-good identity differs from the plan identity:
    /// fail closed, read-only, no append.
    Mismatch,
    /// Valid records disagree on identity: fail closed.
    Duplicate,
    /// An intact unknown-version record exists: the
    /// FIX-02 read-only rule, never overwritten.
    Unsupported,
}

impl StoreIdentity {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Provision => "provisioned",
            Self::Reuse => "reused",
            Self::Mismatch => "mismatch",
            Self::Duplicate => "duplicate",
            Self::Unsupported => "unsupported",
        }
    }

    /// Whether the store may append under this identity.
    pub const fn writable(self) -> bool {
        matches!(self, Self::Provision | Self::Reuse)
    }
}

impl MountScan {
    /// Classify against the install-plan identity.
    pub fn store_identity(&self, plan_identity: u64) -> StoreIdentity {
        if self.unsupported_slots > 0 {
            return StoreIdentity::Unsupported;
        }
        if self.identity_conflict {
            return StoreIdentity::Duplicate;
        }
        match self.best {
            None => StoreIdentity::Provision,
            Some((_, record)) if record.node_id == plan_identity => StoreIdentity::Reuse,
            Some((_, record)) if record.node_id == 0 => StoreIdentity::Provision,
            Some(_) => StoreIdentity::Mismatch,
        }
    }
}

pub fn scan_slots(slots: &[[u8; SECTOR_BYTES]; SLOT_COUNT]) -> MountScan {
    let mut scan = MountScan::new();
    for (index, sector) in slots.iter().enumerate() {
        scan.observe(index, sector);
    }
    scan
}

/// Block request kinds through the bounded queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockOp {
    Read,
    Write,
    Flush,
}

impl BlockOp {
    // Host-model surface; the guest adapter logs ops by class.
    #[allow(dead_code)]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Flush => "flush",
        }
    }
}

/// One queued block request (sector is ignored for flush).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockRequest {
    pub op: BlockOp,
    pub sector: u64,
}

/// Bounded FIFO request queue with exact accounting. The
/// guest mounts synchronously and polls later requests from
/// the dispatcher. A single bounce buffer means the queue
/// never holds more than one request in production, and the
/// depth bound is the classed-refusal contract.
pub struct RequestQueue {
    entries: [Option<BlockRequest>; QUEUE_DEPTH],
    head: usize,
    len: usize,
    submitted: u64,
    completed: u64,
    refused: u64,
    /// REC-01: head requests abandoned after a device
    /// error/timeout (counted, never completed).
    abandoned: u64,
}

impl Default for RequestQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl RequestQueue {
    pub const fn new() -> Self {
        Self {
            entries: [None; QUEUE_DEPTH],
            head: 0,
            len: 0,
            submitted: 0,
            completed: 0,
            refused: 0,
            abandoned: 0,
        }
    }

    /// Claim the device's single bounce frame only for a valid transfer.
    /// No invalid request may leave a pending head or count as submitted.
    pub fn submit_device(&mut self, request: BlockRequest, capacity: u64, has_data: bool) -> bool {
        let valid = match request.op {
            BlockOp::Read => !has_data && request.sector < capacity,
            BlockOp::Write => has_data && request.sector < capacity,
            BlockOp::Flush => !has_data && capacity != 0,
        };
        if !valid || !self.is_empty() {
            self.refused += 1;
            return false;
        }
        self.submit(request)
    }

    /// Queue one request; `false` (counted) when full.
    pub fn submit(&mut self, request: BlockRequest) -> bool {
        if self.len == QUEUE_DEPTH {
            self.refused += 1;
            return false;
        }
        let tail = (self.head + self.len) % QUEUE_DEPTH;
        self.entries[tail] = Some(request);
        self.len += 1;
        self.submitted += 1;
        true
    }

    /// The head request awaiting execution, if any.
    pub fn head(&self) -> Option<BlockRequest> {
        if self.len == 0 {
            None
        } else {
            self.entries[self.head]
        }
    }

    /// Complete the head request; returns it for accounting.
    pub fn complete(&mut self) -> Option<BlockRequest> {
        let request = self.head()?;
        self.entries[self.head] = None;
        self.head = (self.head + 1) % QUEUE_DEPTH;
        self.len -= 1;
        self.completed += 1;
        Some(request)
    }

    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn submitted(&self) -> u64 {
        self.submitted
    }

    pub fn completed(&self) -> u64 {
        self.completed
    }

    pub fn refused(&self) -> u64 {
        self.refused
    }

    /// REC-01 (ADR-115): abandon the head request after
    /// a device error or I/O deadline expiry. The
    /// request is counted abandoned, never completed,
    /// and the queue is empty for the degraded device
    /// (which refuses further appends at the mount).
    /// The DMA bounce frame stays claimed by the
    /// retained device state; nothing is recycled
    /// under a possibly-live device transfer.
    pub fn abandon(&mut self) -> Option<BlockRequest> {
        let request = self.head()?;
        self.entries[self.head] = None;
        self.head = (self.head + 1) % QUEUE_DEPTH;
        self.len -= 1;
        self.abandoned += 1;
        Some(request)
    }

    pub fn abandoned(&self) -> u64 {
        self.abandoned
    }
}

/// Block-device contract used by the tiny filesystem. The
/// ramdisk below implements it for host tests; the guest
/// virtio-blk adapter implements the same three operations
/// with DMA and polling completion.
// NV-07a host-modelled device surface (ramdisk below);
// the guest virtio adapter implements the same contract
// through its own fallible request path.
#[allow(dead_code)]
pub trait BlockDevice {
    fn read_sector(&mut self, sector: u64, out: &mut [u8; SECTOR_BYTES]) -> bool;
    fn write_sector(&mut self, sector: u64, data: &[u8; SECTOR_BYTES]) -> bool;
    fn flush(&mut self) -> bool;
}

/// NV-07a ramdisk: fixed sectors in memory, host-modelled.
/// Proves the block/filesystem API without PCI or DMA.
#[allow(dead_code)]
pub struct RamDisk {
    pub sectors: [[u8; SECTOR_BYTES]; SLOT_COUNT],
    pub reads: u64,
    pub writes: u64,
    pub flushes: u64,
}

impl Default for RamDisk {
    fn default() -> Self {
        Self::new()
    }
}

impl RamDisk {
    pub const fn new() -> Self {
        Self {
            sectors: [[0; SECTOR_BYTES]; SLOT_COUNT],
            reads: 0,
            writes: 0,
            flushes: 0,
        }
    }
}

impl BlockDevice for RamDisk {
    fn read_sector(&mut self, sector: u64, out: &mut [u8; SECTOR_BYTES]) -> bool {
        match self.sectors.get(sector as usize) {
            Some(data) => {
                out.copy_from_slice(data);
                self.reads += 1;
                true
            }
            None => false,
        }
    }

    fn write_sector(&mut self, sector: u64, data: &[u8; SECTOR_BYTES]) -> bool {
        match self.sectors.get_mut(sector as usize) {
            Some(slot) => {
                slot.copy_from_slice(data);
                self.writes += 1;
                true
            }
            None => false,
        }
    }

    fn flush(&mut self) -> bool {
        self.flushes += 1;
        true
    }
}

/// Mounted tiny-filesystem state: the last-good record, the
/// next append slot and exact operation accounting. The
/// guest keeps one of these in the unified context; every
/// append goes through the request queue and the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoreState {
    pub record: Record,
    pub next_slot: usize,
    /// STO-19: slot of the last-good header record, so
    /// span allocation never overwrites it or the live
    /// big-object chunk slots.
    pub last_slot: u32,
    /// STO-18: mounted slot capacity (legacy 16, or the
    /// journal-recorded data-partition capacity).
    pub slot_capacity: u32,
    pub mount_state: MountState,
    pub valid_slots: u64,
    pub corrupt_slots: u64,
    pub unsupported_slots: u64,
    pub note_at_boot: bool,
    pub reads: u64,
    pub writes: u64,
    pub flushes: u64,
    /// REC-01: contained device I/O failures this boot
    /// (error completion, submit refusal, deadline).
    pub io_failures: u64,
    /// STO-01: completed confirmed formats this boot
    /// (exact request/flush accounting distinguishes a
    /// format boot from a boot-append boot).
    pub formats: u64,
}

/// VFS-01: one directory-table change applied while
/// rebuilding a record region.
#[derive(Clone, Copy)]
enum VfsAction<'a> {
    Keep,
    /// Add one entry, plus an optional second
    /// directory (USR-02 home provisioning adds
    /// `/home` and the home directory in one append).
    Add {
        kind: VfsKind,
        path: &'a [u8],
        second_dir: Option<&'a [u8]>,
    },
    Remove(&'a [u8]),
    Rename(&'a [u8], &'a [u8]),
}

/// USR-02: one user/metadata-table change applied
/// while rebuilding a record region, in the same
/// append as the directory-table change.
#[derive(Clone, Copy)]
enum TailEdit<'a> {
    Keep,
    CreateUser {
        uid: u16,
        name: &'a [u8],
        home: &'a [u8],
    },
    DisableUser(&'a [u8]),
    SetMeta {
        path: &'a [u8],
        owner: u16,
        gid: u16,
        mode: u16,
        /// USR-05: materialize the v10 group table
        /// in this append (chgrp, and chown so the
        /// preserved gid becomes explicit). Plain
        /// chmod/create on a legacy record keeps the
        /// implicit owner-primary gid and old form.
        materialize_groups: bool,
    },
    /// USR-05: append one group (validated by
    /// `group_create_record` before the rebuild).
    CreateGroup {
        gid: u16,
        name: &'a [u8],
    },
    /// USR-05: add a user (by table index) as an
    /// additional member of a group.
    AddMember {
        user_index: usize,
        gid: u16,
    },
    /// USR-05: remove an additional membership
    /// (never the primary; validated before).
    RemoveMember {
        user_index: usize,
        gid: u16,
    },
    /// USR-05: make a group the user's primary
    /// (adding membership if needed).
    SetPrimary {
        user_index: usize,
        gid: u16,
    },
    /// USR-04: replace (or create) one user's
    /// salted password digest. The plaintext never
    /// reaches the record.
    SetPassword {
        uid: u16,
        salt: [u8; PASSWD_SALT_BYTES],
        hash: [u8; PASSWD_HASH_BYTES],
    },
    /// SVC-02: append one service unit (validated by
    /// `unit_define_record` before the rebuild).
    DefineUnit {
        name: &'a [u8],
        owner_uid: u16,
        image: u8,
        policy: u8,
        max_restarts: u8,
        depends_mask: u8,
    },
    /// SVC-02: set one unit's autostart flag.
    SetUnitAutostart {
        name: &'a [u8],
        autostart: bool,
    },
    /// SVC-02: persist one unit's last exit status.
    RecordUnitExit {
        name: &'a [u8],
        status: i16,
    },
    /// LOG-01: append one sanitized log entry
    /// (ring wrap drops the oldest). `boot` is the
    /// boot counter the new record carries.
    AppendLog {
        level: u8,
        source: u8,
        boot: u16,
        msg: &'a [u8],
    },
}

impl StoreState {
    /// Mount from a slot scan, before the boot append: the
    /// boot counter is the last-good counter (0 when no
    /// valid record exists; the mount state distinguishes
    /// fresh from corrupt/unsupported, FIX-02) and the
    /// next slot follows the
    /// last-good slot, overwriting any torn successor first.
    pub fn mount(scan: &MountScan) -> Self {
        match scan.best {
            Some((slot, record)) => Self {
                record,
                next_slot: (slot + 1) % SLOT_COUNT,
                last_slot: slot as u32,
                slot_capacity: SLOT_COUNT as u32,
                mount_state: scan.mount_state(),
                valid_slots: scan.valid_slots,
                corrupt_slots: scan.corrupt_slots,
                unsupported_slots: scan.unsupported_slots,
                note_at_boot: record.note_len > 0,
                reads: 0,
                writes: 0,
                flushes: 0,
                io_failures: 0,
                formats: 0,
            },
            None => Self {
                record: Record::EMPTY,
                next_slot: 0,
                last_slot: 0,
                slot_capacity: SLOT_COUNT as u32,
                mount_state: scan.mount_state(),
                valid_slots: scan.valid_slots,
                corrupt_slots: scan.corrupt_slots,
                unsupported_slots: scan.unsupported_slots,
                note_at_boot: false,
                reads: 0,
                writes: 0,
                flushes: 0,
                io_failures: 0,
                formats: 0,
            },
        }
    }

    /// STO-02 (ADR-135): the partitioned-disk state.
    /// Empty record, identity unknown, appends and
    /// format refused at the mount; the GPT structures
    /// and partition contents are left byte-identical.
    pub fn partitioned() -> Self {
        Self {
            record: Record::EMPTY,
            next_slot: 0,
            last_slot: 0,
            slot_capacity: SLOT_COUNT as u32,
            mount_state: MountState::Partitioned,
            valid_slots: 0,
            corrupt_slots: 0,
            unsupported_slots: 0,
            note_at_boot: false,
            reads: 0,
            writes: 0,
            flushes: 0,
            io_failures: 0,
            formats: 0,
        }
    }

    /// STO-01 (ADR-124): the degraded no-disk state.
    /// Empty record, identity unknown, appends and
    /// format refused at the mount; reads serve empty.
    pub fn absent() -> Self {
        Self {
            record: Record::EMPTY,
            next_slot: 0,
            last_slot: 0,
            slot_capacity: SLOT_COUNT as u32,
            mount_state: MountState::Absent,
            valid_slots: 0,
            corrupt_slots: 0,
            unsupported_slots: 0,
            note_at_boot: false,
            reads: 0,
            writes: 0,
            flushes: 0,
            io_failures: 0,
            formats: 0,
        }
    }

    /// STO-08 (ADR-141): mount a scan taken at an offset
    /// inside a formatted data partition. The region
    /// must hold every slot; otherwise the mount is
    /// partitioned/refused rather than partially usable.
    /// The region itself lives in the guest's static
    /// install workspace, not in this state, so the
    /// dispatcher context does not grow (STO-07 lesson).
    pub fn mount_at(scan: &MountScan, base_lba: u64, end_lba: u64, slot_capacity: u32) -> Self {
        let mut state = Self::partitioned();
        state.mount_at_into(scan, base_lba, end_lba, slot_capacity);
        state.reads = 0;
        state.writes = 0;
        state.flushes = 0;
        state.io_failures = 0;
        state.formats = 0;
        state
    }

    /// In-place `mount_at`: no `StoreState`/`MountScan`
    /// temporary on the bootstrap stack (the owner log
    /// for PR #92 showed 31976 bytes headroom, 792 below
    /// the 32 KiB gate, after by-value mount temporaries
    /// enlarged the production/service frames). I/O
    /// counters are preserved, so a same-boot remount
    /// after install-format keeps its accounting.
    pub fn mount_at_into(
        &mut self,
        scan: &MountScan,
        base_lba: u64,
        end_lba: u64,
        slot_capacity: u32,
    ) {
        if slot_capacity < SLOT_COUNT as u32
            || slot_capacity > MAX_SLOT_COUNT
            || end_lba < base_lba.saturating_add(u64::from(slot_capacity))
        {
            self.record = Record::EMPTY;
            self.next_slot = 0;
            self.last_slot = 0;
            self.mount_state = MountState::Partitioned;
            self.valid_slots = 0;
            self.corrupt_slots = 0;
            self.unsupported_slots = 0;
            self.note_at_boot = false;
            self.slot_capacity = SLOT_COUNT as u32;
            return;
        }
        self.slot_capacity = slot_capacity;
        match scan.best {
            Some((slot, record)) => {
                self.record = record;
                self.last_slot = slot as u32;
                self.next_slot = (slot + 1) % slot_capacity as usize;
                self.note_at_boot = record.note_len > 0;
            }
            None => {
                self.record = Record::EMPTY;
                self.next_slot = 0;
                self.last_slot = 0;
                self.note_at_boot = false;
            }
        }
        self.mount_state = scan.mount_state();
        self.valid_slots = scan.valid_slots;
        self.corrupt_slots = scan.corrupt_slots;
        self.unsupported_slots = scan.unsupported_slots;
    }

    /// STO-09 (ADR-142): apply the store-identity
    /// classification to the mounted state, in place.
    /// Kept out of the guest production frame: the
    /// bootstrap-stack headroom gate has failed twice
    /// (PR #91/#92) when mount logic grew that frame.
    #[inline(never)]
    pub fn apply_store_identity(&mut self, identity: StoreIdentity, plan_identity: u64) {
        match identity {
            StoreIdentity::Provision => {
                // A corrupt-only scan is the torn provision
                // append, not a legacy corrupt disk: the
                // format erased the slots and the journal
                // identity already matched.
                if self.mount_state == MountState::Corrupt {
                    self.mount_state = MountState::Degraded;
                }
                self.record.node_id = plan_identity;
            }
            StoreIdentity::Reuse | StoreIdentity::Unsupported => {}
            StoreIdentity::Mismatch | StoreIdentity::Duplicate => {
                // Fail closed: last-good serves reads,
                // every append refuses, identity is never
                // overwritten.
                self.mount_state = MountState::ReadOnly;
            }
        }
    }

    /// Absolute LBA for `slot`, checked against the
    /// mounted region. Every write sink uses this.
    pub fn slot_lba(base_lba: u64, end_lba: u64, slot_capacity: u32, slot: usize) -> Option<u64> {
        if slot >= slot_capacity as usize {
            return None;
        }
        let lba = base_lba.checked_add(slot as u64)?;
        (lba < end_lba).then_some(lba)
    }

    /// FIX-02: whether appends may write to this disk.
    pub fn writable(&self) -> bool {
        self.mount_state.writable()
    }

    /// STO-01 (ADR-124): the fresh record a confirmed
    /// format writes after erasing every slot, or
    /// `None` when this mount may not be formatted
    /// (see `MountState::format_eligible`). Sequence
    /// and boot counter restart at 1 and a new node
    /// identity is generated from `seed`: formatting
    /// is an explicit identity reset, which is exactly
    /// why it needs operator confirmation and why a
    /// writable disk refuses it.
    pub fn format_record(&self, seed: u64) -> Option<Record> {
        if !self.mount_state.format_eligible() {
            return None;
        }
        Some(Record {
            seq: 1,
            boot_count: 1,
            node_id: generate_node_id(seed),
            ..Record::EMPTY
        })
    }

    /// STO-01: commit a completed format (all slots
    /// erased, fresh record written at slot 0 and
    /// flushed): the mount is healthy again and the
    /// append cursor follows the fresh record.
    pub fn commit_format(&mut self, record: Record) {
        self.formats += 1;
        self.record = record;
        self.last_slot = 0;
        self.next_slot = 1 % (self.slot_capacity.max(1) as usize);
        self.mount_state = MountState::Healthy;
        self.valid_slots = 1;
        self.corrupt_slots = 0;
        self.unsupported_slots = 0;
        self.note_at_boot = false;
    }

    /// REC-01 (ADR-115): a device I/O failure degrades
    /// the mount to read-only recovery: last-good keeps
    /// serving reads, appends refuse classed (-EPERM
    /// at the syscall, mount=read-only), and the node
    /// stays up. A mount already in recovery keeps its
    /// exact state (corrupt/unsupported identity rules
    /// are never weakened by a later device error).
    /// Returns the mount state after degradation.
    pub fn note_io_failure(&mut self) -> MountState {
        self.io_failures += 1;
        if self.mount_state.writable() {
            self.mount_state = MountState::ReadOnly;
        }
        self.mount_state
    }

    /// FIX-STO-01 (ADR-126): the sequence number the
    /// next append would carry, or `None` when the
    /// persisted counter is exhausted. Sequence 0 is
    /// invalid on decode, so wrapping `u64::MAX + 1`
    /// would write a record the next mount classes
    /// corrupt; every append path refuses instead.
    fn next_seq(&self) -> Option<u64> {
        self.record.seq.checked_add(1)
    }

    /// REF-04 (ADR-128): the single next-record builder.
    /// Every append path (boot, note, fs put/delete)
    /// starts here: checked sequence advance, identity,
    /// boot counter, note and objects preserved verbatim
    /// from last-good; the caller then mutates only its
    /// own fields. `None` on sequence exhaustion, so no
    /// path can wrap to the invalid 0 or mint identity.
    fn next_record(&self) -> Option<Record> {
        Some(Record {
            seq: self.next_seq()?,
            ..self.record
        })
    }

    /// The record to append for the boot-counter increment:
    /// sequence and boot counter advance by one, note kept.
    /// `None` when either persisted counter is exhausted
    /// (FIX-STO-01): the caller skips the boot append and
    /// serves the last-good record instead of wrapping.
    pub fn boot_record(&self) -> Option<Record> {
        let mut record = self.next_record()?;
        record.boot_count = self.record.boot_count.checked_add(1)?;
        // LOG-01: the boot event rides the same
        // append as the boot-counter increment, so
        // it is atomic with it and costs no extra
        // sequence. Best-effort: a packed region too
        // full for the log tail keeps the verbatim
        // record instead of failing the boot append.
        if self.writable() {
            let boot = u16::try_from(record.boot_count).unwrap_or(u16::MAX);
            if let Ok(logged) =
                self.log_record_on(record, LOG_LEVEL_INFO, LOG_SRC_BOOT, boot, b"boot")
            {
                return Some(logged);
            }
        }
        Some(record)
    }

    /// LOG-01: rebuild `base`'s packed region with
    /// one log entry appended (ring wrap drops the
    /// oldest). The message is sanitized here:
    /// truncated to the bound, every byte outside
    /// `[a-z0-9._-]` folded to `_`, so no caller can
    /// persist a secret or console escape verbatim.
    fn log_record_on(
        &self,
        mut base: Record,
        level: u8,
        source: u8,
        boot: u16,
        msg: &[u8],
    ) -> Result<Record, FsError> {
        if level > LOG_LEVEL_ERROR || source > LOG_SRC_INSTALL || msg.is_empty() {
            return Err(FsError::InvalidData);
        }
        let mut clean = [b'_'; LOG_MSG_MAX_BYTES];
        let clean_len = msg.len().min(LOG_MSG_MAX_BYTES);
        for (slot, &byte) in clean.iter_mut().zip(&msg[..clean_len]) {
            let lowered = byte.to_ascii_lowercase();
            *slot = if log_msg_byte_is_valid(lowered) {
                lowered
            } else {
                b'_'
            };
        }
        let mut objects = [0u8; OBJECT_REGION_BYTES];
        let cursor = self
            .record
            .vfs_table_offset()
            .unwrap_or(self.record.objects_len);
        let cursor = if cursor == 0 { 1 } else { cursor };
        objects[..cursor].copy_from_slice(&self.record.objects[..cursor]);
        let len = self
            .write_vfs_table(
                &mut objects,
                cursor,
                VfsAction::Keep,
                TailEdit::AppendLog {
                    level,
                    source,
                    boot,
                    msg: &clean[..clean_len],
                },
            )
            .ok_or(FsError::Full)?;
        base.objects_len = len;
        base.objects = objects;
        Ok(base)
    }

    /// LOG-01: append one system-log event in its
    /// own record (flush before return at the
    /// syscall layer). Refused classed on a
    /// read-only mount or a full packed region;
    /// callers treat event logging as best-effort
    /// and never fail the operation being logged.
    pub fn log_append_record(&self, level: u8, source: u8, msg: &[u8]) -> Result<Record, FsError> {
        if !self.writable() {
            return Err(FsError::ReadOnly);
        }
        let base = self.next_record().ok_or(FsError::SequenceExhausted)?;
        let boot = u16::try_from(self.record.boot_count).unwrap_or(u16::MAX);
        self.log_record_on(base, level, source, boot, msg)
    }

    /// Whether the mounted record already carries a node
    /// identity (false on a fresh disk or an NV-07 v1 disk).
    pub fn has_node_id(&self) -> bool {
        self.record.node_id != 0
    }

    /// Boot record carrying `node_id` when the mounted
    /// record has none yet (first boot / v1 upgrade); an
    /// existing identity is always preserved verbatim, so
    /// the identity is stable across reboots and torn
    /// appends fall back to the last-good identity.
    pub fn boot_record_with_identity(&self, generated: u64) -> Option<Record> {
        let mut record = self.boot_record()?;
        // FIX-02: identity is generated only on a writable
        // mount (fresh disk or v1 upgrade). A corrupt or
        // unsupported disk keeps node_id 0 in recovery; a
        // new identity is never minted over the old one.
        if record.node_id == 0 && self.writable() {
            record.node_id = generate_node_id(generated);
        }
        Some(record)
    }

    /// The record to append for `write note`, or `None` for
    /// an invalid note (nothing is appended then).
    pub fn note_record(&self, note: &[u8]) -> Option<Record> {
        // FIX-02: read-only/recovery mounts refuse appends.
        if !self.writable() || !note_is_valid(note) {
            return None;
        }
        let mut record = self.next_record()?;
        record.note_len = note.len();
        record.note = [0; NOTE_MAX_BYTES];
        record.note[..note.len()].copy_from_slice(note);
        Some(record)
    }

    /// STO-19: descriptor tail bytes of the mounted
    /// record (empty when no big object), preserved
    /// verbatim by small-object mutations.
    fn big_tail(&self) -> &[u8] {
        if self.record.big_object().is_none() {
            return &[];
        }
        let mut cursor = 1usize;
        for index in 0..self.record.object_count() {
            let (name, data) = self.record.object_at(index).expect("validated");
            cursor += 2 + name.len() + data.len();
        }
        &self.record.objects[cursor..self.record.objects_len]
    }

    /// VFS-01: descriptor tail without the directory
    /// table (empty when no big object).
    fn descriptor_tail(&self) -> &[u8] {
        let tail = self.big_tail();
        match self.record.big_object() {
            Some(big) => &tail[..big_descriptor_len(big.name_len, big.chunk_count)],
            None => &[],
        }
    }

    /// VFS-01/USR-02: write the directory table at
    /// `cursor` in a rebuilt region, applying
    /// `action` to the mounted entries, then the v6
    /// user + metadata tables when the mounted record
    /// carries them or `tail` creates them (applying
    /// the same remove/rename to metadata paths, so
    /// no orphan entry can survive its file). Returns
    /// the new region length, `cursor` itself when no
    /// entries remain and no v6 tail exists (the
    /// record drops back to v2/v3/v4 form), or `None`
    /// on entry/region capacity (nothing appended).
    #[inline(never)]
    fn write_vfs_table(
        &self,
        objects: &mut [u8; OBJECT_REGION_BYTES],
        cursor: usize,
        action: VfsAction<'_>,
        tail: TailEdit<'_>,
    ) -> Option<usize> {
        if cursor + 2 > OBJECT_REGION_BYTES {
            return None;
        }
        let mut at = cursor + 2;
        let mut count = 0usize;
        let emit = |objects: &mut [u8; OBJECT_REGION_BYTES],
                    at: &mut usize,
                    count: &mut usize,
                    kind: VfsKind,
                    path: &[u8]|
         -> Option<()> {
            if *count >= VFS_MAX_ENTRIES || *at + 2 + path.len() > OBJECT_REGION_BYTES {
                return None;
            }
            objects[*at] = kind.to_byte();
            objects[*at + 1] = path.len() as u8;
            objects[*at + 2..*at + 2 + path.len()].copy_from_slice(path);
            *at += 2 + path.len();
            *count += 1;
            Some(())
        };
        for index in 0..self.record.vfs_entry_count() {
            let (kind, path) = self.record.vfs_entry_at(index)?;
            match action {
                VfsAction::Remove(target) if path == target => continue,
                VfsAction::Rename(from, to) if path == from => {
                    emit(objects, &mut at, &mut count, kind, to)?;
                }
                _ => emit(objects, &mut at, &mut count, kind, path)?,
            }
        }
        if let VfsAction::Add {
            kind,
            path,
            second_dir,
        } = action
        {
            emit(objects, &mut at, &mut count, kind, path)?;
            if let Some(second) = second_dir {
                emit(objects, &mut at, &mut count, VfsKind::Dir, second)?;
            }
        }
        let v6 = self.record.has_user_table() || !matches!(tail, TailEdit::Keep);
        if count == 0 && !v6 {
            return Some(cursor);
        }
        objects[cursor] = VFS_TABLE_MARKER;
        objects[cursor + 1] = count as u8;
        if !v6 {
            return Some(at);
        }
        // User table: mounted (or built-in) users with
        // the tail edit applied.
        if at + 2 > OBJECT_REGION_BYTES {
            return None;
        }
        let user_at = at;
        at += 2;
        let mut users = 0usize;
        let emit_user = |objects: &mut [u8; OBJECT_REGION_BYTES],
                         at: &mut usize,
                         users: &mut usize,
                         uid: u16,
                         disabled: bool,
                         name: &[u8],
                         home: &[u8]|
         -> Option<()> {
            if *users >= MAX_USERS || *at + 5 + name.len() + home.len() > OBJECT_REGION_BYTES {
                return None;
            }
            objects[*at..*at + 2].copy_from_slice(&uid.to_le_bytes());
            objects[*at + 2] = u8::from(disabled);
            objects[*at + 3] = name.len() as u8;
            objects[*at + 4..*at + 4 + name.len()].copy_from_slice(name);
            objects[*at + 4 + name.len()] = home.len() as u8;
            objects[*at + 5 + name.len()..*at + 5 + name.len() + home.len()].copy_from_slice(home);
            *at += 5 + name.len() + home.len();
            *users += 1;
            Some(())
        };
        for index in 0..self.record.user_count() {
            let user = self.record.user_at(index)?;
            let disabled = user.disabled
                || matches!(tail, TailEdit::DisableUser(name) if name == user.name_bytes());
            emit_user(
                objects,
                &mut at,
                &mut users,
                user.uid,
                disabled,
                user.name_bytes(),
                user.home_bytes(),
            )?;
        }
        if let TailEdit::CreateUser { uid, name, home } = tail {
            emit_user(objects, &mut at, &mut users, uid, false, name, home)?;
        }
        objects[user_at] = USER_TABLE_MARKER;
        objects[user_at + 1] = users as u8;
        // USR-05 group table: persisted once the
        // mounted record carries it, or this edit
        // materializes it (user creation provisions
        // a personal group, group edits, chgrp, and
        // chown preserving an explicit gid). Legacy
        // synthesis (one personal group per user)
        // is the starting point, so upgrading never
        // changes an effective membership or gid.
        // User creation alone does not materialize:
        // the synthesized personal group is already
        // persistent through the user table, and
        // packed-tight legacy stores keep their exact
        // form until an explicit group operation.
        let grouped = self.record.has_group_table()
            || matches!(
                tail,
                TailEdit::CreateGroup { .. }
                    | TailEdit::AddMember { .. }
                    | TailEdit::RemoveMember { .. }
                    | TailEdit::SetPrimary { .. }
                    | TailEdit::SetMeta {
                        materialize_groups: true,
                        ..
                    }
            );
        let mut created_home_gid = OPERATOR_GID;
        if grouped {
            let mut groups = [GroupInfo {
                gid: 0,
                member_mask: 0,
                primary_mask: 0,
                name_len: 0,
                name: [0; GROUP_NAME_MAX_BYTES],
            }; MAX_GROUPS];
            let mut group_count = self.record.group_count();
            if group_count > MAX_GROUPS {
                return None;
            }
            for (index, slot) in groups.iter_mut().take(group_count).enumerate() {
                *slot = self.record.group_at(index)?;
            }
            match tail {
                TailEdit::CreateGroup { gid, name } => {
                    if group_count >= MAX_GROUPS {
                        return None;
                    }
                    let mut group = GroupInfo {
                        gid,
                        member_mask: 0,
                        primary_mask: 0,
                        name_len: name.len(),
                        name: [0; GROUP_NAME_MAX_BYTES],
                    };
                    group.name[..name.len()].copy_from_slice(name);
                    groups[group_count] = group;
                    group_count += 1;
                }
                TailEdit::AddMember { user_index, gid } => {
                    let group = groups[..group_count]
                        .iter_mut()
                        .find(|group| group.gid == gid)?;
                    group.member_mask |= 1u8 << user_index;
                }
                TailEdit::RemoveMember { user_index, gid } => {
                    let group = groups[..group_count]
                        .iter_mut()
                        .find(|group| group.gid == gid)?;
                    group.member_mask &= !(1u8 << user_index);
                }
                TailEdit::SetPrimary { user_index, gid } => {
                    let bit = 1u8 << user_index;
                    for group in groups[..group_count].iter_mut() {
                        group.primary_mask &= !bit;
                        if group.gid == gid {
                            group.member_mask |= bit;
                            group.primary_mask |= bit;
                        }
                    }
                }
                TailEdit::CreateUser { name, .. } => {
                    // Personal group by default; when
                    // the name is taken by an existing
                    // group or the table is full, the
                    // operator group is the primary
                    // instead of failing user creation.
                    let bit = 1u8 << self.record.user_count();
                    if group_count < MAX_GROUPS
                        && !groups[..group_count]
                            .iter()
                            .any(|group| group.name_bytes() == name)
                    {
                        let gid = groups[..group_count]
                            .iter()
                            .map(|group| group.gid)
                            .max()
                            .unwrap_or(OPERATOR_GID)
                            .checked_add(1)?;
                        let mut group = GroupInfo {
                            gid,
                            member_mask: bit,
                            primary_mask: bit,
                            name_len: name.len(),
                            name: [0; GROUP_NAME_MAX_BYTES],
                        };
                        group.name[..name.len()].copy_from_slice(name);
                        groups[group_count] = group;
                        group_count += 1;
                        created_home_gid = gid;
                    } else {
                        let operator = groups[..group_count]
                            .iter_mut()
                            .find(|group| group.gid == OPERATOR_GID)?;
                        operator.member_mask |= bit;
                        operator.primary_mask |= bit;
                        created_home_gid = OPERATOR_GID;
                    }
                }
                _ => {}
            }
            if at + 2 > OBJECT_REGION_BYTES {
                return None;
            }
            let group_at = at;
            at += 2;
            for group in groups[..group_count].iter() {
                let end = at + 5 + group.name_len;
                if end > OBJECT_REGION_BYTES {
                    return None;
                }
                objects[at..at + 2].copy_from_slice(&group.gid.to_le_bytes());
                objects[at + 2] = group.member_mask;
                objects[at + 3] = group.primary_mask;
                objects[at + 4] = group.name_len as u8;
                objects[at + 5..end].copy_from_slice(group.name_bytes());
                at = end;
            }
            objects[group_at] = GROUP_TABLE_MARKER;
            objects[group_at + 1] = group_count as u8;
        }
        // Metadata table: mounted entries follow the
        // directory action; the tail edit replaces or
        // appends its entry (a created user's home is
        // owned by that user, mode 755).
        if at + 2 > OBJECT_REGION_BYTES {
            return None;
        }
        let meta_at = at;
        at += 2;
        let mut metas = 0usize;
        let emit_meta = |objects: &mut [u8; OBJECT_REGION_BYTES],
                         at: &mut usize,
                         metas: &mut usize,
                         path: &[u8],
                         owner: u16,
                         gid: u16,
                         mode: u16|
         -> Option<()> {
            // USR-05: grouped entries carry the gid;
            // legacy entries keep the old 5-byte
            // header and the implicit primary gid.
            let header = if grouped { 7 } else { 5 };
            if *metas >= MAX_META_ENTRIES || *at + header + path.len() > OBJECT_REGION_BYTES {
                return None;
            }
            objects[*at..*at + 2].copy_from_slice(&owner.to_le_bytes());
            objects[*at + 2..*at + 4].copy_from_slice(&mode.to_le_bytes());
            if grouped {
                objects[*at + 4..*at + 6].copy_from_slice(&gid.to_le_bytes());
            }
            objects[*at + header - 1] = path.len() as u8;
            objects[*at + header..*at + header + path.len()].copy_from_slice(path);
            *at += header + path.len();
            *metas += 1;
            Some(())
        };
        let replaced: Option<&[u8]> = match tail {
            TailEdit::SetMeta { path, .. } => Some(path),
            TailEdit::CreateUser { home, .. } => Some(home),
            _ => None,
        };
        for index in 0..self.record.meta_count() {
            let (path, owner, gid, mode) = self.record.meta_at(index)?;
            if replaced == Some(path) {
                continue;
            }
            match action {
                VfsAction::Remove(target) if path == target => continue,
                VfsAction::Rename(from, to) if path == from => {
                    emit_meta(objects, &mut at, &mut metas, to, owner, gid, mode)?;
                }
                _ => emit_meta(objects, &mut at, &mut metas, path, owner, gid, mode)?,
            }
        }
        match tail {
            TailEdit::SetMeta {
                path,
                owner,
                gid,
                mode,
                ..
            } => {
                emit_meta(objects, &mut at, &mut metas, path, owner, gid, mode)?;
            }
            TailEdit::CreateUser { uid, home, .. } => {
                emit_meta(
                    objects,
                    &mut at,
                    &mut metas,
                    home,
                    uid,
                    created_home_gid,
                    DEFAULT_DIR_MODE,
                )?;
            }
            _ => {}
        }
        objects[meta_at] = META_TABLE_MARKER;
        objects[meta_at + 1] = metas as u8;
        // USR-04 password table: mounted digests are
        // preserved verbatim across every mutation;
        // the tail edit replaces or adds one entry.
        // No entries and no edit keeps the v6 form,
        // unless SVC-02 units exist (or this edit
        // creates one): a v8 record always carries
        // the password table, possibly empty, before
        // its unit table.
        let replacing = match tail {
            TailEdit::SetPassword { uid, .. } => Some(uid),
            _ => None,
        };
        let unit_edit = matches!(
            tail,
            TailEdit::DefineUnit { .. }
                | TailEdit::SetUnitAutostart { .. }
                | TailEdit::RecordUnitExit { .. }
        );
        let log_edit = matches!(tail, TailEdit::AppendLog { .. });
        let has_log = grouped || self.record.log_count() > 0 || log_edit;
        if !grouped
            && self.record.passwd_count() == 0
            && replacing.is_none()
            && self.record.unit_count() == 0
            && !unit_edit
            && !has_log
        {
            return Some(at);
        }
        if at + 2 > OBJECT_REGION_BYTES {
            return None;
        }
        let passwd_at = at;
        at += 2;
        let mut entries = 0usize;
        let emit_passwd = |objects: &mut [u8; OBJECT_REGION_BYTES],
                           at: &mut usize,
                           entries: &mut usize,
                           uid: u16,
                           salt: &[u8; PASSWD_SALT_BYTES],
                           hash: &[u8; PASSWD_HASH_BYTES]|
         -> Option<()> {
            let end = *at + 2 + PASSWD_SALT_BYTES + PASSWD_HASH_BYTES;
            if *entries >= MAX_USERS || end > OBJECT_REGION_BYTES {
                return None;
            }
            objects[*at..*at + 2].copy_from_slice(&uid.to_le_bytes());
            objects[*at + 2..*at + 2 + PASSWD_SALT_BYTES].copy_from_slice(salt);
            objects[*at + 2 + PASSWD_SALT_BYTES..end].copy_from_slice(hash);
            *at = end;
            *entries += 1;
            Some(())
        };
        for index in 0..self.record.passwd_count() {
            let (uid, salt, hash) = self.record.passwd_at(index)?;
            if replacing == Some(uid) {
                continue;
            }
            emit_passwd(objects, &mut at, &mut entries, uid, &salt, &hash)?;
        }
        if let TailEdit::SetPassword { uid, salt, hash } = tail {
            emit_passwd(objects, &mut at, &mut entries, uid, &salt, &hash)?;
        }
        objects[passwd_at] = PASSWD_TABLE_MARKER;
        objects[passwd_at + 1] = entries as u8;
        let passwd_entries = entries;
        // SVC-02 unit table: mounted units are
        // preserved verbatim across every mutation;
        // the tail edit appends one unit or rewrites
        // one unit's autostart/last_exit in place in
        // the rebuilt region. No units and no edit
        // keeps the v6/v7 form above.
        if !grouped && self.record.unit_count() == 0 && !unit_edit && !has_log {
            return Some(at);
        }
        if at + 2 > OBJECT_REGION_BYTES {
            return None;
        }
        let unit_at = at;
        at += 2;
        let mut units = 0usize;
        let mut emit_unit = |objects: &mut [u8; OBJECT_REGION_BYTES],
                             at: &mut usize,
                             name: &[u8],
                             owner_uid: u16,
                             image: u8,
                             autostart: bool,
                             policy: u8,
                             max_restarts: u8,
                             depends_mask: u8,
                             last_exit: i16|
         -> Option<()> {
            let end = *at + 10 + name.len();
            if units >= MAX_UNITS || end > OBJECT_REGION_BYTES {
                return None;
            }
            objects[*at..*at + 2].copy_from_slice(&owner_uid.to_le_bytes());
            objects[*at + 2] = image;
            objects[*at + 3] = u8::from(autostart);
            objects[*at + 4] = policy;
            objects[*at + 5] = max_restarts;
            objects[*at + 6] = depends_mask;
            objects[*at + 7..*at + 9].copy_from_slice(&last_exit.to_le_bytes());
            objects[*at + 9] = name.len() as u8;
            objects[*at + 10..end].copy_from_slice(name);
            *at = end;
            units += 1;
            Some(())
        };
        for index in 0..self.record.unit_count() {
            let unit = self.record.unit_at(index)?;
            let (autostart, last_exit) = match tail {
                TailEdit::SetUnitAutostart { name, autostart } if name == unit.name_bytes() => {
                    (autostart, unit.last_exit)
                }
                TailEdit::RecordUnitExit { name, status } if name == unit.name_bytes() => {
                    (unit.autostart, status)
                }
                _ => (unit.autostart, unit.last_exit),
            };
            emit_unit(
                objects,
                &mut at,
                unit.name_bytes(),
                unit.owner_uid,
                unit.image,
                autostart,
                unit.policy,
                unit.max_restarts,
                unit.depends_mask,
                last_exit,
            )?;
        }
        if let TailEdit::DefineUnit {
            name,
            owner_uid,
            image,
            policy,
            max_restarts,
            depends_mask,
        } = tail
        {
            emit_unit(
                objects,
                &mut at,
                name,
                owner_uid,
                image,
                false,
                policy,
                max_restarts,
                depends_mask,
                UNIT_NEVER_RAN,
            )?;
        }
        objects[unit_at] = UNIT_TABLE_MARKER;
        objects[unit_at + 1] = units as u8;
        // LOG-01 log ring: mounted entries are
        // preserved verbatim across every mutation;
        // the tail edit appends one entry, dropping
        // the oldest past the ring capacity. No
        // entries and no edit keeps the v6/v7/v8
        // form above.
        if !has_log {
            return Some(at);
        }
        if at + 2 > OBJECT_REGION_BYTES {
            return None;
        }
        let log_at = at;
        at += 2;
        let mut entries = 0usize;
        let mut emit_log = |objects: &mut [u8; OBJECT_REGION_BYTES],
                            at: &mut usize,
                            seq: u32,
                            boot: u16,
                            level: u8,
                            source: u8,
                            msg: &[u8]|
         -> Option<()> {
            let end = *at + 9 + msg.len();
            if entries >= MAX_LOG_ENTRIES || end > OBJECT_REGION_BYTES {
                return None;
            }
            objects[*at..*at + 4].copy_from_slice(&seq.to_le_bytes());
            objects[*at + 4..*at + 6].copy_from_slice(&boot.to_le_bytes());
            objects[*at + 6] = level;
            objects[*at + 7] = source;
            objects[*at + 8] = msg.len() as u8;
            objects[*at + 9..end].copy_from_slice(msg);
            *at = end;
            entries += 1;
            Some(())
        };
        let mounted = self.record.log_count();
        let mut skip = if log_edit && mounted >= MAX_LOG_ENTRIES {
            mounted + 1 - MAX_LOG_ENTRIES
        } else {
            0
        };
        // LOG-01: the log never blocks the operation
        // being preserved across. When the packed
        // region cannot hold the whole ring beside a
        // non-log mutation, the oldest entries are
        // evicted; an append evicts down to its own
        // new entry.
        let new_bytes = match tail {
            TailEdit::AppendLog { msg, .. } => 9 + msg.len(),
            _ => 0,
        };
        loop {
            let mut needed = 2 + new_bytes;
            for index in skip..mounted {
                needed += 9 + self.record.log_at(index)?.msg_bytes().len();
            }
            let floor = if log_edit {
                mounted
            } else {
                mounted.saturating_sub(1)
            };
            if at + needed <= OBJECT_REGION_BYTES || skip >= floor {
                break;
            }
            skip += 1;
        }
        if !log_edit && skip < mounted {
            // Even the newest entry cannot fit beside
            // this mutation: drop the whole ring and
            // fall back to the pre-log record form
            // (v6/v7/v8 by what remains). The next
            // event restarts the sequence; the log is
            // a last-events journal, never a blocker.
            let mut needed = 2usize;
            for index in skip..mounted {
                needed += 9 + self.record.log_at(index)?.msg_bytes().len();
            }
            if at + needed > OBJECT_REGION_BYTES {
                if grouped {
                    // v10 always carries the log
                    // table; an evicted ring is the
                    // empty table, never a dropped
                    // tail.
                    objects[log_at] = LOG_TABLE_MARKER;
                    objects[log_at + 1] = 0;
                    return Some(log_at + 2);
                }
                return Some(if units > 0 {
                    log_at
                } else if passwd_entries > 0 {
                    unit_at
                } else {
                    passwd_at
                });
            }
        }
        let mut last_seq = 0u32;
        for index in 0..mounted {
            let entry = self.record.log_at(index)?;
            last_seq = entry.seq;
            if index < skip {
                continue;
            }
            emit_log(
                objects,
                &mut at,
                entry.seq,
                entry.boot,
                entry.level,
                entry.source,
                entry.msg_bytes(),
            )?;
        }
        if let TailEdit::AppendLog {
            level,
            source,
            boot,
            msg,
        } = tail
        {
            emit_log(
                objects,
                &mut at,
                last_seq.checked_add(1)?,
                boot,
                level,
                source,
                msg,
            )?;
        }
        objects[log_at] = LOG_TABLE_MARKER;
        objects[log_at + 1] = entries as u8;
        Some(at)
    }

    /// VFS-01: the parent of `path` must be the root
    /// or an existing directory entry.
    fn vfs_parent_check(&self, path: &[u8]) -> Result<(), FsError> {
        let parent = vfs_parent(path);
        if parent == b"/" {
            return Ok(());
        }
        match self.record.vfs_find(parent) {
            Some(VfsKind::Dir) => Ok(()),
            Some(VfsKind::File) => Err(FsError::NotDir),
            None if self.record.vfs_stat(parent).is_some() => Err(FsError::NotDir),
            None => Err(FsError::NotFound),
        }
    }

    /// VFS-01: record copying the mounted region up
    /// to the directory table, with `action` applied.
    fn vfs_table_record(
        &self,
        action: VfsAction<'_>,
        tail: TailEdit<'_>,
    ) -> Result<Record, FsError> {
        if !self.writable() {
            return Err(FsError::ReadOnly);
        }
        let mut record = self.next_record().ok_or(FsError::SequenceExhausted)?;
        let mut objects = [0u8; OBJECT_REGION_BYTES];
        let base = self
            .record
            .vfs_table_offset()
            .unwrap_or(self.record.objects_len);
        let base = if base == 0 { 1 } else { base };
        objects[..base].copy_from_slice(&self.record.objects[..base]);
        let len = self
            .write_vfs_table(&mut objects, base, action, tail)
            .ok_or(FsError::Full)?;
        // A lone zero count byte is the empty region.
        record.objects_len = if len == 1 && objects[0] == 0 { 0 } else { len };
        record.objects = objects;
        Ok(record)
    }

    /// USR-03: caller-uid gate for one existing path.
    /// Root bypasses mode bits (but a disabled/unknown
    /// uid never reaches here as root: the guest only
    /// passes a descriptor uid, and `access_allowed`
    /// denies disabled/unknown identities). Denial is
    /// classed `PermissionDenied` and appends nothing.
    fn caller_allowed(&self, uid: u16, path: &[u8], write: bool) -> Result<(), FsError> {
        if self.record.access_allowed(uid, path, write) == Some(true) {
            Ok(())
        } else {
            Err(FsError::PermissionDenied)
        }
    }

    /// USR-03: fabric.key is root-only even where the
    /// path does not exist yet (create/rename target).
    fn fabric_guard(uid: u16, path: &[u8]) -> Result<(), FsError> {
        if uid != ROOT_UID && vfs_basename(path) == FABRIC_KEY_BASENAME {
            Err(FsError::PermissionDenied)
        } else {
            Ok(())
        }
    }

    /// USR-03/USR-05: metadata tail for a path a
    /// non-root caller creates (owned by the caller,
    /// group = the caller's primary group); root
    /// creations keep the legacy default with no
    /// entry (root owner, root group).
    fn created_tail<'a>(&self, uid: u16, path: &'a [u8], mode: u16) -> TailEdit<'a> {
        if uid == ROOT_UID {
            TailEdit::Keep
        } else {
            TailEdit::SetMeta {
                path,
                owner: uid,
                gid: self.record.user_primary_gid(uid).unwrap_or(OPERATOR_GID),
                mode,
                materialize_groups: false,
            }
        }
    }

    /// VFS-01: `mkdir` record for one absolute path.
    pub fn vfs_mkdir_record(&self, path: &[u8]) -> Result<Record, FsError> {
        self.vfs_mkdir_record_as(ROOT_UID, path)
    }

    /// USR-03: `mkdir` as caller `uid`: write+execute
    /// on the parent directory, the new directory is
    /// owned by the caller mode 755.
    pub fn vfs_mkdir_record_as(&self, uid: u16, path: &[u8]) -> Result<Record, FsError> {
        if !self.writable() {
            return Err(FsError::ReadOnly);
        }
        if !vfs_path_is_valid(path) {
            return Err(FsError::InvalidName);
        }
        Self::fabric_guard(uid, path)?;
        self.vfs_parent_check(path)?;
        if self.record.vfs_stat(path).is_some() {
            return Err(FsError::Exists);
        }
        self.caller_allowed(uid, vfs_parent(path), true)?;
        self.vfs_table_record(
            VfsAction::Add {
                kind: VfsKind::Dir,
                path,
                second_dir: None,
            },
            self.created_tail(uid, path, DEFAULT_DIR_MODE),
        )
    }

    /// VFS-01: `rmdir` record; only an empty directory.
    pub fn vfs_rmdir_record(&self, path: &[u8]) -> Result<Record, FsError> {
        self.vfs_rmdir_record_as(ROOT_UID, path)
    }

    /// USR-03: `rmdir` as caller `uid`: write+execute
    /// on the parent directory (no sticky bit exists).
    pub fn vfs_rmdir_record_as(&self, uid: u16, path: &[u8]) -> Result<Record, FsError> {
        if !self.writable() {
            return Err(FsError::ReadOnly);
        }
        if !vfs_path_is_valid(path) {
            return Err(FsError::InvalidName);
        }
        Self::fabric_guard(uid, path)?;
        match self.record.vfs_stat(path) {
            None => return Err(FsError::NotFound),
            Some(stat) if stat.kind == VfsKind::File => return Err(FsError::NotDir),
            _ => {}
        }
        if self.record.vfs_child_count(path) > 0 {
            return Err(FsError::NotEmpty);
        }
        self.caller_allowed(uid, vfs_parent(path), true)?;
        self.vfs_table_record(VfsAction::Remove(path), TailEdit::Keep)
    }

    /// VFS-01: put a small file at an absolute path.
    pub fn vfs_put_record(&self, path: &[u8], data: &[u8]) -> Result<Record, FsError> {
        self.vfs_put_record_as(ROOT_UID, path, data)
    }

    /// USR-03: put as caller `uid`: an existing file
    /// needs write access (owner/mode preserved); a
    /// new file needs write+execute on the parent and
    /// is owned by the caller mode 644.
    pub fn vfs_put_record_as(&self, uid: u16, path: &[u8], data: &[u8]) -> Result<Record, FsError> {
        if !self.writable() {
            return Err(FsError::ReadOnly);
        }
        if !vfs_path_is_valid(path) {
            return Err(FsError::InvalidName);
        }
        Self::fabric_guard(uid, path)?;
        self.vfs_parent_check(path)?;
        if self.record.vfs_find(path) == Some(VfsKind::Dir) {
            return Err(FsError::IsDir);
        }
        let name = vfs_basename(path);
        if let Some(existing) = self.record.vfs_file_path_for(name) {
            if existing != path {
                return Err(FsError::Exists);
            }
            self.caller_allowed(uid, path, true)?;
            return self.fs_put_inner(name, data, VfsAction::Keep, TailEdit::Keep);
        }
        // A legacy root file/big object has no table
        // entry yet: it still counts as existing for
        // the write check and keeps its owner/mode,
        // while the append adds its table entry
        // exactly as the root surface always did.
        let existing = self.record.vfs_stat(path).is_some();
        if existing {
            self.caller_allowed(uid, path, true)?;
        } else {
            self.caller_allowed(uid, vfs_parent(path), true)?;
        }
        self.fs_put_inner(
            name,
            data,
            VfsAction::Add {
                kind: VfsKind::File,
                path,
                second_dir: None,
            },
            if existing {
                TailEdit::Keep
            } else {
                self.created_tail(uid, path, DEFAULT_FILE_MODE)
            },
        )
    }

    /// VFS-01: put a big file at an absolute path;
    /// chunk/header ordering is the caller's, exactly
    /// like `fs_put_big_record`.
    pub fn vfs_put_big_record(
        &self,
        path: &[u8],
        total_len: usize,
        start_slot: usize,
    ) -> Result<Record, FsError> {
        self.vfs_put_big_record_as(ROOT_UID, path, total_len, start_slot)
    }

    /// USR-03: putbig as caller `uid`, same write
    /// rules as [`Self::vfs_put_record_as`].
    pub fn vfs_put_big_record_as(
        &self,
        uid: u16,
        path: &[u8],
        total_len: usize,
        start_slot: usize,
    ) -> Result<Record, FsError> {
        if !self.writable() {
            return Err(FsError::ReadOnly);
        }
        if !vfs_path_is_valid(path) {
            return Err(FsError::InvalidName);
        }
        Self::fabric_guard(uid, path)?;
        self.vfs_parent_check(path)?;
        if self.record.vfs_find(path) == Some(VfsKind::Dir) {
            return Err(FsError::IsDir);
        }
        let name = vfs_basename(path);
        if let Some(existing) = self.record.vfs_file_path_for(name) {
            if existing != path {
                return Err(FsError::Exists);
            }
            self.caller_allowed(uid, path, true)?;
            return self.fs_put_big_inner(
                name,
                total_len,
                start_slot,
                VfsAction::Keep,
                TailEdit::Keep,
            );
        }
        let existing = self.record.vfs_stat(path).is_some();
        if existing {
            self.caller_allowed(uid, path, true)?;
        } else {
            self.caller_allowed(uid, vfs_parent(path), true)?;
        }
        self.fs_put_big_inner(
            name,
            total_len,
            start_slot,
            VfsAction::Add {
                kind: VfsKind::File,
                path,
                second_dir: None,
            },
            if existing {
                TailEdit::Keep
            } else {
                self.created_tail(uid, path, DEFAULT_FILE_MODE)
            },
        )
    }

    /// VFS-01: delete the file at an absolute path
    /// (object and table entry in one append).
    pub fn vfs_delete_record(&self, path: &[u8]) -> Result<Record, FsError> {
        self.vfs_delete_record_as(ROOT_UID, path)
    }

    /// USR-03: delete as caller `uid`: write+execute
    /// on the parent directory.
    pub fn vfs_delete_record_as(&self, uid: u16, path: &[u8]) -> Result<Record, FsError> {
        if !self.writable() {
            return Err(FsError::ReadOnly);
        }
        if !vfs_path_is_valid(path) {
            return Err(FsError::InvalidName);
        }
        Self::fabric_guard(uid, path)?;
        match self.record.vfs_stat(path) {
            None => Err(FsError::NotFound),
            Some(stat) if stat.kind == VfsKind::Dir => Err(FsError::IsDir),
            // Remove also drops any metadata entry,
            // including for a legacy root file with no
            // directory-table entry (USR-02).
            Some(_) => {
                self.caller_allowed(uid, vfs_parent(path), true)?;
                self.fs_delete_inner(vfs_basename(path), VfsAction::Remove(path))
            }
        }
    }

    /// VFS-01: rename a file within its directory.
    /// Object name and table entry change in the same
    /// append, so a torn rename keeps the old name.
    pub fn vfs_rename_record(&self, from: &[u8], to: &[u8]) -> Result<Record, FsError> {
        self.vfs_rename_record_as(ROOT_UID, from, to)
    }

    /// USR-03: rename as caller `uid`: write+execute
    /// on the shared parent directory; neither side
    /// may be the root-only fabric.key for non-root.
    pub fn vfs_rename_record_as(
        &self,
        uid: u16,
        from: &[u8],
        to: &[u8],
    ) -> Result<Record, FsError> {
        if !vfs_path_is_valid(from) || !vfs_path_is_valid(to) {
            return Err(FsError::InvalidName);
        }
        if vfs_parent(from) != vfs_parent(to) {
            return Err(FsError::InvalidName);
        }
        if !self.writable() {
            return Err(FsError::ReadOnly);
        }
        Self::fabric_guard(uid, from)?;
        Self::fabric_guard(uid, to)?;
        match self.record.vfs_stat(from) {
            None => return Err(FsError::NotFound),
            Some(stat) if stat.kind == VfsKind::Dir => return Err(FsError::IsDir),
            _ => {}
        }
        if self.record.vfs_stat(to).is_some() || self.record.object_size(vfs_basename(to)).is_some()
        {
            return Err(FsError::Exists);
        }
        self.caller_allowed(uid, vfs_parent(from), true)?;
        let mut record = self.next_record().ok_or(FsError::SequenceExhausted)?;
        let old_name = vfs_basename(from);
        let new_name = vfs_basename(to);
        let mut objects = [0u8; OBJECT_REGION_BYTES];
        let count = self.record.object_count();
        objects[0] = count as u8;
        let mut cursor = 1usize;
        for index in 0..count {
            let (name, data) = self.record.object_at(index).expect("validated");
            let name = if name == old_name { new_name } else { name };
            let end = cursor + 2 + name.len() + data.len();
            if end > OBJECT_REGION_BYTES {
                return Err(FsError::Full);
            }
            objects[cursor] = name.len() as u8;
            objects[cursor + 1] = data.len() as u8;
            objects[cursor + 2..cursor + 2 + name.len()].copy_from_slice(name);
            objects[cursor + 2 + name.len()..end].copy_from_slice(data);
            cursor = end;
        }
        if let Some(big) = self.record.big_object() {
            let name = if big.name_bytes() == old_name {
                new_name
            } else {
                big.name_bytes()
            };
            let descriptor_len = big_descriptor_len(name.len(), big.chunk_count);
            if cursor + descriptor_len > OBJECT_REGION_BYTES {
                return Err(FsError::Full);
            }
            let mut at = cursor;
            objects[at] = name.len() as u8;
            at += 1;
            objects[at..at + name.len()].copy_from_slice(name);
            at += name.len();
            objects[at..at + 2].copy_from_slice(&(big.total_len as u16).to_le_bytes());
            at += 2;
            objects[at] = big.chunk_count as u8;
            at += 1;
            objects[at..at + 8].copy_from_slice(&big.generation.to_le_bytes());
            at += 8;
            objects[at..at + 4].copy_from_slice(&big.first_chunk_slot.to_le_bytes());
            at += 4;
            objects[at..at + 4].copy_from_slice(&big.total_crc.to_le_bytes());
            at += 4;
            for crc in big.chunk_crcs.iter().take(big.chunk_count) {
                objects[at..at + 4].copy_from_slice(&crc.to_le_bytes());
                at += 4;
            }
            cursor = at;
        }
        // Rename also moves any metadata entry,
        // including for a legacy root file (USR-02).
        let action = VfsAction::Rename(from, to);
        let len = self
            .write_vfs_table(&mut objects, cursor, action, TailEdit::Keep)
            .ok_or(FsError::Full)?;
        record.objects_len = if len == 1 && objects[0] == 0 { 0 } else { len };
        record.objects = objects;
        Ok(record)
    }

    /// USR-02: create a user (operator-selected
    /// identity, no password) and provision its home
    /// directory in the same append: the default home
    /// `/home/<name>` also creates `/home` when
    /// missing; a custom home's parent must already
    /// exist. The home directory is owned by the new
    /// user with mode 755. Returns the record and the
    /// assigned uid (never reused; disabled users keep
    /// theirs). Every refusal appends nothing.
    #[inline(never)]
    pub fn user_create_record(
        &self,
        name: &[u8],
        home: Option<&[u8]>,
    ) -> Result<(Record, u16), FsError> {
        if !self.writable() {
            return Err(FsError::ReadOnly);
        }
        if !user_name_is_valid(name) {
            return Err(FsError::InvalidName);
        }
        if self.record.user_by_name(name).is_some() {
            return Err(FsError::Exists);
        }
        if self.record.user_count() >= MAX_USERS {
            return Err(FsError::Full);
        }
        let uid = (0..self.record.user_count())
            .filter_map(|index| self.record.user_at(index))
            .map(|user| user.uid)
            .max()
            .unwrap_or(OPERATOR_UID)
            .checked_add(1)
            .ok_or(FsError::Full)?;
        let mut default_home = [0u8; VFS_PATH_MAX_BYTES];
        let home: &[u8] = match home {
            Some(home) => home,
            None => {
                default_home[..6].copy_from_slice(b"/home/");
                default_home[6..6 + name.len()].copy_from_slice(name);
                &default_home[..6 + name.len()]
            }
        };
        if !vfs_path_is_valid(home) {
            return Err(FsError::InvalidName);
        }
        if (0..self.record.user_count()).any(|index| {
            self.record
                .user_at(index)
                .is_some_and(|user| user.home_bytes() == home)
        }) {
            return Err(FsError::Exists);
        }
        let action = match self.record.vfs_stat(home) {
            Some(stat) if stat.kind == VfsKind::Dir => VfsAction::Keep,
            Some(_) => return Err(FsError::Exists),
            None => {
                let parent = vfs_parent(home);
                match self.record.vfs_stat(parent) {
                    Some(stat) if stat.kind == VfsKind::Dir => VfsAction::Add {
                        kind: VfsKind::Dir,
                        path: home,
                        second_dir: None,
                    },
                    Some(_) => return Err(FsError::NotDir),
                    None if parent == b"/home" && home.starts_with(b"/home/") => {
                        // Default-home provisioning also
                        // creates `/home` in this append.
                        VfsAction::Add {
                            kind: VfsKind::Dir,
                            path: b"/home",
                            second_dir: Some(home),
                        }
                    }
                    None => return Err(FsError::NotFound),
                }
            }
        };
        let record = self.vfs_table_record(action, TailEdit::CreateUser { uid, name, home })?;
        Ok((record, uid))
    }

    /// USR-02: disable a created user. The identity,
    /// uid, home and owned files stay; access checks
    /// deny it everything. Built-ins cannot be
    /// disabled. Disabling twice is idempotent.
    pub fn user_disable_record(&self, name: &[u8]) -> Result<Record, FsError> {
        if !self.writable() {
            return Err(FsError::ReadOnly);
        }
        let user = self.record.user_by_name(name).ok_or(FsError::NotFound)?;
        if user.uid <= OPERATOR_UID {
            return Err(FsError::PermissionDenied);
        }
        self.vfs_table_record(VfsAction::Keep, TailEdit::DisableUser(name))
    }

    /// USR-04: set (or replace) a user's password
    /// digest in one append. `salt` is supplied by
    /// the kernel from its entropy seed; the
    /// plaintext is hashed here and never persisted.
    /// Disabled users cannot receive a password.
    #[inline(never)]
    pub fn set_password_record(
        &self,
        name: &[u8],
        password: &[u8],
        salt: [u8; PASSWD_SALT_BYTES],
    ) -> Result<Record, FsError> {
        if !self.writable() {
            return Err(FsError::ReadOnly);
        }
        if !(PASSWD_MIN_BYTES..=PASSWD_MAX_BYTES).contains(&password.len())
            || !password.iter().all(|&byte| (0x21..=0x7e).contains(&byte))
        {
            return Err(FsError::InvalidData);
        }
        let user = self.record.user_by_name(name).ok_or(FsError::NotFound)?;
        if user.disabled {
            return Err(FsError::PermissionDenied);
        }
        let hash = password_digest(&salt, password);
        self.vfs_table_record(
            VfsAction::Keep,
            TailEdit::SetPassword {
                uid: user.uid,
                salt,
                hash,
            },
        )
    }

    /// SVC-02 (ADR-159): define one service unit in
    /// one append. The owner must be an existing
    /// enabled user, the image must be in the fixed
    /// spawnable set, the optional dependency must
    /// already exist (a self-dependency and any
    /// dependency cycle are refused by the mask
    /// walk), and the name must be unique. Every
    /// refusal appends nothing; capacity (unit count
    /// or the packed region) is `Full` (`-ENOSPC`).
    #[inline(never)]
    pub fn unit_define_record(
        &self,
        name: &[u8],
        owner_uid: u16,
        image: u8,
        policy: u8,
        max_restarts: u8,
        dep_name: Option<&[u8]>,
    ) -> Result<Record, FsError> {
        if !self.writable() {
            return Err(FsError::ReadOnly);
        }
        if !unit_name_is_valid(name) {
            return Err(FsError::InvalidName);
        }
        if !UNIT_IMAGES.contains(&image)
            || policy != UNIT_POLICY_NEVER && policy != UNIT_POLICY_ON_FAILURE
            || max_restarts > UNIT_MAX_RESTARTS
        {
            return Err(FsError::InvalidData);
        }
        if self.record.unit_by_name(name).is_some() {
            return Err(FsError::Exists);
        }
        let owner = self
            .record
            .user_by_uid(owner_uid)
            .ok_or(FsError::NotFound)?;
        if owner.disabled {
            return Err(FsError::PermissionDenied);
        }
        let depends_mask = match dep_name {
            None => 0,
            Some(dep) => {
                if dep == name || !unit_name_is_valid(dep) {
                    return Err(FsError::InvalidData);
                }
                let (index, _) = self.record.unit_by_name(dep).ok_or(FsError::NotFound)?;
                1u8 << index
            }
        };
        if self.record.unit_count() >= MAX_UNITS {
            return Err(FsError::Full);
        }
        // Defensive cycle proof over the would-be
        // table (define-new + dep-exists already makes
        // a cycle unformable through this surface).
        let mut masks = [0u8; MAX_UNITS];
        for (index, slot) in masks.iter_mut().take(self.record.unit_count()).enumerate() {
            *slot = self.record.unit_at(index).expect("counted").depends_mask;
        }
        masks[self.record.unit_count()] = depends_mask;
        if !unit_masks_acyclic(&masks, self.record.unit_count() + 1) {
            return Err(FsError::InvalidData);
        }
        self.vfs_table_record(
            VfsAction::Keep,
            TailEdit::DefineUnit {
                name,
                owner_uid,
                image,
                policy,
                max_restarts,
                depends_mask,
            },
        )
    }

    /// SVC-02: set one unit's autostart flag in one
    /// append (idempotent value, still one append so
    /// the persisted state is always the last-good
    /// record's).
    pub fn unit_set_autostart_record(
        &self,
        name: &[u8],
        autostart: bool,
    ) -> Result<Record, FsError> {
        if !self.writable() {
            return Err(FsError::ReadOnly);
        }
        if !unit_name_is_valid(name) {
            return Err(FsError::InvalidName);
        }
        if self.record.unit_by_name(name).is_none() {
            return Err(FsError::NotFound);
        }
        self.vfs_table_record(
            VfsAction::Keep,
            TailEdit::SetUnitAutostart { name, autostart },
        )
    }

    /// SVC-02: persist one unit's last exit status
    /// (wait status, 0..=511: exit code or 256+signal)
    /// in one append.
    pub fn unit_record_exit_record(&self, name: &[u8], status: u16) -> Result<Record, FsError> {
        if !self.writable() {
            return Err(FsError::ReadOnly);
        }
        if !unit_name_is_valid(name) {
            return Err(FsError::InvalidName);
        }
        if status > 511 {
            return Err(FsError::InvalidData);
        }
        if self.record.unit_by_name(name).is_none() {
            return Err(FsError::NotFound);
        }
        self.vfs_table_record(
            VfsAction::Keep,
            TailEdit::RecordUnitExit {
                name,
                status: status as i16,
            },
        )
    }

    /// USR-05: create a group in one append. The
    /// name must be free (built-in and personal
    /// groups included); the gid is monotonic and
    /// never reused. Returns the record and gid.
    #[inline(never)]
    pub fn group_create_record(&self, name: &[u8]) -> Result<(Record, u16), FsError> {
        if !self.writable() {
            return Err(FsError::ReadOnly);
        }
        if !group_name_is_valid(name) {
            return Err(FsError::InvalidName);
        }
        if self.record.group_by_name(name).is_some() {
            return Err(FsError::Exists);
        }
        if self.record.group_count() >= MAX_GROUPS {
            return Err(FsError::Full);
        }
        let gid = (0..self.record.group_count())
            .filter_map(|index| self.record.group_at(index))
            .map(|group| group.gid)
            .max()
            .unwrap_or(OPERATOR_GID)
            .checked_add(1)
            .ok_or(FsError::Full)?;
        let record = self.vfs_table_record(VfsAction::Keep, TailEdit::CreateGroup { gid, name })?;
        Ok((record, gid))
    }

    /// USR-05: shared lookup for membership edits:
    /// (user index, group). Root membership is
    /// fixed (root bypasses mode bits and its
    /// primary/member is the root group alone).
    fn membership_parts(
        &self,
        user_name: &[u8],
        group_name: &[u8],
    ) -> Result<(usize, GroupInfo), FsError> {
        if !self.writable() {
            return Err(FsError::ReadOnly);
        }
        let user = self
            .record
            .user_by_name(user_name)
            .ok_or(FsError::NotFound)?;
        if user.uid == ROOT_UID {
            return Err(FsError::PermissionDenied);
        }
        let group = self
            .record
            .group_by_name(group_name)
            .ok_or(FsError::NotFound)?;
        let index = self.record.user_index(user.uid).ok_or(FsError::NotFound)?;
        Ok((index, group))
    }

    /// USR-05: add an additional group membership
    /// in one append (idempotent value).
    pub fn group_add_record(&self, user_name: &[u8], group_name: &[u8]) -> Result<Record, FsError> {
        let (user_index, group) = self.membership_parts(user_name, group_name)?;
        self.vfs_table_record(
            VfsAction::Keep,
            TailEdit::AddMember {
                user_index,
                gid: group.gid,
            },
        )
    }

    /// USR-05: remove an additional membership in
    /// one append. Removing the primary group is
    /// refused; change the primary first.
    pub fn group_remove_record(
        &self,
        user_name: &[u8],
        group_name: &[u8],
    ) -> Result<Record, FsError> {
        let (user_index, group) = self.membership_parts(user_name, group_name)?;
        if group.primary_mask & (1u8 << user_index) != 0 {
            return Err(FsError::PermissionDenied);
        }
        self.vfs_table_record(
            VfsAction::Keep,
            TailEdit::RemoveMember {
                user_index,
                gid: group.gid,
            },
        )
    }

    /// USR-05: set a user's primary group (the
    /// default group for paths it creates) in one
    /// append, adding membership if needed.
    pub fn group_primary_record(
        &self,
        user_name: &[u8],
        group_name: &[u8],
    ) -> Result<Record, FsError> {
        let (user_index, group) = self.membership_parts(user_name, group_name)?;
        self.vfs_table_record(
            VfsAction::Keep,
            TailEdit::SetPrimary {
                user_index,
                gid: group.gid,
            },
        )
    }

    /// USR-05: set the group of an existing path,
    /// preserving owner and mode, in one append.
    pub fn chgrp_record(&self, path: &[u8], group_name: &[u8]) -> Result<Record, FsError> {
        if !self.writable() {
            return Err(FsError::ReadOnly);
        }
        if path != b"/" && !vfs_path_is_valid(path) {
            return Err(FsError::InvalidName);
        }
        let group = self
            .record
            .group_by_name(group_name)
            .ok_or(FsError::NotFound)?;
        let (owner, _, mode) = self
            .record
            .path_owner_group_mode(path)
            .ok_or(FsError::NotFound)?;
        self.vfs_table_record(
            VfsAction::Keep,
            TailEdit::SetMeta {
                path,
                owner,
                gid: group.gid,
                mode,
                materialize_groups: true,
            },
        )
    }

    /// USR-02/USR-05: set the mode of an existing
    /// path (owner/group/other rwx bits, all three
    /// classes enforced), preserving owner and
    /// group. Operator-only surface; one append.
    pub fn chmod_record(&self, path: &[u8], mode: u16) -> Result<Record, FsError> {
        if !self.writable() {
            return Err(FsError::ReadOnly);
        }
        if mode > 0o777 {
            return Err(FsError::InvalidData);
        }
        if path != b"/" && !vfs_path_is_valid(path) {
            return Err(FsError::InvalidName);
        }
        let (owner, gid, _) = self
            .record
            .path_owner_group_mode(path)
            .ok_or(FsError::NotFound)?;
        self.vfs_table_record(
            VfsAction::Keep,
            TailEdit::SetMeta {
                path,
                owner,
                gid,
                mode,
                materialize_groups: false,
            },
        )
    }

    /// USR-02/USR-05: set the owner of an existing
    /// path to an enabled user, preserving its mode
    /// and its explicit group; a legacy implicit
    /// gid follows the new owner's primary group
    /// (it was never an explicit assignment).
    pub fn chown_record(&self, path: &[u8], owner_name: &[u8]) -> Result<Record, FsError> {
        if !self.writable() {
            return Err(FsError::ReadOnly);
        }
        if path != b"/" && !vfs_path_is_valid(path) {
            return Err(FsError::InvalidName);
        }
        let user = self
            .record
            .user_by_name(owner_name)
            .ok_or(FsError::NotFound)?;
        if user.disabled {
            return Err(FsError::PermissionDenied);
        }
        let (_, gid, mode) = self
            .record
            .path_owner_group_mode(path)
            .ok_or(FsError::NotFound)?;
        self.vfs_table_record(
            VfsAction::Keep,
            TailEdit::SetMeta {
                path,
                owner: user.uid,
                gid,
                mode,
                materialize_groups: false,
            },
        )
    }

    /// USR-02: write a small file as the selected
    /// user, enforcing mode bits in the same append:
    /// an existing file needs write access (owner and
    /// mode preserved); a new file needs write+execute
    /// on its parent directory and is owned by the
    /// user with mode 644. Denial appends nothing.
    #[inline(never)]
    pub fn write_as_record(
        &self,
        user_name: &[u8],
        path: &[u8],
        data: &[u8],
    ) -> Result<Record, FsError> {
        if !self.writable() {
            return Err(FsError::ReadOnly);
        }
        if !vfs_path_is_valid(path) {
            return Err(FsError::InvalidName);
        }
        let user = self
            .record
            .user_by_name(user_name)
            .ok_or(FsError::NotFound)?;
        if user.disabled {
            return Err(FsError::PermissionDenied);
        }
        // USR-03: fabric.key is root-only on the
        // write-as surface too, create included.
        Self::fabric_guard(user.uid, path)?;
        self.vfs_parent_check(path)?;
        let name = vfs_basename(path);
        match self.record.vfs_stat(path) {
            Some(stat) if stat.kind == VfsKind::Dir => Err(FsError::IsDir),
            Some(_) => {
                if self.record.access_allowed(user.uid, path, true) != Some(true) {
                    return Err(FsError::PermissionDenied);
                }
                let action = if self.record.vfs_find(path).is_some() {
                    VfsAction::Keep
                } else {
                    VfsAction::Add {
                        kind: VfsKind::File,
                        path,
                        second_dir: None,
                    }
                };
                self.fs_put_inner(name, data, action, TailEdit::Keep)
            }
            None => {
                if self.record.object_size(name).is_some() {
                    return Err(FsError::Exists);
                }
                let parent = vfs_parent(path);
                if self.record.access_allowed(user.uid, parent, true) != Some(true) {
                    return Err(FsError::PermissionDenied);
                }
                let tail = if user.uid == ROOT_UID {
                    TailEdit::Keep
                } else {
                    TailEdit::SetMeta {
                        path,
                        owner: user.uid,
                        gid: self
                            .record
                            .user_primary_gid(user.uid)
                            .unwrap_or(OPERATOR_GID),
                        mode: DEFAULT_FILE_MODE,
                        materialize_groups: false,
                    }
                };
                self.fs_put_inner(
                    name,
                    data,
                    VfsAction::Add {
                        kind: VfsKind::File,
                        path,
                        second_dir: None,
                    },
                    tail,
                )
            }
        }
    }

    /// STO-19: first slot of a `span`-slot append that
    /// overwrites neither the last-good header nor the
    /// live big-object chunks, searching forward from
    /// the append cursor (wrapping). `None` is the
    /// classed capacity refusal: on a 16-slot store a
    /// maximum-size big object cannot be replaced
    /// while its predecessor stays live, by design.
    pub fn alloc_span(&self, span: usize) -> Option<usize> {
        let capacity = self.slot_capacity as usize;
        if span == 0 || span >= capacity {
            return None;
        }
        let live = self.record.big_object();
        for offset in 0..capacity {
            let start = (self.next_slot + offset) % capacity;
            let fits = (0..span).all(|step| {
                let slot = (start + step) % capacity;
                if self.record.seq != 0 && slot == self.last_slot as usize {
                    return false;
                }
                match live {
                    Some(big) => !(0..big.chunk_count)
                        .any(|index| (big.first_chunk_slot as usize + index) % capacity == slot),
                    None => true,
                }
            });
            if fits {
                return Some(start);
            }
        }
        None
    }

    /// STO-19: reserve a `span`-slot append: move the
    /// cursor to the allocated start (the write sinks
    /// use `next_slot` as the header slot). Refusal
    /// leaves the cursor untouched.
    pub fn prepare_append(&mut self, span: usize) -> Option<usize> {
        let start = self.alloc_span(span)?;
        self.next_slot = start;
        Some(start)
    }

    /// FS-01: the record to append for `fs put`
    /// (create or replace one named object; data is
    /// arbitrary bytes up to `OBJECT_DATA_MAX_BYTES`,
    /// the operator surface supplies printable text).
    /// Replacement keeps the object's list position.
    /// Every refusal appends nothing.
    pub fn fs_put_record(&self, name: &[u8], data: &[u8]) -> Result<Record, FsError> {
        self.fs_put_record_as(ROOT_UID, name, data)
    }

    /// USR-03: flat put as caller `uid` (root path
    /// `/<name>`): existing file needs write access, a
    /// new file needs write+execute on `/` and is
    /// owned by the caller mode 644.
    pub fn fs_put_record_as(&self, uid: u16, name: &[u8], data: &[u8]) -> Result<Record, FsError> {
        // VFS-01: the flat surface is root-scoped; a
        // same-basename file in a directory conflicts.
        if let Some(path) = self.record.vfs_file_path_for(name) {
            if vfs_parent(path) != b"/" {
                return Err(FsError::Exists);
            }
        }
        let mut path = [0u8; 1 + OBJECT_NAME_MAX_BYTES];
        if name.len() > OBJECT_NAME_MAX_BYTES {
            return Err(FsError::InvalidName);
        }
        path[0] = b'/';
        path[1..1 + name.len()].copy_from_slice(name);
        let path = &path[..1 + name.len()];
        Self::fabric_guard(uid, path)?;
        let existing = self.record.vfs_stat(path).is_some();
        if existing {
            self.caller_allowed(uid, path, true)?;
            self.fs_put_inner(name, data, VfsAction::Keep, TailEdit::Keep)
        } else {
            self.caller_allowed(uid, b"/", true)?;
            self.fs_put_inner(
                name,
                data,
                VfsAction::Keep,
                self.created_tail(uid, path, DEFAULT_FILE_MODE),
            )
        }
    }

    fn fs_put_inner(
        &self,
        name: &[u8],
        data: &[u8],
        action: VfsAction<'_>,
        tail: TailEdit<'_>,
    ) -> Result<Record, FsError> {
        if !self.writable() {
            return Err(FsError::ReadOnly);
        }
        let mut record = self.next_record().ok_or(FsError::SequenceExhausted)?;
        if !object_name_is_valid(name) {
            return Err(FsError::InvalidName);
        }
        if data.len() > OBJECT_DATA_MAX_BYTES {
            return Err(FsError::InvalidData);
        }
        if self
            .record
            .big_object()
            .is_some_and(|big| big.name_bytes() == name)
        {
            return Err(FsError::Full);
        }
        let existing = (0..self.record.object_count())
            .find(|&index| self.record.object_at(index).map(|(n, _)| n) == Some(name));
        let count = self.record.object_count();
        if existing.is_none() && count >= MAX_OBJECTS {
            return Err(FsError::Full);
        }
        // Rebuild the packed region with the new entry
        // substituted (or appended) and check the total
        // against the region capacity before committing
        // to an append: capacity refusal is transactional.
        let mut objects = [0u8; OBJECT_REGION_BYTES];
        let new_count = if existing.is_some() { count } else { count + 1 };
        objects[0] = new_count as u8;
        let mut cursor = 1usize;
        for index in 0..count {
            let (entry_name, entry_data) = self.record.object_at(index).expect("validated");
            let (entry_name, entry_data) = if Some(index) == existing {
                (name, data)
            } else {
                (entry_name, entry_data)
            };
            let end = cursor + 2 + entry_name.len() + entry_data.len();
            if end > OBJECT_REGION_BYTES {
                return Err(FsError::Full);
            }
            objects[cursor] = entry_name.len() as u8;
            objects[cursor + 1] = entry_data.len() as u8;
            objects[cursor + 2..cursor + 2 + entry_name.len()].copy_from_slice(entry_name);
            objects[cursor + 2 + entry_name.len()..end].copy_from_slice(entry_data);
            cursor = end;
        }
        if existing.is_none() {
            let end = cursor + 2 + name.len() + data.len();
            if end > OBJECT_REGION_BYTES {
                return Err(FsError::Full);
            }
            objects[cursor] = name.len() as u8;
            objects[cursor + 1] = data.len() as u8;
            objects[cursor + 2..cursor + 2 + name.len()].copy_from_slice(name);
            objects[cursor + 2 + name.len()..end].copy_from_slice(data);
            cursor = end;
        }
        let descriptor = self.descriptor_tail();
        if cursor + descriptor.len() > OBJECT_REGION_BYTES {
            return Err(FsError::Full);
        }
        objects[cursor..cursor + descriptor.len()].copy_from_slice(descriptor);
        cursor += descriptor.len();
        record.objects_len = self
            .write_vfs_table(&mut objects, cursor, action, tail)
            .ok_or(FsError::Full)?;
        record.objects = objects;
        Ok(record)
    }

    /// STO-19: the header record for `fs putbig`: one
    /// multi-sector object (generated pattern payload,
    /// see `big_pattern_byte`) whose chunk sectors the
    /// caller writes at `start_slot + 1..` (wrapping)
    /// and flushes before this header. Small objects
    /// are preserved verbatim; replacing a big object
    /// of a different name, or colliding with a small
    /// name, is the classed capacity refusal.
    pub fn fs_put_big_record(
        &self,
        name: &[u8],
        total_len: usize,
        start_slot: usize,
    ) -> Result<Record, FsError> {
        self.fs_put_big_record_as(ROOT_UID, name, total_len, start_slot)
    }

    /// USR-03: flat putbig as caller `uid`, same
    /// write rules as [`Self::fs_put_record_as`].
    pub fn fs_put_big_record_as(
        &self,
        uid: u16,
        name: &[u8],
        total_len: usize,
        start_slot: usize,
    ) -> Result<Record, FsError> {
        if let Some(path) = self.record.vfs_file_path_for(name) {
            if vfs_parent(path) != b"/" {
                return Err(FsError::Exists);
            }
        }
        let mut path = [0u8; 1 + OBJECT_NAME_MAX_BYTES];
        if name.len() > OBJECT_NAME_MAX_BYTES {
            return Err(FsError::InvalidName);
        }
        path[0] = b'/';
        path[1..1 + name.len()].copy_from_slice(name);
        let path = &path[..1 + name.len()];
        Self::fabric_guard(uid, path)?;
        let existing = self.record.vfs_stat(path).is_some();
        if existing {
            self.caller_allowed(uid, path, true)?;
            self.fs_put_big_inner(name, total_len, start_slot, VfsAction::Keep, TailEdit::Keep)
        } else {
            self.caller_allowed(uid, b"/", true)?;
            self.fs_put_big_inner(
                name,
                total_len,
                start_slot,
                VfsAction::Keep,
                self.created_tail(uid, path, DEFAULT_FILE_MODE),
            )
        }
    }

    fn fs_put_big_inner(
        &self,
        name: &[u8],
        total_len: usize,
        start_slot: usize,
        action: VfsAction<'_>,
        tail: TailEdit<'_>,
    ) -> Result<Record, FsError> {
        if !self.writable() {
            return Err(FsError::ReadOnly);
        }
        let mut record = self.next_record().ok_or(FsError::SequenceExhausted)?;
        if !object_name_is_valid(name) {
            return Err(FsError::InvalidName);
        }
        if total_len == 0 || total_len > BIG_OBJECT_MAX_BYTES {
            return Err(FsError::InvalidData);
        }
        if self.record.object_get(name).is_some()
            || self
                .record
                .big_object()
                .is_some_and(|big| big.name_bytes() != name)
        {
            return Err(FsError::Full);
        }
        let chunk_count = total_len.div_ceil(CHUNK_DATA_BYTES);
        let small_end = self
            .record
            .vfs_table_offset()
            .unwrap_or(self.record.objects_len)
            - self.descriptor_tail().len();
        let descriptor_len = big_descriptor_len(name.len(), chunk_count);
        // With no small objects the region still carries
        // the zero count byte before the descriptor.
        let base = if small_end == 0 { 1 } else { small_end };
        if base + descriptor_len > OBJECT_REGION_BYTES {
            return Err(FsError::Full);
        }
        let mut objects = [0u8; OBJECT_REGION_BYTES];
        objects[..small_end].copy_from_slice(&self.record.objects[..small_end]);
        let mut at = base;
        objects[at] = name.len() as u8;
        at += 1;
        objects[at..at + name.len()].copy_from_slice(name);
        at += name.len();
        objects[at..at + 2].copy_from_slice(&(total_len as u16).to_le_bytes());
        at += 2;
        objects[at] = chunk_count as u8;
        at += 1;
        objects[at..at + 8].copy_from_slice(&record.seq.to_le_bytes());
        at += 8;
        let first_chunk = (start_slot + 1) % self.slot_capacity as usize;
        objects[at..at + 4].copy_from_slice(&(first_chunk as u32).to_le_bytes());
        at += 4;
        let seed = name[0];
        objects[at..at + 4].copy_from_slice(&big_pattern_crc(seed, 0, total_len).to_le_bytes());
        at += 4;
        for index in 0..chunk_count {
            let start = index * CHUNK_DATA_BYTES;
            let len = total_len.saturating_sub(start).min(CHUNK_DATA_BYTES);
            objects[at..at + 4].copy_from_slice(&big_pattern_crc(seed, start, len).to_le_bytes());
            at += 4;
        }
        record.objects_len = self
            .write_vfs_table(&mut objects, at, action, tail)
            .ok_or(FsError::Full)?;
        record.objects = objects;
        Ok(record)
    }

    /// FS-01: the record to append for `fs rm` (delete
    /// one named object, compacting the packed region).
    /// Deleting the last object returns the record to
    /// v2 form. Every refusal appends nothing.
    pub fn fs_delete_record(&self, name: &[u8]) -> Result<Record, FsError> {
        self.fs_delete_record_as(ROOT_UID, name)
    }

    /// USR-03: flat delete as caller `uid`:
    /// write+execute on `/`.
    pub fn fs_delete_record_as(&self, uid: u16, name: &[u8]) -> Result<Record, FsError> {
        Self::fabric_guard(uid, name)?;
        if self.record.object_get(name).is_some()
            || self
                .record
                .big_object()
                .is_some_and(|big| big.name_bytes() == name)
        {
            self.caller_allowed(uid, b"/", true)?;
        }
        // VFS-01: root-scoped; deleting a root file
        // also drops its table entry in the same append.
        match self.record.vfs_file_path_for(name) {
            Some(path) if vfs_parent(path) != b"/" => Err(FsError::NotFound),
            Some(path) => self.fs_delete_inner(name, VfsAction::Remove(path)),
            None => {
                // Legacy root file: Remove drops its
                // metadata entry too (USR-02).
                let mut path = [0u8; 1 + OBJECT_NAME_MAX_BYTES];
                if name.len() > OBJECT_NAME_MAX_BYTES {
                    return Err(FsError::InvalidName);
                }
                path[0] = b'/';
                path[1..1 + name.len()].copy_from_slice(name);
                self.fs_delete_inner(name, VfsAction::Remove(&path[..1 + name.len()]))
            }
        }
    }

    fn fs_delete_inner(&self, name: &[u8], action: VfsAction<'_>) -> Result<Record, FsError> {
        if !self.writable() {
            return Err(FsError::ReadOnly);
        }
        let mut record = self.next_record().ok_or(FsError::SequenceExhausted)?;
        if !object_name_is_valid(name) {
            return Err(FsError::InvalidName);
        }
        let big_match = self
            .record
            .big_object()
            .is_some_and(|big| big.name_bytes() == name);
        if self.record.object_get(name).is_none() && !big_match {
            return Err(FsError::NotFound);
        }
        let count = self.record.object_count();
        let tail = if big_match {
            &[][..]
        } else {
            self.descriptor_tail()
        };
        let kept = if big_match { count } else { count - 1 };
        let mut objects = [0u8; OBJECT_REGION_BYTES];
        objects[0] = kept as u8;
        let mut cursor = 1usize;
        for index in 0..count {
            let (entry_name, entry_data) = self.record.object_at(index).expect("validated");
            if entry_name == name && !big_match {
                continue;
            }
            let end = cursor + 2 + entry_name.len() + entry_data.len();
            objects[cursor] = entry_name.len() as u8;
            objects[cursor + 1] = entry_data.len() as u8;
            objects[cursor + 2..cursor + 2 + entry_name.len()].copy_from_slice(entry_name);
            objects[cursor + 2 + entry_name.len()..end].copy_from_slice(entry_data);
            cursor = end;
        }
        objects[cursor..cursor + tail.len()].copy_from_slice(tail);
        cursor += tail.len();
        let len = self
            .write_vfs_table(&mut objects, cursor, action, TailEdit::Keep)
            .ok_or(FsError::Full)?;
        record.objects_len = if len == 1 && objects[0] == 0 { 0 } else { len };
        record.objects = objects;
        Ok(record)
    }

    /// Commit an appended record after the device write and
    /// flush both succeeded: it becomes last-good and the
    /// append cursor advances (wrapping over the oldest).
    pub fn commit_append(&mut self, record: Record) {
        self.last_slot = self.next_slot as u32;
        self.record = record;
        self.next_slot = (self.next_slot + 1) % (self.slot_capacity.max(1) as usize);
    }

    /// STO-19: commit a multi-slot append whose header
    /// landed at `start_slot` after its chunk sectors:
    /// last-good is the header, the cursor follows the
    /// whole span.
    pub fn commit_append_span(&mut self, record: Record, start_slot: usize, span: usize) {
        self.last_slot = start_slot as u32;
        self.record = record;
        self.next_slot = (start_slot + span) % (self.slot_capacity.max(1) as usize);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(seq: u64, boot: u64, note: &[u8]) -> Record {
        let mut out = Record {
            seq,
            boot_count: boot,
            node_id: 0x5a59_524f_5330_3031,
            note_len: note.len(),
            note: [0; NOTE_MAX_BYTES],
            objects_len: 0,
            objects: [0; OBJECT_REGION_BYTES],
        };
        out.note[..note.len()].copy_from_slice(note);
        out
    }

    #[test]
    fn crc32_known_vector() {
        // binascii.crc32(b"123456789") == 0xcbf43926.
        assert_eq!(crc32_update(0, b"123456789"), 0xcbf4_3926);
        assert_eq!(crc32_update(0, b""), 0);
    }

    #[test]
    fn record_round_trip_and_corruption_rejection() {
        let sector = encode_record(&record(3, 2, b"hello-zyros"));
        let (class, decoded) = decode_sector(&sector);
        assert_eq!(class, SlotClass::Valid);
        assert_eq!(decoded, Some(record(3, 2, b"hello-zyros")));
        // One flipped byte anywhere is corruption, including
        // the padding and the CRC field itself.
        for offset in [0, 8, 12, 16, 24, 32, 40, 95, 96, 100, 511] {
            let mut torn = sector;
            torn[offset] ^= 0x01;
            assert_eq!(decode_sector(&torn).0, SlotClass::Corrupt, "{offset}");
        }
        // A torn (half-written) sector is corrupt, not valid.
        let mut torn = [0u8; SECTOR_BYTES];
        torn[..200].copy_from_slice(&sector[..200]);
        torn[200..].fill(0xa5);
        assert_eq!(decode_sector(&torn).0, SlotClass::Corrupt);
        assert_eq!(decode_sector(&[0u8; SECTOR_BYTES]).0, SlotClass::Empty);
    }

    #[test]
    fn scan_picks_last_good_over_torn_newest() {
        let mut slots = [[0u8; SECTOR_BYTES]; SLOT_COUNT];
        slots[0] = encode_record(&record(1, 1, b""));
        slots[1] = encode_record(&record(2, 1, b"hello-zyros"));
        slots[2] = encode_record(&record(3, 2, b"hello-zyros"));
        slots[2][40] ^= 0xff; // torn boot append
        let scan = scan_slots(&slots);
        assert_eq!(scan.valid_slots, 2);
        assert_eq!(scan.corrupt_slots, 1);
        assert_eq!(scan.empty_slots, 13);
        let (slot, best) = scan.best.expect("last-good");
        assert_eq!(slot, 1);
        assert_eq!(best.seq, 2);
        assert_eq!(best.note_bytes(), b"hello-zyros");
        // Mount overwrites the torn slot first.
        let state = StoreState::mount(&scan);
        assert_eq!(state.next_slot, 2);
        assert!(state.note_at_boot);
        assert_eq!(state.boot_record().unwrap().seq, 3);
        assert_eq!(state.boot_record().unwrap().boot_count, 2);
    }

    #[test]
    fn ramdisk_append_wrap_and_reboot() {
        let mut disk = RamDisk::new();
        // Three boots, each appending boot + note records,
        // remounting from the ramdisk sectors every time.
        for boot in 1..=3u64 {
            let scan = scan_slots(&disk.sectors);
            let mut state = StoreState::mount(&scan);
            assert_eq!(state.record.boot_count, boot - 1);
            assert_eq!(state.note_at_boot, boot > 1);
            let boot_record = state.boot_record_with_identity(0x1234).unwrap();
            assert!(disk.write_sector(state.next_slot as u64, &encode_record(&boot_record)));
            assert!(disk.flush());
            state.commit_append(boot_record);
            let note = state.note_record(b"hello-zyros").expect("note");
            assert!(disk.write_sector(state.next_slot as u64, &encode_record(&note)));
            assert!(disk.flush());
            state.commit_append(note);
            assert_eq!(state.record.seq, boot * 2);
            assert_eq!(state.record.boot_count, boot);
        }
        assert_eq!((disk.writes, disk.flushes), (6, 6));
        // Wrap: append past the slot count; last-good is
        // still the highest sequence and never overwritten
        // while it is the newest.
        let scan = scan_slots(&disk.sectors);
        let mut state = StoreState::mount(&scan);
        for _ in 0..20 {
            let next = state.note_record(b"wrap").expect("note");
            assert!(disk.write_sector(state.next_slot as u64, &encode_record(&next)));
            state.commit_append(next);
        }
        let scan = scan_slots(&disk.sectors);
        let (_, best) = scan.best.expect("wrapped last-good");
        assert_eq!(best.seq, 26);
        assert_eq!(best.note_bytes(), b"wrap");
        assert_eq!(scan.valid_slots, SLOT_COUNT as u64);
    }

    #[test]
    fn device_submission_validates_before_owning_the_bounce_frame() {
        let mut queue = RequestQueue::new();
        let write = BlockRequest {
            op: BlockOp::Write,
            sector: 1,
        };
        let read = BlockRequest {
            op: BlockOp::Read,
            sector: 1,
        };
        let flush = BlockRequest {
            op: BlockOp::Flush,
            sector: 0,
        };
        for (request, capacity, data) in [
            (write, 2, false),
            (write, 1, true),
            (read, 2, true),
            (read, 1, false),
            (flush, 0, false),
            (flush, 2, true),
        ] {
            assert!(!queue.submit_device(request, capacity, data));
            assert_eq!(queue.head(), None);
            assert_eq!(queue.submitted(), 0);
        }
        assert!(queue.submit_device(write, 2, true));
        assert!(!queue.submit_device(flush, 2, false));
        assert_eq!(queue.complete(), Some(write));
        assert!(queue.submit_device(flush, 2, false));
        assert_eq!(queue.complete(), Some(flush));
        assert_eq!(
            (queue.submitted(), queue.completed(), queue.refused()),
            (2, 2, 7)
        );
    }

    #[test]
    fn note_validation_and_queue_bounds() {
        assert!(note_is_valid(b"hello-zyros"));
        assert!(note_is_valid(&[b'x'; NOTE_MAX_BYTES]));
        assert!(!note_is_valid(b""));
        assert!(!note_is_valid(&[b'x'; NOTE_MAX_BYTES + 1]));
        assert!(!note_is_valid(b"bad\tnote"));
        assert!(!note_is_valid(&[0x7f]));
        let mut queue = RequestQueue::new();
        for sector in 0..QUEUE_DEPTH as u64 {
            assert!(queue.submit(BlockRequest {
                op: BlockOp::Read,
                sector,
            }));
        }
        assert!(!queue.submit(BlockRequest {
            op: BlockOp::Flush,
            sector: 0,
        }));
        assert_eq!(queue.refused(), 1);
        for sector in 0..QUEUE_DEPTH as u64 {
            assert_eq!(
                queue.complete(),
                Some(BlockRequest {
                    op: BlockOp::Read,
                    sector,
                })
            );
        }
        assert!(queue.is_empty());
        assert_eq!(queue.complete(), None);
        assert_eq!((queue.submitted(), queue.completed()), (4, 4));
        assert_eq!(DMA_FRAMES, 5);
    }

    #[test]
    fn node_identity_generation_and_v1_upgrade() {
        assert_ne!(generate_node_id(0), 0);
        assert_eq!(generate_node_id(42), generate_node_id(42));
        assert_ne!(generate_node_id(42), generate_node_id(43));
        // A v1 sector (NV-07 disk) decodes with node_id 0.
        let mut sector = encode_record(&record(2, 1, b"hello-zyros"));
        sector[8..12].copy_from_slice(&RECORD_VERSION_V1.to_le_bytes());
        sector[NODE_ID_OFFSET..NODE_ID_OFFSET + 8].fill(0);
        let crc = sector_crc(&sector);
        sector[CRC_OFFSET..CRC_OFFSET + 4].copy_from_slice(&crc.to_le_bytes());
        let (class, decoded) = decode_sector(&sector);
        assert_eq!(class, SlotClass::Valid);
        assert_eq!(decoded.expect("v1").node_id, 0);
        // Mounting it generates an identity in the boot
        // record and preserves note/boot progression; the
        // next boot preserves that identity verbatim.
        let mut slots = [[0u8; SECTOR_BYTES]; SLOT_COUNT];
        slots[0] = sector;
        let state = StoreState::mount(&scan_slots(&slots));
        assert!(!state.has_node_id());
        let boot = state.boot_record_with_identity(1234).unwrap();
        assert_ne!(boot.node_id, 0);
        assert_eq!(boot.boot_count, 2);
        assert_eq!(boot.note_bytes(), b"hello-zyros");
        slots[1] = encode_record(&boot);
        let state = StoreState::mount(&scan_slots(&slots));
        assert!(state.has_node_id());
        assert_eq!(
            state.boot_record_with_identity(9999).unwrap().node_id,
            boot.node_id
        );
        // A v2 record with a zero identity is corrupt, and
        // a torn newest identity record falls back to the
        // last-good identity.
        let mut bad = encode_record(&boot);
        bad[NODE_ID_OFFSET..NODE_ID_OFFSET + 8].fill(0);
        let crc = sector_crc(&bad);
        bad[CRC_OFFSET..CRC_OFFSET + 4].copy_from_slice(&crc.to_le_bytes());
        assert_eq!(decode_sector(&bad).0, SlotClass::Corrupt);
        slots[2] = encode_record(&state.boot_record().unwrap());
        slots[2][NODE_ID_OFFSET] ^= 0xff;
        let scan = scan_slots(&slots);
        assert_eq!(scan.corrupt_slots, 1);
        assert_eq!(scan.best.expect("last-good").1.node_id, boot.node_id);
    }
    #[test]
    fn fix02_mount_states_and_identity_protection() {
        // Fresh: all empty, writable, identity generated.
        let slots = [[0u8; SECTOR_BYTES]; SLOT_COUNT];
        let state = StoreState::mount(&scan_slots(&slots));
        assert_eq!(state.mount_state, MountState::Fresh);
        assert!(state.writable());
        assert_ne!(state.boot_record_with_identity(7).unwrap().node_id, 0);

        // Healthy then Degraded (torn successor).
        let mut slots = [[0u8; SECTOR_BYTES]; SLOT_COUNT];
        slots[0] = encode_record(&record(1, 1, b"hello-zyros"));
        let state = StoreState::mount(&scan_slots(&slots));
        assert_eq!(state.mount_state, MountState::Healthy);
        slots[1] = encode_record(&record(2, 2, b"hello-zyros"));
        slots[1][40] ^= 0xff;
        let state = StoreState::mount(&scan_slots(&slots));
        assert_eq!(state.mount_state, MountState::Degraded);
        assert!(state.writable());
        assert_eq!(state.record.seq, 1);

        // Corrupt: every record damaged. Recovery only:
        // no identity minted, no note append.
        let mut slots = [[0u8; SECTOR_BYTES]; SLOT_COUNT];
        for slot in slots.iter_mut().take(3) {
            *slot = encode_record(&record(1, 1, b"hello-zyros"));
            slot[40] ^= 0xff;
        }
        let scan = scan_slots(&slots);
        assert_eq!(scan.mount_state(), MountState::Corrupt);
        let state = StoreState::mount(&scan);
        assert!(!state.writable());
        assert_eq!(state.boot_record_with_identity(7).unwrap().node_id, 0);
        assert_eq!(state.note_record(b"x"), None);

        // Unsupported: intact record, unknown version.
        let mut future = encode_record(&record(9, 9, b"hello-zyros"));
        future[8..12].copy_from_slice(&99u32.to_le_bytes());
        let crc = sector_crc(&future);
        future[CRC_OFFSET..CRC_OFFSET + 4].copy_from_slice(&crc.to_le_bytes());
        assert_eq!(decode_sector(&future).0, SlotClass::Unsupported);
        let mut slots = [[0u8; SECTOR_BYTES]; SLOT_COUNT];
        slots[0] = future;
        let state = StoreState::mount(&scan_slots(&slots));
        assert_eq!(state.mount_state, MountState::UnsupportedVersion);
        assert!(!state.writable());
        assert_eq!(state.boot_record_with_identity(7).unwrap().node_id, 0);
        assert_eq!(state.note_record(b"x"), None);

        // ReadOnly: last-good served, newer record protected.
        slots[1] = encode_record(&record(1, 1, b"hello-zyros"));
        let state = StoreState::mount(&scan_slots(&slots));
        assert_eq!(state.mount_state, MountState::ReadOnly);
        assert!(!state.writable());
        assert_eq!(state.record.node_id, 0x5a59_524f_5330_3031);
        assert_eq!(state.note_record(b"x"), None);
        // Unknown version with bad CRC is corruption, not
        // an intact future record.
        let mut bad = future;
        bad[40] ^= 0xff;
        assert_eq!(decode_sector(&bad).0, SlotClass::Corrupt);
    }
    #[test]
    fn rec01_io_failure_degrades_mount_and_abandons_head() {
        // Healthy mount with a note: device failure
        // degrades to read-only, last-good identity and
        // note keep serving, appends refuse.
        let mut slots = [[0u8; SECTOR_BYTES]; SLOT_COUNT];
        slots[0] = encode_record(&record(3, 2, b"hello-zyros"));
        let mut state = StoreState::mount(&scan_slots(&slots));
        assert_eq!(state.mount_state, MountState::Healthy);
        assert!(state.writable());
        assert_eq!(state.note_io_failure(), MountState::ReadOnly);
        assert_eq!(state.io_failures, 1);
        assert!(!state.writable());
        assert_eq!(state.record.node_id, 0x5a59_524f_5330_3031);
        assert_eq!(state.note_record(b"x"), None);
        // Repeated failures stay read-only and count.
        assert_eq!(state.note_io_failure(), MountState::ReadOnly);
        assert_eq!(state.io_failures, 2);
        // Recovery mounts keep their exact state: a
        // device error never weakens identity rules.
        let mut corrupt = [[0u8; SECTOR_BYTES]; SLOT_COUNT];
        corrupt[0] = encode_record(&record(1, 1, b"hello-zyros"));
        corrupt[0][40] ^= 0xff;
        let mut state = StoreState::mount(&scan_slots(&corrupt));
        assert_eq!(state.mount_state, MountState::Corrupt);
        assert_eq!(state.note_io_failure(), MountState::Corrupt);
        assert_eq!(state.record.node_id, 0);
        // Queue abandon: head counted abandoned, never
        // completed, queue empty and reusable.
        let mut queue = RequestQueue::new();
        let write = BlockRequest {
            op: BlockOp::Write,
            sector: 1,
        };
        assert!(queue.submit_device(write, 16, true));
        assert_eq!(queue.abandon(), Some(write));
        assert_eq!(queue.abandoned(), 1);
        assert_eq!(queue.completed(), 0);
        assert!(queue.is_empty());
        assert_eq!(queue.abandon(), None);
        assert!(queue.submit_device(write, 16, true));
        assert_eq!(queue.complete(), Some(write));
        assert_eq!(queue.completed(), 1);
    }
    fn mounted_with_objects() -> (RamDisk, StoreState) {
        // Fresh disk -> boot append -> two objects + note,
        // each appended and flushed through the ramdisk.
        let mut disk = RamDisk::new();
        let mut state = StoreState::mount(&scan_slots(&disk.sectors));
        let boot = state.boot_record_with_identity(0x1234).unwrap();
        assert!(disk.write_sector(state.next_slot as u64, &encode_record(&boot)));
        assert!(disk.flush());
        state.commit_append(boot);
        for (name, data) in [
            (b"alpha".as_slice(), b"one".as_slice()),
            (b"beta.txt".as_slice(), b"two two".as_slice()),
        ] {
            let record = state.fs_put_record(name, data).expect("put");
            assert!(disk.write_sector(state.next_slot as u64, &encode_record(&record)));
            assert!(disk.flush());
            state.commit_append(record);
        }
        let note = state.note_record(b"hello-zyros").expect("note");
        assert!(disk.write_sector(state.next_slot as u64, &encode_record(&note)));
        state.commit_append(note);
        (disk, state)
    }

    #[test]
    fn fs01_objects_round_trip_reboot_and_v2_compat() {
        let (disk, state) = mounted_with_objects();
        // LOG-01: the boot append carries the boot
        // event, so the boot record and every later
        // whole-state record are v9.
        let version = |sector: &[u8; SECTOR_BYTES]| {
            u32::from_le_bytes([sector[8], sector[9], sector[10], sector[11]])
        };
        assert_eq!(version(&disk.sectors[0]), RECORD_VERSION_V9);
        assert_eq!(version(&disk.sectors[1]), RECORD_VERSION_V9);
        // Note append preserved the objects (whole-state).
        assert_eq!(state.record.object_count(), 2);
        assert_eq!(state.record.object_get(b"alpha"), Some(b"one".as_slice()));
        // Reboot: remount from sectors, identity/note/objects
        // together, boot append preserves all three.
        let mut state = StoreState::mount(&scan_slots(&disk.sectors));
        assert_eq!(state.mount_state, MountState::Healthy);
        assert_eq!(
            state.record.object_get(b"beta.txt"),
            Some(b"two two".as_slice())
        );
        assert_eq!(state.record.note_bytes(), b"hello-zyros");
        let boot = state.boot_record_with_identity(9999).unwrap();
        assert_eq!(boot.node_id, state.record.node_id);
        assert_eq!(boot.object_count(), 2);
        state.commit_append(boot);
        // Replace keeps list position; delete compacts;
        // deleting the last object keeps the v9 tail
        // (users/log), so the record stays v9.
        let replaced = state.fs_put_record(b"alpha", b"ONE!").expect("replace");
        assert_eq!(
            replaced.object_at(0),
            Some((b"alpha".as_slice(), b"ONE!".as_slice()))
        );
        state.commit_append(replaced);
        let deleted = state.fs_delete_record(b"alpha").expect("delete");
        assert_eq!(deleted.object_count(), 1);
        assert_eq!(
            deleted.object_at(0).map(|(n, _)| n),
            Some(b"beta.txt".as_slice())
        );
        state.commit_append(deleted);
        let empty = state.fs_delete_record(b"beta.txt").expect("delete last");
        assert_eq!(empty.object_count(), 0);
        assert!(empty.log_count() > 0);
        assert_eq!(version(&encode_record(&empty)), RECORD_VERSION_V9);
        assert_eq!(decode_sector(&encode_record(&empty)).1, Some(empty));
    }

    #[test]
    fn fs01_torn_append_falls_back_and_corrupt_region_rejected() {
        let (mut disk, state) = mounted_with_objects();
        // Torn newest append (an fs put): last-good objects win.
        let torn = state.fs_put_record(b"alpha", b"torn-value").expect("put");
        disk.sectors[state.next_slot] = encode_record(&torn);
        disk.sectors[state.next_slot][200] ^= 0xff;
        let scan = scan_slots(&disk.sectors);
        assert_eq!(scan.mount_state(), MountState::Degraded);
        let recovered = StoreState::mount(&scan);
        assert_eq!(
            recovered.record.object_get(b"alpha"),
            Some(b"one".as_slice())
        );
        assert_eq!(recovered.record.node_id, state.record.node_id);
        // Malformed packed regions are corrupt even with a
        // recomputed CRC: duplicate names, bad name, count
        // over the bound, non-zero padding, v2 with objects,
        // v3 without objects.
        let good = encode_record(&state.record);
        let recrc = |sector: &mut [u8; SECTOR_BYTES]| {
            let crc = sector_crc(sector);
            sector[CRC_OFFSET..CRC_OFFSET + 4].copy_from_slice(&crc.to_le_bytes());
        };
        let mut dup = good;
        let mut region = [0u8; OBJECT_REGION_BYTES];
        region[0] = 2;
        region[1] = 5;
        region[2] = 1;
        region[3..8].copy_from_slice(b"alpha");
        region[8] = b'x';
        region[9] = 5;
        region[10] = 1;
        region[11..16].copy_from_slice(b"alpha");
        region[16] = b'y';
        dup[OBJECTS_OFFSET..].copy_from_slice(&region);
        recrc(&mut dup);
        assert_eq!(decode_sector(&dup).0, SlotClass::Corrupt);
        let mut bad_name = good;
        bad_name[OBJECTS_OFFSET + 3] = b'A';
        recrc(&mut bad_name);
        assert_eq!(decode_sector(&bad_name).0, SlotClass::Corrupt);
        let mut over_count = good;
        over_count[OBJECTS_OFFSET] = (MAX_OBJECTS + 1) as u8;
        recrc(&mut over_count);
        assert_eq!(decode_sector(&over_count).0, SlotClass::Corrupt);
        let mut padded = good;
        padded[511] = 1;
        recrc(&mut padded);
        assert_eq!(decode_sector(&padded).0, SlotClass::Corrupt);
        let mut v2_objects = good;
        v2_objects[8..12].copy_from_slice(&RECORD_VERSION.to_le_bytes());
        recrc(&mut v2_objects);
        assert_eq!(decode_sector(&v2_objects).0, SlotClass::Corrupt);
        let mut v3_empty = encode_record(&record(4, 2, b"hello-zyros"));
        v3_empty[8..12].copy_from_slice(&RECORD_VERSION_V3.to_le_bytes());
        recrc(&mut v3_empty);
        assert_eq!(decode_sector(&v3_empty).0, SlotClass::Corrupt);
    }

    #[test]
    fn sequence_and_boot_count_exhaustion_refuse_appends() {
        // FIX-STO-01 (ADR-126): a last-good record at
        // u64::MAX must refuse every append instead of
        // wrapping to the invalid sequence/boot 0.
        let mut slots = [[0u8; SECTOR_BYTES]; SLOT_COUNT];
        let mut exhausted = record(u64::MAX, u64::MAX, b"last");
        let put = {
            let state = StoreState::mount(&scan_slots(&slots));
            state.fs_put_record(b"a", b"x").unwrap()
        };
        exhausted.objects_len = put.objects_len;
        exhausted.objects = put.objects;
        slots[0] = encode_record(&exhausted);
        let scan = scan_slots(&slots);
        assert_eq!(scan.valid_slots, 1);
        let state = StoreState::mount(&scan);
        assert!(state.writable());
        assert_eq!(state.boot_record(), None);
        assert_eq!(state.boot_record_with_identity(7), None);
        assert_eq!(state.note_record(b"next"), None);
        assert_eq!(
            state.fs_put_record(b"b", b"y"),
            Err(FsError::SequenceExhausted)
        );
        assert_eq!(
            state.fs_delete_record(b"a"),
            Err(FsError::SequenceExhausted)
        );
        // Boot counter alone exhausted: boot append
        // refuses, note/fs appends still advance seq.
        slots[0] = encode_record(&record(9, u64::MAX, b"last"));
        let state = StoreState::mount(&scan_slots(&slots));
        assert_eq!(state.boot_record(), None);
        assert_eq!(state.note_record(b"next").unwrap().seq, 10);
        assert_eq!(state.fs_put_record(b"a", b"x").unwrap().seq, 10);
        // One below the ceiling still appends exactly.
        slots[0] = encode_record(&record(u64::MAX - 1, u64::MAX - 1, b""));
        let state = StoreState::mount(&scan_slots(&slots));
        let boot = state.boot_record().unwrap();
        assert_eq!((boot.seq, boot.boot_count), (u64::MAX, u64::MAX));
    }

    #[test]
    fn fs01_capacity_name_data_and_recovery_refusals() {
        let (_, mut state) = mounted_with_objects();
        assert_eq!(state.fs_put_record(b"", b"x"), Err(FsError::InvalidName));
        assert_eq!(
            state.fs_put_record(b".hidden", b"x"),
            Err(FsError::InvalidName)
        );
        assert_eq!(state.fs_put_record(b"a/b", b"x"), Err(FsError::InvalidName));
        assert_eq!(
            state.fs_put_record(b"Upper", b"x"),
            Err(FsError::InvalidName)
        );
        assert_eq!(
            state.fs_put_record(&[b'a'; OBJECT_NAME_MAX_BYTES + 1], b"x"),
            Err(FsError::InvalidName)
        );
        assert_eq!(
            state.fs_put_record(b"big", &[0u8; OBJECT_DATA_MAX_BYTES + 1]),
            Err(FsError::InvalidData)
        );
        assert_eq!(state.fs_delete_record(b"missing"), Err(FsError::NotFound));
        // Binary data is legal at the model/API layer.
        let binary = state
            .fs_put_record(b"bin", &[0, 1, 2, 255])
            .expect("binary");
        assert_eq!(binary.object_get(b"bin"), Some([0, 1, 2, 255].as_slice()));
        // Count capacity: 8 objects fit, the 9th is Full,
        // replacing an existing one still works.
        let mut full = StoreState::mount(&scan_slots(&[[0u8; SECTOR_BYTES]; SLOT_COUNT]));
        let boot = full.boot_record_with_identity(7).unwrap();
        full.commit_append(boot);
        for index in 0..MAX_OBJECTS {
            let name = [b'o', b'0' + index as u8];
            let record = full.fs_put_record(&name, b"v").expect("fill");
            full.commit_append(record);
        }
        assert_eq!(full.fs_put_record(b"o9", b"v"), Err(FsError::Full));
        assert!(full.fs_put_record(b"o0", b"w").is_ok());
        // Region capacity: two 192-byte objects plus names
        // exceed 404 packed bytes; the second is Full and
        // nothing was appended (state unchanged).
        let mut region_full = StoreState::mount(&scan_slots(&[[0u8; SECTOR_BYTES]; SLOT_COUNT]));
        let boot = region_full.boot_record_with_identity(7).unwrap();
        region_full.commit_append(boot);
        let first = region_full
            .fs_put_record(b"aaaaaaaaaaaaaaaa", &[b'x'; OBJECT_DATA_MAX_BYTES])
            .expect("first big");
        region_full.commit_append(first);
        let before = region_full.record;
        assert_eq!(
            region_full.fs_put_record(b"bbbbbbbbbbbbbbbb", &[b'y'; OBJECT_DATA_MAX_BYTES]),
            Err(FsError::Full)
        );
        assert_eq!(region_full.record, before);
        // Recovery mounts refuse fs mutation classed and
        // never mint identity (FIX-02 preserved): corrupt,
        // unsupported, read-only (incl. REC-01 degradation).
        let mut corrupt = [[0u8; SECTOR_BYTES]; SLOT_COUNT];
        corrupt[0] = encode_record(&state.record);
        corrupt[0][40] ^= 0xff;
        let recovery = StoreState::mount(&scan_slots(&corrupt));
        assert_eq!(recovery.mount_state, MountState::Corrupt);
        assert_eq!(recovery.fs_put_record(b"a", b"x"), Err(FsError::ReadOnly));
        assert_eq!(recovery.fs_delete_record(b"a"), Err(FsError::ReadOnly));
        assert_eq!(recovery.boot_record_with_identity(7).unwrap().node_id, 0);
        state.note_io_failure();
        assert_eq!(state.mount_state, MountState::ReadOnly);
        assert_eq!(state.fs_put_record(b"a", b"x"), Err(FsError::ReadOnly));
        // Reads still serve last-good objects read-only.
        assert_eq!(state.record.object_get(b"alpha"), Some(b"one".as_slice()));
    }

    #[test]
    fn sto01_format_eligibility_and_absent_state() {
        // Absent: degraded, nothing writable, no format,
        // no identity minted.
        let absent = StoreState::absent();
        assert_eq!(absent.mount_state, MountState::Absent);
        assert_eq!(absent.mount_state.as_str(), "absent");
        assert!(!absent.writable());
        assert!(!absent.has_node_id());
        assert_eq!(absent.format_record(7), None);
        assert_eq!(absent.note_record(b"x"), None);
        // Writable mounts refuse format: identity is
        // never reset under a healthy/degraded/fresh disk.
        let fresh = StoreState::mount(&scan_slots(&[[0u8; SECTOR_BYTES]; SLOT_COUNT]));
        assert_eq!(fresh.mount_state, MountState::Fresh);
        assert_eq!(fresh.format_record(7), None);
        let mut healthy = fresh;
        let boot = healthy.boot_record_with_identity(7).unwrap();
        healthy.commit_append(boot);
        assert_eq!(healthy.format_record(9), None);
        // Corrupt mount: format record restarts seq/boot
        // at 1 with a fresh nonzero identity; committing
        // it makes the mount healthy and writable again.
        let mut corrupt = [[0u8; SECTOR_BYTES]; SLOT_COUNT];
        corrupt[0] = encode_record(&healthy.record);
        corrupt[0][40] ^= 0xff;
        let mut recovery = StoreState::mount(&scan_slots(&corrupt));
        assert_eq!(recovery.mount_state, MountState::Corrupt);
        let fresh_record = recovery.format_record(11).expect("format eligible");
        assert_eq!(fresh_record.seq, 1);
        assert_eq!(fresh_record.boot_count, 1);
        assert_ne!(fresh_record.node_id, 0);
        assert_eq!(fresh_record.note_len, 0);
        assert_eq!(fresh_record.object_count(), 0);
        // The fresh record round-trips as a valid sector.
        let (class, decoded) = decode_sector(&encode_record(&fresh_record));
        assert_eq!(class, SlotClass::Valid);
        assert_eq!(decoded, Some(fresh_record));
        recovery.commit_format(fresh_record);
        assert_eq!(recovery.mount_state, MountState::Healthy);
        assert!(recovery.writable());
        assert_eq!(recovery.next_slot, 1);
        assert_eq!(recovery.corrupt_slots, 0);
        assert!(recovery.note_record(b"after-format").is_some());
        // Read-only (REC-01 degraded) is also eligible.
        let mut degraded = healthy;
        degraded.note_io_failure();
        assert_eq!(degraded.mount_state, MountState::ReadOnly);
        assert!(degraded.format_record(13).is_some());
    }

    #[test]
    fn ref05_mixed_ops_preserve_fields_and_refusals_are_transactional() {
        // REF-05 (ADR-128) behavioral state-transition
        // test: boot -> note -> fs put -> fs delete ->
        // note, committing each append and round-tripping
        // through encode/decode; identity, boot counter
        // and untouched fields survive every transition,
        // and a refused op leaves state and seq unchanged.
        let disk = RamDisk::new();
        let mut state = StoreState::mount(&scan_slots(&disk.sectors));
        let boot = state.boot_record_with_identity(0xbeef).unwrap();
        let identity = boot.node_id;
        assert_ne!(identity, 0);
        state.commit_append(boot);
        let note = state.note_record(b"keep-me").unwrap();
        assert_eq!(note.seq, 2);
        state.commit_append(note);
        let put = state.fs_put_record(b"obj", b"data").unwrap();
        assert_eq!(put.seq, 3);
        assert_eq!(put.node_id, identity);
        assert_eq!(put.boot_count, 1);
        assert_eq!(put.note_bytes(), b"keep-me");
        state.commit_append(put);
        // Refusals are transactional: no seq advance.
        assert_eq!(
            state.fs_put_record(b"BAD NAME", b"x"),
            Err(FsError::InvalidName)
        );
        assert_eq!(state.fs_delete_record(b"missing"), Err(FsError::NotFound));
        assert_eq!(state.record.seq, 3);
        let delete = state.fs_delete_record(b"obj").unwrap();
        assert_eq!(delete.seq, 4);
        assert_eq!(delete.object_count(), 0);
        assert_eq!(delete.note_bytes(), b"keep-me");
        let (class, decoded) = decode_sector(&encode_record(&delete));
        assert_eq!(class, SlotClass::Valid);
        assert_eq!(decoded, Some(delete));
        state.commit_append(delete);
        let note2 = state.note_record(b"second").unwrap();
        assert_eq!(note2.seq, 5);
        assert_eq!(note2.node_id, identity);
        assert_eq!(note2.boot_count, 1);
    }
    #[test]
    fn sto08_mount_at_bounds_slots_inside_partition() {
        let scan = scan_slots(&[[0; SECTOR_BYTES]; SLOT_COUNT]);
        let state = StoreState::mount_at(&scan, 1002, 2000, 64);
        assert_eq!(state.mount_state, MountState::Fresh);
        assert_eq!(StoreState::slot_lba(1002, 2000, 64, 0), Some(1002));
        assert_eq!(StoreState::slot_lba(1002, 2000, 64, 15), Some(1017));
        assert_eq!(StoreState::slot_lba(1002, 2000, 64, 63), Some(1065));
        assert_eq!(StoreState::slot_lba(1002, 2000, 64, 64), None);
        // Region too small for every slot: refused.
        let small = StoreState::mount_at(&scan, 1002, 1010, 64);
        assert_eq!(small.mount_state, MountState::Partitioned);
        assert!(!small.writable());
        // Legacy region is the raw-disk 0..16.
        let _legacy = StoreState::mount(&scan);
        assert_eq!(
            StoreState::slot_lba(0, SLOT_COUNT as u64, SLOT_COUNT as u32, 0),
            Some(0)
        );
        assert_eq!(
            StoreState::slot_lba(0, SLOT_COUNT as u64, SLOT_COUNT as u32, 15),
            Some(15)
        );
        // In-place remount preserves I/O counters and a
        // reset scan mounts fresh (same-boot install).
        let mut scan = scan;
        scan.reset();
        let mut state = StoreState::partitioned();
        state.writes = 19;
        state.flushes = 4;
        state.mount_at_into(&scan, 1002, 2000, 64);
        assert_eq!(state.mount_state, MountState::Fresh);
        assert_eq!(state.writes, 19);
        assert_eq!(state.flushes, 4);
        // Too-small region refuses in place too.
        state.mount_at_into(&scan, 1002, 1010, 64);
        assert_eq!(state.mount_state, MountState::Partitioned);
        assert!(!state.writable());
    }

    #[test]
    fn sto09_store_identity_provision_reuse_and_refusals() {
        const PLAN: u64 = 0x5a59_524f_5330_3031;
        // Empty store: provision.
        let empty = scan_slots(&[[0; SECTOR_BYTES]; SLOT_COUNT]);
        assert_eq!(empty.store_identity(PLAN), StoreIdentity::Provision);
        // Torn provision append (corrupt only, no valid
        // identity): provision again, never a second one.
        let mut torn = [[0u8; SECTOR_BYTES]; SLOT_COUNT];
        torn[0] = encode_record(&record(1, 1, b""));
        torn[0][40] ^= 0xff;
        let scan = scan_slots(&torn);
        assert_eq!(scan.mount_state(), MountState::Corrupt);
        assert_eq!(scan.store_identity(PLAN), StoreIdentity::Provision);
        // Matching identity: reuse verbatim.
        let mut slots = [[0u8; SECTOR_BYTES]; SLOT_COUNT];
        slots[0] = encode_record(&record(1, 1, b""));
        slots[1] = encode_record(&record(2, 2, b"n"));
        let scan = scan_slots(&slots);
        assert_eq!(scan.store_identity(PLAN), StoreIdentity::Reuse);
        assert!(!scan.identity_conflict);
        // Different identity: mismatch, fail closed.
        assert_eq!(scan.store_identity(PLAN ^ 1), StoreIdentity::Mismatch);
        assert!(!StoreIdentity::Mismatch.writable());
        // Two valid identities: duplicate, even when the
        // newest matches the plan.
        let mut other = record(3, 3, b"");
        other.node_id = PLAN ^ 1;
        slots[2] = encode_record(&other);
        let scan = scan_slots(&slots);
        assert!(scan.identity_conflict);
        assert_eq!(scan.store_identity(PLAN), StoreIdentity::Duplicate);
        assert!(!StoreIdentity::Duplicate.writable());
        // Unknown-version intact record: unsupported.
        let mut future = [[0u8; SECTOR_BYTES]; SLOT_COUNT];
        future[0] = encode_record(&record(1, 1, b""));
        future[0][8..12].copy_from_slice(&99u32.to_le_bytes());
        let crc = sector_crc(&future[0]);
        future[0][CRC_OFFSET..CRC_OFFSET + 4].copy_from_slice(&crc.to_le_bytes());
        let scan = scan_slots(&future);
        assert_eq!(scan.store_identity(PLAN), StoreIdentity::Unsupported);
    }
    #[test]
    fn sto18_capacity_derivation_and_wrap() {
        assert_eq!(slot_capacity_for_partition(18), 16);
        assert_eq!(slot_capacity_for_partition(66), 64);
        assert_eq!(slot_capacity_for_partition(131_072), MAX_SLOT_COUNT);
        assert_eq!(slot_capacity_for_partition(0), 0);
        // Append cursor wraps at the recorded capacity,
        // not the legacy 16.
        let scan = scan_slots(&[[0; SECTOR_BYTES]; SLOT_COUNT]);
        let mut state = StoreState::mount_at(&scan, 1002, 2000, 64);
        assert_eq!(state.slot_capacity, 64);
        state.next_slot = 63;
        state.commit_append(record(1, 1, b""));
        assert_eq!(state.next_slot, 0);
        // Out-of-range capacity refuses partitioned.
        let bad = StoreState::mount_at(&scan, 1002, 9000, MAX_SLOT_COUNT + 1);
        assert_eq!(bad.mount_state, MountState::Partitioned);
    }

    #[test]
    fn sto19_big_object_chain_torn_and_legacy() {
        // Fresh legacy store: boot record, then a
        // 1500-byte big object (4 chunks) at span 5.
        let mut slots = [[0u8; SECTOR_BYTES]; SLOT_COUNT];
        let scan = scan_slots(&slots);
        let mut state = StoreState::mount(&scan);
        let boot = state.boot_record_with_identity(7).unwrap();
        slots[state.next_slot] = encode_record(&boot);
        state.commit_append(boot);
        let total = 1500usize;
        let chunks = total.div_ceil(CHUNK_DATA_BYTES);
        let start = state.prepare_append(1 + chunks).expect("span fits");
        let header = state.fs_put_big_record(b"blob", total, start).unwrap();
        let descriptor = header.big_object().expect("descriptor");
        assert_eq!(descriptor.chunk_count, 4);
        assert_eq!(descriptor.generation, header.seq);
        // Chunks first, header last (the guest order).
        for index in 0..chunks {
            let len = descriptor.chunk_len(index);
            let mut data = [0u8; CHUNK_DATA_BYTES];
            for offset in 0..len {
                data[offset] = big_pattern_byte(b'b', index * CHUNK_DATA_BYTES + offset);
            }
            slots[(start + 1 + index) % SLOT_COUNT] =
                encode_chunk(descriptor.generation, index, chunks, total, &data[..len]);
        }
        slots[start] = encode_record(&header);
        assert_eq!(
            u32::from_le_bytes(slots[start][8..12].try_into().unwrap()),
            RECORD_VERSION_V9
        );
        state.commit_append_span(header, start, 1 + chunks);
        // Reboot scan: header last-good, chunks classed
        // chunk (not corrupt), cache validates exactly.
        let scan = scan_slots(&slots);
        assert_eq!(scan.chunk_slots, 4);
        assert_eq!(scan.corrupt_slots, 0);
        assert_eq!(scan.mount_state(), MountState::Healthy);
        let mut cache = BigObjectCache::new();
        for sector in &slots {
            cache.observe(sector);
        }
        let mounted = StoreState::mount(&scan);
        let descriptor = mounted.record.big_object().expect("mounted descriptor");
        assert!(cache.validates(&descriptor));
        // Small put preserves the descriptor; allocator
        // never lands on live chunks or the header.
        let mut mounted = mounted;
        for _ in 0..40 {
            let last = mounted.last_slot as usize;
            let slot = mounted.prepare_append(1).expect("append slot");
            assert!(!(start + 1..=start + chunks).contains(&slot));
            assert_ne!(slot, last);
            let next = mounted.note_record(b"n").unwrap();
            mounted.commit_append(next);
        }
        // Torn chunk: chain no longer validates, mount
        // degrades, last-good record still served.
        let mut torn = slots;
        torn[(start + 2) % SLOT_COUNT][100] ^= 0xff;
        let scan = scan_slots(&torn);
        assert_eq!(scan.corrupt_slots, 1);
        assert_eq!(scan.mount_state(), MountState::Degraded);
        let mut cache = BigObjectCache::new();
        for sector in &torn {
            cache.observe(sector);
        }
        let descriptor = StoreState::mount(&scan)
            .record
            .big_object()
            .expect("descriptor survives");
        assert!(!cache.validates(&descriptor));
        // Torn header (power loss before it landed):
        // previous last-good wins, chunks are orphans.
        let mut torn = slots;
        torn[start] = [0u8; SECTOR_BYTES];
        let scan = scan_slots(&torn);
        assert_eq!(scan.best.expect("previous").1.seq, boot.seq);
        assert!(scan.best.expect("previous").1.big_object().is_none());
        // Legacy v3 small object still decodes; delete
        // of the big object returns to v2/v3 form.
        let small = mounted.fs_put_record(b"alpha", b"one").unwrap();
        assert!(small.big_object().is_some());
        let mut state = mounted;
        state.commit_append(small);
        let deleted = state.fs_delete_record(b"blob").unwrap();
        assert!(deleted.big_object().is_none());
        assert_eq!(deleted.object_get(b"alpha"), Some(b"one".as_slice()));
        // Capacity: replacing a maximum big object on a
        // 16-slot store refuses (predecessor stays live);
        // a different big name and oversize refuse too.
        let scan = scan_slots(&[[0; SECTOR_BYTES]; SLOT_COUNT]);
        let mut state = StoreState::mount(&scan);
        let boot = state.boot_record_with_identity(7).unwrap();
        state.commit_append(boot);
        let start = state.prepare_append(1 + BIG_OBJECT_MAX_CHUNKS).unwrap();
        let header = state
            .fs_put_big_record(b"max", BIG_OBJECT_MAX_BYTES, start)
            .unwrap();
        state.commit_append_span(header, start, 1 + BIG_OBJECT_MAX_CHUNKS);
        assert_eq!(state.alloc_span(1 + BIG_OBJECT_MAX_CHUNKS), None);
        assert_eq!(state.fs_put_big_record(b"other", 10, 0), Err(FsError::Full));
        assert_eq!(
            state.fs_put_big_record(b"max", BIG_OBJECT_MAX_BYTES + 1, 0),
            Err(FsError::InvalidData)
        );
        // Pattern CRC chaining equals the whole-buffer CRC.
        let mut whole = [0u8; 1000];
        for (index, byte) in whole.iter_mut().enumerate() {
            *byte = big_pattern_byte(b'x', index);
        }
        assert_eq!(big_pattern_crc(b'x', 0, 1000), crc32_update(0, &whole));
    }
    #[test]
    fn vfs01_directories_paths_torn_and_legacy() {
        // Path contract.
        for good in [&b"/a"[..], b"/a/b/file.txt", b"/a/b/c/d"] {
            assert!(vfs_path_is_valid(good), "{good:?}");
        }
        for bad in [
            &b""[..],
            b"/",
            b"a/b",
            b"/a/",
            b"/a//b",
            b"/./a",
            b"/../a",
            b"/a/b/c/d/e",
            b"/A",
            b"/a b",
            b"/-a",
        ] {
            assert!(!vfs_path_is_valid(bad), "{bad:?}");
        }
        assert_eq!(vfs_parent(b"/a/b"), b"/a");
        assert_eq!(vfs_parent(b"/a"), b"/");
        assert_eq!(vfs_basename(b"/a/b"), b"b");

        // Legacy flat object first: it appears in root.
        let mut slots = [[0u8; SECTOR_BYTES]; SLOT_COUNT];
        let mut state = StoreState::mount(&scan_slots(&slots));
        let boot = state.boot_record_with_identity(7).unwrap();
        slots[state.next_slot] = encode_record(&boot);
        state.commit_append(boot);
        let legacy = state.fs_put_record(b"legacy", b"old").unwrap();
        slots[state.next_slot] = encode_record(&legacy);
        state.commit_append(legacy);
        assert_eq!(
            state.record.vfs_stat(b"/legacy"),
            Some(VfsStat {
                kind: VfsKind::File,
                size: 3
            })
        );

        // Nested mkdir, small + big files inside.
        for dir in [&b"/docs"[..], b"/docs/notes"] {
            let rec = state.vfs_mkdir_record(dir).unwrap();
            slots[state.next_slot] = encode_record(&rec);
            state.commit_append(rec);
        }
        assert_eq!(state.vfs_mkdir_record(b"/docs"), Err(FsError::Exists));
        assert_eq!(state.vfs_mkdir_record(b"/nope/x"), Err(FsError::NotFound));
        assert_eq!(state.vfs_mkdir_record(b"/legacy/x"), Err(FsError::NotDir));
        let rec = state
            .vfs_put_record(b"/docs/notes/todo", b"ship-it")
            .unwrap();
        slots[state.next_slot] = encode_record(&rec);
        state.commit_append(rec);
        let start = state.prepare_append(3).expect("span");
        let header = state.vfs_put_big_record(b"/docs/blob", 900, start).unwrap();
        let descriptor = header.big_object().expect("descriptor");
        for index in 0..descriptor.chunk_count {
            let len = descriptor.chunk_len(index);
            let mut data = [0u8; CHUNK_DATA_BYTES];
            for offset in 0..len {
                data[offset] = big_pattern_byte(b'b', index * CHUNK_DATA_BYTES + offset);
            }
            slots[(start + 1 + index) % SLOT_COUNT] = encode_chunk(
                descriptor.generation,
                index,
                descriptor.chunk_count,
                900,
                &data[..len],
            );
        }
        slots[start] = encode_record(&header);
        assert_eq!(
            u32::from_le_bytes(slots[start][8..12].try_into().unwrap()),
            RECORD_VERSION_V9
        );
        state.commit_append_span(header, start, 3);

        // Stat/list semantics.
        assert_eq!(state.record.vfs_stat(b"/docs/blob").unwrap().size, 900);
        assert_eq!(state.record.vfs_child_count(b"/"), 2); // docs + legacy
        assert_eq!(state.record.vfs_child_count(b"/docs"), 2); // notes + blob
        assert_eq!(
            state.record.vfs_child_at(b"/docs/notes", 0),
            Some((VfsKind::File, &b"todo"[..], 7))
        );
        assert_eq!(state.vfs_rmdir_record(b"/docs"), Err(FsError::NotEmpty));
        assert_eq!(state.fs_put_record(b"todo", b"x"), Err(FsError::Exists));

        // Rename within the directory, then reboot scan.
        let rec = state
            .vfs_rename_record(b"/docs/notes/todo", b"/docs/notes/done")
            .unwrap();
        slots[state.next_slot] = encode_record(&rec);
        state.commit_append(rec);
        let scan = scan_slots(&slots);
        assert_eq!(scan.corrupt_slots, 0);
        let mounted = StoreState::mount(&scan);
        assert_eq!(
            mounted.record.vfs_stat(b"/docs/notes/done").unwrap().size,
            7
        );
        assert_eq!(mounted.record.vfs_stat(b"/docs/notes/todo"), None);
        assert_eq!(mounted.record.vfs_stat(b"/legacy").unwrap().size, 3);
        assert!(mounted.record.big_object().is_some());

        // Torn newest (mkdir) record: ignored, last-good
        // directory table survives unchanged.
        let torn_state = mounted;
        let rec = torn_state.vfs_mkdir_record(b"/extra").unwrap();
        let mut torn = slots;
        torn[torn_state.next_slot] = encode_record(&rec);
        torn[torn_state.next_slot][200] ^= 0xff;
        let scan = scan_slots(&torn);
        assert_eq!(scan.corrupt_slots, 1);
        let mounted = StoreState::mount(&scan);
        assert_eq!(mounted.record.vfs_stat(b"/extra"), None);
        assert_eq!(
            mounted.record.vfs_stat(b"/docs/notes/done").unwrap().size,
            7
        );

        // Delete file + empty dirs drops back cleanly.
        let mut state = mounted;
        let rec = state.vfs_delete_record(b"/docs/notes/done").unwrap();
        state.commit_append(rec);
        let rec = state.vfs_rmdir_record(b"/docs/notes").unwrap();
        state.commit_append(rec);
        assert_eq!(state.record.vfs_stat(b"/docs/notes"), None);
        assert_eq!(state.record.vfs_stat(b"/docs/blob").unwrap().size, 900);
    }
    #[test]
    fn usr02_users_modes_enforcement_torn_and_legacy() {
        // Legacy twin: flat object, built-ins only,
        // legacy default owner/mode.
        let mut slots = [[0u8; SECTOR_BYTES]; SLOT_COUNT];
        let mut state = StoreState::mount(&scan_slots(&slots));
        let boot = state.boot_record_with_identity(7).unwrap();
        slots[state.next_slot] = encode_record(&boot);
        state.commit_append(boot);
        let rec = state.fs_put_record(b"legacy", b"old").unwrap();
        slots[state.next_slot] = encode_record(&rec);
        state.commit_append(rec);
        assert_eq!(state.record.user_count(), 2);
        assert_eq!(state.record.user_by_name(b"root").unwrap().uid, 0);
        assert_eq!(state.record.user_by_name(b"operator").unwrap().uid, 1);
        assert_eq!(
            state.record.path_owner_mode(b"/legacy"),
            Some((0, DEFAULT_FILE_MODE))
        );
        assert_eq!(
            state.record.path_owner_mode(b"/"),
            Some((0, DEFAULT_DIR_MODE))
        );
        assert_eq!(
            state.record.access_check(b"operator", b"/legacy", false),
            Ok(true)
        );
        assert_eq!(
            state.record.access_check(b"operator", b"/legacy", true),
            Ok(false)
        );
        assert_eq!(
            state.record.access_check(b"ghost", b"/legacy", false),
            Err(FsError::NotFound)
        );

        // Create alice + bob: homes provisioned in the
        // same append, owned by each user, v6 record.
        let (rec, uid) = state.user_create_record(b"alice", None).unwrap();
        assert_eq!(uid, 2);
        slots[state.next_slot] = encode_record(&rec);
        assert_eq!(
            u32::from_le_bytes(slots[state.next_slot][8..12].try_into().unwrap()),
            RECORD_VERSION_V9
        );
        state.commit_append(rec);
        let (rec, uid) = state.user_create_record(b"bob", None).unwrap();
        assert_eq!(uid, 3);
        slots[state.next_slot] = encode_record(&rec);
        state.commit_append(rec);
        assert_eq!(
            state.user_create_record(b"alice", None),
            Err(FsError::Exists)
        );
        assert_eq!(
            state.user_create_record(b"Bad", None),
            Err(FsError::InvalidName)
        );
        let alice = state.record.user_by_name(b"alice").unwrap();
        assert_eq!(alice.home_bytes(), b"/home/alice");
        assert_eq!(
            state.record.path_owner_mode(b"/home/alice"),
            Some((2, DEFAULT_DIR_MODE))
        );

        // Alice writes her secret (owned, 644), then
        // chmod 600: bob and operator denied, alice
        // and root allowed, traversal included.
        let rec = state
            .write_as_record(b"alice", b"/home/alice/secret", b"s3cret")
            .unwrap();
        slots[state.next_slot] = encode_record(&rec);
        state.commit_append(rec);
        assert_eq!(
            state.record.path_owner_mode(b"/home/alice/secret"),
            Some((2, DEFAULT_FILE_MODE))
        );
        let rec = state.chmod_record(b"/home/alice/secret", 0o600).unwrap();
        slots[state.next_slot] = encode_record(&rec);
        state.commit_append(rec);
        for (user, read, write) in [
            (&b"alice"[..], true, true),
            (b"bob", false, false),
            (b"operator", false, false),
            (b"root", true, true),
        ] {
            assert_eq!(
                state
                    .record
                    .access_check(user, b"/home/alice/secret", false),
                Ok(read),
                "{user:?} read"
            );
            assert_eq!(
                state.record.access_check(user, b"/home/alice/secret", true),
                Ok(write),
                "{user:?} write"
            );
        }
        assert_eq!(
            state.write_as_record(b"bob", b"/home/alice/secret", b"pwned"),
            Err(FsError::PermissionDenied)
        );
        assert_eq!(
            state.write_as_record(b"bob", b"/home/alice/new", b"pwned"),
            Err(FsError::PermissionDenied)
        );
        // Owner write succeeds and preserves owner/mode.
        let rec = state
            .write_as_record(b"alice", b"/home/alice/secret", b"rotated")
            .unwrap();
        slots[state.next_slot] = encode_record(&rec);
        state.commit_append(rec);
        assert_eq!(
            state.record.path_owner_mode(b"/home/alice/secret"),
            Some((2, 0o600))
        );
        // Chown to bob flips the decision; chown back.
        let rec = state.chown_record(b"/home/alice/secret", b"bob").unwrap();
        state.commit_append(rec);
        assert_eq!(
            state
                .record
                .access_check(b"bob", b"/home/alice/secret", false),
            Ok(true)
        );
        let rec = state.chown_record(b"/home/alice/secret", b"alice").unwrap();
        slots[state.next_slot] = encode_record(&rec);
        state.commit_append(rec);

        // Reboot: users, home, owner and mode persist.
        let scan = scan_slots(&slots);
        assert_eq!(scan.corrupt_slots, 0);
        let mut state = StoreState::mount(&scan);
        assert_eq!(state.record.user_count(), 4);
        assert_eq!(
            state.record.path_owner_mode(b"/home/alice/secret"),
            Some((2, 0o600))
        );
        assert_eq!(state.record.object_get(b"secret"), Some(&b"rotated"[..]));

        // Torn newest (disable bob): last-good serves,
        // bob still enabled there.
        let rec = state.user_disable_record(b"bob").unwrap();
        let mut torn = slots;
        torn[state.next_slot] = encode_record(&rec);
        torn[state.next_slot][200] ^= 0xff;
        let scan = scan_slots(&torn);
        assert_eq!(scan.corrupt_slots, 1);
        let mounted = StoreState::mount(&scan);
        assert!(!mounted.record.user_by_name(b"bob").unwrap().disabled);
        assert_eq!(mounted.record.user_count(), 4);

        // Disable for real: denied everything, uid and
        // home retained, built-ins refuse.
        state.commit_append(rec);
        assert!(state.record.user_by_name(b"bob").unwrap().disabled);
        assert_eq!(
            state.record.access_check(b"bob", b"/legacy", false),
            Ok(false)
        );
        assert_eq!(
            state.write_as_record(b"bob", b"/home/bob/x", b"y"),
            Err(FsError::PermissionDenied)
        );
        assert_eq!(
            state.user_disable_record(b"root"),
            Err(FsError::PermissionDenied)
        );
        assert_eq!(state.user_disable_record(b"ghost"), Err(FsError::NotFound));
        assert_eq!(
            state.chown_record(b"/legacy", b"bob"),
            Err(FsError::PermissionDenied)
        );

        // Rename/delete move and drop metadata; chmod
        // on a legacy file materialises the v6 tail.
        let rec = state
            .vfs_rename_record(b"/home/alice/secret", b"/home/alice/vault")
            .unwrap();
        state.commit_append(rec);
        assert_eq!(
            state.record.path_owner_mode(b"/home/alice/vault"),
            Some((2, 0o600))
        );
        let rec = state.vfs_delete_record(b"/home/alice/vault").unwrap();
        state.commit_append(rec);
        assert_eq!(state.record.meta_for(b"/home/alice/vault"), None);
        let rec = state.chmod_record(b"/legacy", 0o640).unwrap();
        state.commit_append(rec);
        assert_eq!(state.record.path_owner_mode(b"/legacy"), Some((0, 0o640)));
        assert_eq!(
            state.chmod_record(b"/legacy", 0o1000),
            Err(FsError::InvalidData)
        );
        assert_eq!(state.chmod_record(b"/nope", 0o644), Err(FsError::NotFound));

        // User cap: 6 total including built-ins.
        for name in [&b"carol"[..], b"dave"] {
            let (rec, _) = state.user_create_record(name, None).unwrap();
            state.commit_append(rec);
        }
        assert_eq!(state.record.user_count(), MAX_USERS);
        assert_eq!(state.user_create_record(b"erin", None), Err(FsError::Full));
        // The capped record still round-trips.
        let sector = encode_record(&state.record);
        assert_eq!(decode_sector(&sector).0, SlotClass::Valid);
    }

    #[test]
    fn usr03_caller_uid_enforcement_and_fabric_key() {
        // Fresh store, alice (2) + bob (3), alice's
        // 600 secret, bob's 600 secret, root fabric.key.
        let slots = [[0u8; SECTOR_BYTES]; SLOT_COUNT];
        let mut state = StoreState::mount(&scan_slots(&slots));
        let boot = state.boot_record_with_identity(7).unwrap();
        state.commit_append(boot);
        for name in [&b"alice"[..], b"bob"] {
            let (rec, _) = state.user_create_record(name, None).unwrap();
            state.commit_append(rec);
        }
        // Caller-uid create: owned by the caller.
        let rec = state
            .vfs_put_record_as(2, b"/home/alice/secret", b"alice-secret")
            .unwrap();
        state.commit_append(rec);
        assert_eq!(
            state.record.path_owner_mode(b"/home/alice/secret"),
            Some((2, DEFAULT_FILE_MODE))
        );
        let rec = state.chmod_record(b"/home/alice/secret", 0o600).unwrap();
        state.commit_append(rec);
        let rec = state
            .vfs_put_record_as(3, b"/home/bob/bsecret", b"bob-secret")
            .unwrap();
        state.commit_append(rec);
        let rec = state.chmod_record(b"/home/bob/bsecret", 0o600).unwrap();
        state.commit_append(rec);
        let rec = state.fs_put_record(b"fabric.key", &[7u8; 32]).unwrap();
        state.commit_append(rec);
        // Even chowned to alice with mode 644, the key
        // stays root-only.
        let rec = state.chown_record(b"/fabric.key", b"alice").unwrap();
        state.commit_append(rec);

        // Read decisions by caller uid (the syscall
        // layer's access_allowed gate).
        assert_eq!(
            state.record.access_allowed(2, b"/home/alice/secret", false),
            Some(true)
        );
        assert_eq!(
            state.record.access_allowed(3, b"/home/alice/secret", false),
            Some(false)
        );
        assert_eq!(
            state.record.access_allowed(2, b"/home/bob/bsecret", false),
            Some(false)
        );
        assert_eq!(
            state
                .record
                .access_allowed(ROOT_UID, b"/home/alice/secret", false),
            Some(true)
        );
        assert_eq!(
            state.record.access_allowed(2, b"/fabric.key", false),
            Some(false)
        );
        assert_eq!(
            state.record.access_allowed(ROOT_UID, b"/fabric.key", false),
            Some(true)
        );
        // Unknown uid fails closed, never as root.
        assert_eq!(
            state.record.access_allowed(9, b"/home/alice/secret", false),
            None
        );

        // Write/create/delete/rename/mkdir/rmdir as bob
        // in alice's home: all denied, nothing appended
        // (record seq is the proof).
        let seq = state.record.seq;
        for denied in [
            state.vfs_put_record_as(3, b"/home/alice/secret", b"pwned"),
            state.vfs_put_record_as(3, b"/home/alice/new", b"x"),
            state.vfs_delete_record_as(3, b"/home/alice/secret"),
            state.vfs_rename_record_as(3, b"/home/alice/secret", b"/home/alice/stolen"),
            state.vfs_mkdir_record_as(3, b"/home/alice/evil"),
            state.fs_put_record_as(3, b"alpha", b"x"),
            state.fs_delete_record_as(3, b"fabric.key"),
            state.vfs_put_record_as(2, b"/home/alice/fabric.key", b"x"),
            state.write_as_record(b"alice", b"/fabric.key", b"x"),
        ] {
            assert_eq!(denied, Err(FsError::PermissionDenied));
        }
        assert_eq!(state.record.seq, seq);
        // Alice mkdir/rename/delete in her own home and
        // root everywhere still work; new dir is hers.
        let rec = state.vfs_mkdir_record_as(2, b"/home/alice/docs").unwrap();
        state.commit_append(rec);
        assert_eq!(
            state.record.path_owner_mode(b"/home/alice/docs"),
            Some((2, DEFAULT_DIR_MODE))
        );
        assert_eq!(
            state.vfs_rmdir_record_as(3, b"/home/alice/docs"),
            Err(FsError::PermissionDenied)
        );
        let rec = state
            .vfs_rename_record_as(2, b"/home/alice/secret", b"/home/alice/vault")
            .unwrap();
        state.commit_append(rec);
        assert_eq!(
            state.record.path_owner_mode(b"/home/alice/vault"),
            Some((2, 0o600))
        );
        let rec = state
            .vfs_delete_record_as(ROOT_UID, b"/home/alice/vault")
            .unwrap();
        state.commit_append(rec);
        // Disabled caller is denied even its own file.
        let rec = state.user_disable_record(b"bob").unwrap();
        state.commit_append(rec);
        assert_eq!(
            state.record.access_allowed(3, b"/home/bob/bsecret", false),
            Some(false)
        );
        assert_eq!(
            state.vfs_put_record_as(3, b"/home/bob/bsecret", b"x"),
            Err(FsError::PermissionDenied)
        );
    }

    #[test]
    fn usr04_password_auth_torn_and_legacy() {
        // FIPS 180-4 vectors: "abc" and the empty string.
        assert_eq!(
            sha256(b"abc"),
            [
                0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae,
                0x22, 0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61,
                0xf2, 0x00, 0x15, 0xad
            ]
        );
        assert_eq!(sha256(b"")[0], 0xe3);
        assert_eq!(sha256(&[b'a'; 64])[0], 0xff);
        let mut slots = [[0u8; SECTOR_BYTES]; SLOT_COUNT];
        let mut state = StoreState::mount(&scan_slots(&slots));
        let boot = state.boot_record_with_identity(9).unwrap();
        slots[state.next_slot] = encode_record(&boot);
        state.commit_append(boot);
        let (rec, _) = state.user_create_record(b"alice", None).unwrap();
        slots[state.next_slot] = encode_record(&rec);
        state.commit_append(rec);
        // Legacy v6 user: no digest, must-set, never pass.
        assert_eq!(
            state.record.authenticate(b"alice", b"whatever1"),
            AuthOutcome::MustSet
        );
        assert_eq!(
            state.record.authenticate(b"ghost", b"whatever1"),
            AuthOutcome::Missing
        );
        let salt = [7u8; PASSWD_SALT_BYTES];
        assert_eq!(
            state.set_password_record(b"alice", b"no", salt),
            Err(FsError::InvalidData)
        );
        let rec = state
            .set_password_record(b"alice", b"correct-horse", salt)
            .unwrap();
        slots[state.next_slot] = encode_record(&rec);
        assert_eq!(
            u32::from_le_bytes(slots[state.next_slot][8..12].try_into().unwrap()),
            RECORD_VERSION_V9
        );
        // Plaintext is nowhere in the sector.
        assert!(!slots[state.next_slot]
            .windows(13)
            .any(|window| window == b"correct-horse"));
        state.commit_append(rec);
        assert_eq!(
            state.record.authenticate(b"alice", b"correct-horse"),
            AuthOutcome::Ok(2)
        );
        assert_eq!(
            state.record.authenticate(b"alice", b"wrong-horse"),
            AuthOutcome::Denied
        );
        // Reboot: digest persists, other mutations keep it.
        let rec = state.fs_put_record(b"note1", b"hi").unwrap();
        slots[state.next_slot] = encode_record(&rec);
        state.commit_append(rec);
        let mounted = StoreState::mount(&scan_slots(&slots));
        assert_eq!(
            mounted.record.authenticate(b"alice", b"correct-horse"),
            AuthOutcome::Ok(2)
        );
        // Torn newest set-password: last-good digest wins.
        let rec = mounted
            .set_password_record(b"alice", b"rotated-pass", [9u8; PASSWD_SALT_BYTES])
            .unwrap();
        let mut torn = slots;
        torn[mounted.next_slot] = encode_record(&rec);
        torn[mounted.next_slot][300] ^= 0xff;
        let recovered = StoreState::mount(&scan_slots(&torn));
        assert_eq!(
            recovered.record.authenticate(b"alice", b"correct-horse"),
            AuthOutcome::Ok(2)
        );
        assert_eq!(
            recovered.record.authenticate(b"alice", b"rotated-pass"),
            AuthOutcome::Denied
        );
    }

    #[test]
    fn svc02_units_v8_legacy_cycle_torn_and_capacity() {
        let mut slots = [[0u8; SECTOR_BYTES]; SLOT_COUNT];
        let mut state = StoreState::mount(&scan_slots(&slots));
        let boot = state.boot_record_with_identity(11).unwrap();
        slots[state.next_slot] = encode_record(&boot);
        state.commit_append(boot);
        for name in [&b"alice"[..], b"bob"] {
            let (rec, _) = state.user_create_record(name, None).unwrap();
            slots[state.next_slot] = encode_record(&rec);
            state.commit_append(rec);
        }
        // Legacy v6 record: zero units, never an error.
        assert_eq!(state.record.unit_count(), 0);
        // Refusals append nothing (seq is the proof):
        // bad name/image/policy/restarts, unknown and
        // self dependency, unknown owner.
        let seq = state.record.seq;
        for refused in [
            state.unit_define_record(b"Bad", 2, 8, 0, 0, None),
            state.unit_define_record(b"toolongname13", 2, 8, 0, 0, None),
            state.unit_define_record(b"base", 2, 3, 0, 0, None),
            state.unit_define_record(b"base", 2, 8, 2, 0, None),
            state.unit_define_record(b"base", 2, 8, 0, 4, None),
            state.unit_define_record(b"base", 9, 8, 0, 0, None),
            state.unit_define_record(b"base", 2, 8, 0, 0, Some(b"ghost")),
            state.unit_define_record(b"base", 2, 8, 0, 0, Some(b"base")),
        ] {
            assert!(refused.is_err());
        }
        assert_eq!(state.record.seq, seq);
        // Define base (ok, never) with no password set:
        // the record upgrades to v8 with an empty
        // password table before the unit table.
        let rec = state
            .unit_define_record(b"base", 2, 8, UNIT_POLICY_NEVER, 0, None)
            .unwrap();
        slots[state.next_slot] = encode_record(&rec);
        assert_eq!(
            u32::from_le_bytes(slots[state.next_slot][8..12].try_into().unwrap()),
            RECORD_VERSION_V9
        );
        state.commit_append(rec);
        assert_eq!(state.record.passwd_count(), 0);
        let (index, base) = state.record.unit_by_name(b"base").unwrap();
        assert_eq!(index, 0);
        assert_eq!(
            (base.owner_uid, base.image, base.autostart, base.last_exit),
            (2, 8, false, UNIT_NEVER_RAN)
        );
        // Duplicate name is Exists; app depends on base.
        assert_eq!(
            state.unit_define_record(b"base", 2, 8, 0, 0, None),
            Err(FsError::Exists)
        );
        let rec = state
            .unit_define_record(b"app", 2, 9, UNIT_POLICY_ON_FAILURE, 2, Some(b"base"))
            .unwrap();
        slots[state.next_slot] = encode_record(&rec);
        state.commit_append(rec);
        assert_eq!(state.record.unit_by_name(b"app").unwrap().1.depends_mask, 1);
        // Cycle proof: hand-built masks 0->1, 1->0 and
        // a self-mask are rejected by the walk the
        // record validator and define path share.
        assert!(!unit_masks_acyclic(&[0b10, 0b01, 0, 0], 2));
        assert!(!unit_masks_acyclic(&[0b01, 0, 0, 0], 1));
        assert!(!unit_masks_acyclic(&[0b100, 0, 0, 0], 2));
        assert!(unit_masks_acyclic(&[0, 0b01, 0b10, 0], 3));
        // Autostart + last-exit persist across reboot,
        // and a password set afterwards keeps units.
        let rec = state.unit_set_autostart_record(b"base", true).unwrap();
        slots[state.next_slot] = encode_record(&rec);
        state.commit_append(rec);
        let rec = state.unit_record_exit_record(b"app", 270).unwrap();
        slots[state.next_slot] = encode_record(&rec);
        state.commit_append(rec);
        assert_eq!(
            state.unit_record_exit_record(b"app", 512),
            Err(FsError::InvalidData)
        );
        assert_eq!(
            state.unit_set_autostart_record(b"ghost", true),
            Err(FsError::NotFound)
        );
        let rec = state
            .set_password_record(b"alice", b"correct-horse", [3u8; PASSWD_SALT_BYTES])
            .unwrap();
        slots[state.next_slot] = encode_record(&rec);
        assert_eq!(
            u32::from_le_bytes(slots[state.next_slot][8..12].try_into().unwrap()),
            RECORD_VERSION_V9
        );
        state.commit_append(rec);
        // Other mutations preserve the unit table.
        let rec = state.fs_put_record(b"note1", b"hi").unwrap();
        slots[state.next_slot] = encode_record(&rec);
        state.commit_append(rec);
        let mounted = StoreState::mount(&scan_slots(&slots));
        assert_eq!(mounted.record.unit_count(), 2);
        assert!(mounted.record.unit_by_name(b"base").unwrap().1.autostart);
        assert_eq!(
            mounted.record.unit_by_name(b"app").unwrap().1.last_exit,
            270
        );
        assert_eq!(
            mounted.record.authenticate(b"alice", b"correct-horse"),
            AuthOutcome::Ok(2)
        );
        // Torn newest unit mutation: last-good units win.
        let rec = mounted.unit_record_exit_record(b"app", 7).unwrap();
        let mut torn = slots;
        torn[mounted.next_slot] = encode_record(&rec);
        torn[mounted.next_slot][320] ^= 0xff;
        let recovered = StoreState::mount(&scan_slots(&torn));
        assert_eq!(
            recovered.record.unit_by_name(b"app").unwrap().1.last_exit,
            270
        );
        // A hand-corrupted dependency cycle with a
        // repaired CRC is still not a valid record.
        let mut cyclic = encode_record(&mounted.record);
        let unit_at = OBJECTS_OFFSET + mounted.record.unit_table_offset().unwrap();
        // app (second entry) mask already 0b01; set
        // base's mask to depend on app: 0->1, 1->0.
        cyclic[unit_at + 2 + 6] = 0b10;
        let crc = sector_crc(&cyclic);
        cyclic[CRC_OFFSET..CRC_OFFSET + 4].copy_from_slice(&crc.to_le_bytes());
        assert_eq!(decode_sector(&cyclic).0, SlotClass::Corrupt);
        // Capacity: two more units fill the table, the
        // fifth is Full and appends nothing.
        let mut state = mounted;
        for name in [&b"crash"[..], b"once1"] {
            let rec = state.unit_define_record(name, 3, 2, 1, 3, None).unwrap();
            state.commit_append(rec);
        }
        assert_eq!(state.record.unit_count(), MAX_UNITS);
        let seq = state.record.seq;
        assert_eq!(
            state.unit_define_record(b"fifth", 3, 2, 1, 3, None),
            Err(FsError::Full)
        );
        assert_eq!(state.record.seq, seq);
        // Disabled owner cannot receive a new unit.
        let rec = state.user_disable_record(b"bob").unwrap();
        state.commit_append(rec);
        assert_eq!(state.record.unit_count(), MAX_UNITS);
    }

    #[test]
    fn log01_ring_wrap_sanitize_torn_and_legacy() {
        // Legacy v2 record decodes with zero entries.
        let legacy = record(1, 1, b"hello-zyros");
        assert_eq!(legacy.log_count(), 0);
        assert_eq!(decode_sector(&encode_record(&legacy)).1, Some(legacy));
        // Fresh boot append carries the boot event.
        let mut slots = [[0u8; SECTOR_BYTES]; SLOT_COUNT];
        let mut state = StoreState::mount(&scan_slots(&slots));
        let boot = state.boot_record_with_identity(0x1234).unwrap();
        slots[state.next_slot] = encode_record(&boot);
        state.commit_append(boot);
        assert_eq!(state.record.log_count(), 1);
        let first = state.record.log_at(0).unwrap();
        assert_eq!(
            (first.seq, first.boot, first.level, first.source),
            (1, 1, LOG_LEVEL_INFO, LOG_SRC_BOOT)
        );
        assert_eq!(first.msg_bytes(), b"boot");
        // Sanitized append: case folded, spaces and
        // escapes folded to `_`, truncated to bound.
        let rec = state
            .log_append_record(
                LOG_LEVEL_WARN,
                LOG_SRC_LOGIN,
                b"Login FAIL alice\x1b[31m extra-long-tail",
            )
            .unwrap();
        slots[state.next_slot] = encode_record(&rec);
        state.commit_append(rec);
        let entry = state.record.log_at(1).unwrap();
        assert_eq!(entry.msg_bytes(), b"login_fail_alice__31");
        // Invalid level/source/empty refuse, append nothing.
        let seq = state.record.seq;
        assert_eq!(
            state.log_append_record(9, LOG_SRC_LOGIN, b"x"),
            Err(FsError::InvalidData)
        );
        assert_eq!(
            state.log_append_record(LOG_LEVEL_INFO, 9, b"x"),
            Err(FsError::InvalidData)
        );
        assert_eq!(
            state.log_append_record(LOG_LEVEL_INFO, LOG_SRC_LOGIN, b""),
            Err(FsError::InvalidData)
        );
        assert_eq!(state.record.seq, seq);
        // Wrap: fill past capacity, oldest drops,
        // sequences stay strictly increasing.
        for index in 0..MAX_LOG_ENTRIES {
            let mut msg = *b"event-0";
            msg[6] = b'0' + index as u8;
            let rec = state
                .log_append_record(LOG_LEVEL_INFO, LOG_SRC_SERVICE, &msg)
                .unwrap();
            slots[state.next_slot] = encode_record(&rec);
            state.commit_append(rec);
        }
        assert_eq!(state.record.log_count(), MAX_LOG_ENTRIES);
        assert_eq!(state.record.log_at(0).unwrap().msg_bytes(), b"event-0");
        let last = state.record.log_at(MAX_LOG_ENTRIES - 1).unwrap();
        assert_eq!(last.seq, 2 + MAX_LOG_ENTRIES as u32);
        // Reboot: ring persists, boot event appends
        // with the new boot counter in the same record.
        let mut mounted = StoreState::mount(&scan_slots(&slots));
        assert_eq!(mounted.record.log_count(), MAX_LOG_ENTRIES);
        let boot = mounted.boot_record().unwrap();
        assert_eq!(boot.boot_count, 2);
        slots[mounted.next_slot] = encode_record(&boot);
        mounted.commit_append(boot);
        let newest = mounted.record.log_at(MAX_LOG_ENTRIES - 1).unwrap();
        assert_eq!((newest.boot, newest.msg_bytes()), (2, b"boot".as_slice()));
        // Other mutations preserve the ring verbatim.
        let rec = mounted.fs_put_record(b"note1", b"hi").unwrap();
        slots[mounted.next_slot] = encode_record(&rec);
        mounted.commit_append(rec);
        assert_eq!(mounted.record.log_count(), MAX_LOG_ENTRIES);
        assert_eq!(mounted.record.log_at(MAX_LOG_ENTRIES - 1).unwrap(), newest);
        // Torn newest append: last-good ring wins.
        let rec = mounted
            .log_append_record(LOG_LEVEL_ERROR, LOG_SRC_PERM, b"deny_bob")
            .unwrap();
        let mut torn = slots;
        torn[mounted.next_slot] = encode_record(&rec);
        torn[mounted.next_slot][400] ^= 0xff;
        let recovered = StoreState::mount(&scan_slots(&torn));
        assert_eq!(recovered.record.log_count(), MAX_LOG_ENTRIES);
        assert_eq!(
            recovered.record.log_at(MAX_LOG_ENTRIES - 1).unwrap(),
            newest
        );
        // A forged entry with a repaired CRC but an
        // unsanitized byte is still not a valid record.
        let mut forged = encode_record(&mounted.record);
        let log_at = OBJECTS_OFFSET + mounted.record.log_table_offset().unwrap();
        forged[log_at + 2 + 9] = 0x1b;
        let crc = sector_crc(&forged);
        forged[CRC_OFFSET..CRC_OFFSET + 4].copy_from_slice(&crc.to_le_bytes());
        assert_eq!(decode_sector(&forged).0, SlotClass::Corrupt);
    }
    #[test]
    fn usr05_groups_membership_group_bits_torn_and_legacy() {
        // Legacy form: built-in/personal groups are
        // synthesized from the user table, no v10
        // table is materialized by user creation.
        let mut slots = [[0u8; SECTOR_BYTES]; SLOT_COUNT];
        let mut state = StoreState::mount(&scan_slots(&slots));
        let boot = state.boot_record_with_identity(13).unwrap();
        slots[state.next_slot] = encode_record(&boot);
        state.commit_append(boot);
        for name in [&b"alice"[..], b"bob", b"carol"] {
            let (rec, _) = state.user_create_record(name, None).unwrap();
            slots[state.next_slot] = encode_record(&rec);
            state.commit_append(rec);
        }
        assert!(!state.record.has_group_table());
        assert_eq!(state.record.group_count(), 5);
        assert_eq!(state.record.user_primary_gid(2), Some(2));
        assert!(state.record.user_is_member(2, 2));
        assert!(!state.record.user_is_member(3, 2));
        // Alice creates a file: default group is her
        // primary (alice gid 2), mode 644.
        let rec = state
            .write_as_record(b"alice", b"/home/alice/team-note", b"shared")
            .unwrap();
        slots[state.next_slot] = encode_record(&rec);
        state.commit_append(rec);
        assert_eq!(
            state.record.path_owner_group_mode(b"/home/alice/team-note"),
            Some((2, 2, DEFAULT_FILE_MODE))
        );
        // Group bits alone decide for a member:
        // chmod 640 denies bob (other) before he is
        // a member, allows him as additional member,
        // and owner precedence still denies alice
        // write at 440 despite group write absent.
        let rec = state.chmod_record(b"/home/alice/team-note", 0o640).unwrap();
        slots[state.next_slot] = encode_record(&rec);
        state.commit_append(rec);
        assert_eq!(
            state
                .record
                .access_check(b"bob", b"/home/alice/team-note", false),
            Ok(false)
        );
        let (rec, team_gid) = state.group_create_record(b"team").unwrap();
        assert_eq!(team_gid, 5);
        slots[state.next_slot] = encode_record(&rec);
        assert_eq!(
            u32::from_le_bytes(slots[state.next_slot][8..12].try_into().unwrap()),
            RECORD_VERSION_V10
        );
        state.commit_append(rec);
        assert!(state.record.has_group_table());
        // Refusals append nothing.
        let seq = state.record.seq;
        assert_eq!(state.group_create_record(b"team"), Err(FsError::Exists));
        assert_eq!(state.group_create_record(b"Bad"), Err(FsError::InvalidName));
        assert_eq!(
            state.group_add_record(b"ghost", b"team"),
            Err(FsError::NotFound)
        );
        assert_eq!(
            state.group_add_record(b"bob", b"ghost"),
            Err(FsError::NotFound)
        );
        assert_eq!(
            state.group_add_record(b"root", b"team"),
            Err(FsError::PermissionDenied)
        );
        assert_eq!(
            state.group_remove_record(b"alice", b"alice"),
            Err(FsError::PermissionDenied)
        );
        assert_eq!(state.record.seq, seq);
        // chgrp to team + add bob: bob reads via
        // group bits, carol (other) does not, and
        // group write follows chmod 660.
        let rec = state
            .chgrp_record(b"/home/alice/team-note", b"team")
            .unwrap();
        slots[state.next_slot] = encode_record(&rec);
        state.commit_append(rec);
        assert_eq!(
            state.record.path_owner_group_mode(b"/home/alice/team-note"),
            Some((2, team_gid, 0o640))
        );
        let rec = state.group_add_record(b"bob", b"team").unwrap();
        slots[state.next_slot] = encode_record(&rec);
        state.commit_append(rec);
        assert_eq!(
            state
                .record
                .access_check(b"bob", b"/home/alice/team-note", false),
            Ok(true)
        );
        assert_eq!(
            state
                .record
                .access_check(b"bob", b"/home/alice/team-note", true),
            Ok(false)
        );
        assert_eq!(
            state
                .record
                .access_check(b"carol", b"/home/alice/team-note", false),
            Ok(false)
        );
        let rec = state.chmod_record(b"/home/alice/team-note", 0o660).unwrap();
        slots[state.next_slot] = encode_record(&rec);
        state.commit_append(rec);
        assert_eq!(
            state
                .record
                .access_check(b"bob", b"/home/alice/team-note", true),
            Ok(true)
        );
        // Primary change: bob's new files default to
        // team; removing his additional membership
        // is refused while team is primary.
        let rec = state.group_primary_record(b"bob", b"team").unwrap();
        slots[state.next_slot] = encode_record(&rec);
        state.commit_append(rec);
        assert_eq!(state.record.user_primary_gid(3), Some(team_gid));
        assert_eq!(
            state.group_remove_record(b"bob", b"team"),
            Err(FsError::PermissionDenied)
        );
        let rec = state
            .write_as_record(b"bob", b"/home/bob/bnote", b"bob-data")
            .unwrap();
        slots[state.next_slot] = encode_record(&rec);
        state.commit_append(rec);
        assert_eq!(
            state.record.path_owner_group_mode(b"/home/bob/bnote"),
            Some((3, team_gid, DEFAULT_FILE_MODE))
        );
        // Ancestor group execute: alice home 710 with
        // group team lets bob traverse to the note;
        // 700 denies traversal despite file group rw.
        let rec = state.chgrp_record(b"/home/alice", b"team").unwrap();
        slots[state.next_slot] = encode_record(&rec);
        state.commit_append(rec);
        let rec = state.chmod_record(b"/home/alice", 0o710).unwrap();
        slots[state.next_slot] = encode_record(&rec);
        state.commit_append(rec);
        assert_eq!(
            state
                .record
                .access_check(b"bob", b"/home/alice/team-note", false),
            Ok(true)
        );
        let rec = state.chmod_record(b"/home/alice", 0o700).unwrap();
        slots[state.next_slot] = encode_record(&rec);
        state.commit_append(rec);
        assert_eq!(
            state
                .record
                .access_check(b"bob", b"/home/alice/team-note", false),
            Ok(false)
        );
        let rec = state.chmod_record(b"/home/alice", 0o755).unwrap();
        slots[state.next_slot] = encode_record(&rec);
        state.commit_append(rec);
        // Reboot: groups, membership, primary and
        // gid/mode persist.
        let mounted = StoreState::mount(&scan_slots(&slots));
        assert_eq!(mounted.record.group_count(), 6);
        assert!(mounted.record.user_is_member(3, team_gid));
        assert_eq!(mounted.record.user_primary_gid(3), Some(team_gid));
        assert_eq!(
            mounted
                .record
                .path_owner_group_mode(b"/home/alice/team-note"),
            Some((2, team_gid, 0o660))
        );
        // Torn newest membership edit: last-good
        // membership serves (carol not yet added).
        let rec = mounted.group_add_record(b"carol", b"team").unwrap();
        let mut torn = slots;
        torn[mounted.next_slot] = encode_record(&rec);
        torn[mounted.next_slot][260] ^= 0xff;
        let recovered = StoreState::mount(&scan_slots(&torn));
        assert!(!recovered.record.user_is_member(4, team_gid));
        assert!(recovered.record.user_is_member(3, team_gid));
        // Forged primary mask with repaired CRC
        // (two primaries for alice) is corrupt.
        let mut forged = encode_record(&mounted.record);
        let group_at = OBJECTS_OFFSET + mounted.record.group_table_offset().unwrap();
        // Team is the last entry; walk to it and set
        // alice's primary bit there too.
        let mut cursor = group_at + 2;
        for _ in 0..mounted.record.group_count() - 1 {
            cursor += 5 + usize::from(forged[cursor + 4]);
        }
        forged[cursor + 2] |= 1 << 2;
        forged[cursor + 3] |= 1 << 2;
        let crc = sector_crc(&forged);
        forged[CRC_OFFSET..CRC_OFFSET + 4].copy_from_slice(&crc.to_le_bytes());
        assert_eq!(decode_sector(&forged).0, SlotClass::Corrupt);
        // Group cap: two more shared groups fill the
        // table (5 personal/builtin + team + 2 = 8).
        let mut state = mounted;
        for name in [&b"ops"[..], b"dev"] {
            let (rec, _) = state.group_create_record(name).unwrap();
            state.commit_append(rec);
        }
        assert_eq!(state.record.group_count(), MAX_GROUPS);
        assert_eq!(state.group_create_record(b"extra"), Err(FsError::Full));
        let sector = encode_record(&state.record);
        assert_eq!(decode_sector(&sector).0, SlotClass::Valid);
    }
}
