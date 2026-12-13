// SPDX-License-Identifier: MIT OR Apache-2.0
//! Read-only x86-64 CPU feature and topology discovery.
//!
//! This module executes CPUID only. It does not enable APIC/x2APIC, write
//! control registers or MSRs, map MMIO, enable interrupts, or start APs.
//! The captured topology is descriptive and is not an SMP startup protocol.

use core::arch::x86_64::{__cpuid, __cpuid_count};

const MAX_TOPOLOGY_LEVELS: usize = 8;
const LEAF_TOPOLOGY_V2: u32 = 0x1f;
const LEAF_TOPOLOGY: u32 = 0x0b;

/// Origin of the logical-processor topology information.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TopologySource {
    Leaf1f,
    Leaf0b,
    LegacyLeaf1,
    Unavailable,
}

impl TopologySource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Leaf1f => "CPUID.1F",
            Self::Leaf0b => "CPUID.0B",
            Self::LegacyLeaf1 => "CPUID.1",
            Self::Unavailable => "unavailable",
        }
    }
}

/// Read-only processor topology as reported by CPUID.
///
/// The IDs are hardware topology identifiers, not ZyrOS scheduler IDs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CpuTopology {
    apic_id: u32,
    package_id: u32,
    core_id: u32,
    thread_id: u32,
    logical_processors_at_topology_level: u16,
    logical_processors_per_core: u16,
    source: TopologySource,
}

impl CpuTopology {
    pub const fn apic_id(self) -> u32 {
        self.apic_id
    }

    pub const fn package_id(self) -> u32 {
        self.package_id
    }

    pub const fn core_id(self) -> u32 {
        self.core_id
    }

    pub const fn thread_id(self) -> u32 {
        self.thread_id
    }

    pub const fn logical_processors_at_topology_level(self) -> u16 {
        self.logical_processors_at_topology_level
    }

    pub const fn logical_processors_per_core(self) -> u16 {
        self.logical_processors_per_core
    }

    pub const fn source(self) -> TopologySource {
        self.source
    }
}

/// CPU capabilities relevant to upcoming interrupt, memory, and scheduling work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CpuFeatures {
    apic: bool,
    x2apic: bool,
    pcid: bool,
    invpcid: bool,
    tsc: bool,
    tsc_deadline: bool,
    invariant_tsc: bool,
    nx: bool,
    one_gib_pages: bool,
    rdtscp: bool,
    long_mode: bool,
    fsgsbase: bool,
    smep: bool,
    smap: bool,
    la57: bool,
    rdrand: bool,
    rdseed: bool,
    sse2: bool,
    pat: bool,
}

impl CpuFeatures {
    pub const fn apic(self) -> bool {
        self.apic
    }
    pub const fn x2apic(self) -> bool {
        self.x2apic
    }
    pub const fn pcid(self) -> bool {
        self.pcid
    }
    pub const fn invpcid(self) -> bool {
        self.invpcid
    }
    pub const fn tsc(self) -> bool {
        self.tsc
    }
    pub const fn tsc_deadline(self) -> bool {
        self.tsc_deadline
    }
    pub const fn invariant_tsc(self) -> bool {
        self.invariant_tsc
    }
    pub const fn nx(self) -> bool {
        self.nx
    }
    pub const fn one_gib_pages(self) -> bool {
        self.one_gib_pages
    }
    pub const fn rdtscp(self) -> bool {
        self.rdtscp
    }
    pub const fn long_mode(self) -> bool {
        self.long_mode
    }
    pub const fn fsgsbase(self) -> bool {
        self.fsgsbase
    }
    pub const fn smep(self) -> bool {
        self.smep
    }
    pub const fn smap(self) -> bool {
        self.smap
    }
    pub const fn la57(self) -> bool {
        self.la57
    }
    pub const fn rdrand(self) -> bool {
        self.rdrand
    }
    pub const fn rdseed(self) -> bool {
        self.rdseed
    }
    pub const fn sse2(self) -> bool {
        self.sse2
    }
    /// Processor supports the Page Attribute Table MSR (IA32_PAT).
    pub const fn pat(self) -> bool {
        self.pat
    }
}

/// Immutable CPU identity, topology, and feature snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CpuInfo {
    vendor: [u8; 12],
    max_basic_leaf: u32,
    max_extended_leaf: u32,
    family: u16,
    model: u16,
    stepping: u8,
    physical_address_bits: u8,
    linear_address_bits: u8,
    topology: CpuTopology,
    features: CpuFeatures,
}

impl CpuInfo {
    /// Capture the current logical processor's CPUID information.
    ///
    /// This is a read-only operation and is safe during early boot.
    pub fn detect() -> Self {
        CpuidSnapshot::capture().decode()
    }

    pub const fn vendor_bytes(self) -> [u8; 12] {
        self.vendor
    }

    pub const fn max_basic_leaf(self) -> u32 {
        self.max_basic_leaf
    }

    pub const fn max_extended_leaf(self) -> u32 {
        self.max_extended_leaf
    }

    pub const fn family(self) -> u16 {
        self.family
    }

    pub const fn model(self) -> u16 {
        self.model
    }

    pub const fn stepping(self) -> u8 {
        self.stepping
    }

    pub const fn physical_address_bits(self) -> u8 {
        self.physical_address_bits
    }

    pub const fn linear_address_bits(self) -> u8 {
        self.linear_address_bits
    }

    pub const fn topology(self) -> CpuTopology {
        self.topology
    }

    pub const fn features(self) -> CpuFeatures {
        self.features
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CpuidRegisters {
    eax: u32,
    ebx: u32,
    ecx: u32,
    edx: u32,
}

impl CpuidRegisters {
    const ZERO: Self = Self {
        eax: 0,
        ebx: 0,
        ecx: 0,
        edx: 0,
    };

    fn read(leaf: u32, subleaf: u32) -> Self {
        let result = __cpuid_count(leaf, subleaf);
        Self {
            eax: result.eax,
            ebx: result.ebx,
            ecx: result.ecx,
            edx: result.edx,
        }
    }
}

#[derive(Clone, Copy)]
struct TopologyRegisters {
    entries: [CpuidRegisters; MAX_TOPOLOGY_LEVELS],
    count: usize,
}

impl TopologyRegisters {
    const EMPTY: Self = Self {
        entries: [CpuidRegisters::ZERO; MAX_TOPOLOGY_LEVELS],
        count: 0,
    };

    fn capture(leaf: u32, maximum_basic_leaf: u32) -> Self {
        if maximum_basic_leaf < leaf {
            return Self::EMPTY;
        }

        let mut result = Self::EMPTY;
        let mut subleaf = 0usize;
        while subleaf < MAX_TOPOLOGY_LEVELS {
            let registers = CpuidRegisters::read(leaf, subleaf as u32);
            let logical_count = registers.ebx & 0xffff;
            let level_type = (registers.ecx >> 8) & 0xff;

            if logical_count == 0 || level_type == 0 {
                break;
            }

            result.entries[subleaf] = registers;
            result.count += 1;
            subleaf += 1;
        }

        result
    }
}

#[derive(Clone, Copy)]
struct CpuidSnapshot {
    vendor: [u8; 12],
    maximum_basic_leaf: u32,
    maximum_extended_leaf: u32,
    leaf1: CpuidRegisters,
    leaf4: CpuidRegisters,
    leaf7: CpuidRegisters,
    extended_leaf1: CpuidRegisters,
    extended_leaf7: CpuidRegisters,
    extended_leaf8: CpuidRegisters,
    topology_1f: TopologyRegisters,
    topology_0b: TopologyRegisters,
}

impl CpuidSnapshot {
    fn capture() -> Self {
        let root = __cpuid(0);
        let extended_root = __cpuid(0x8000_0000);

        let maximum_basic_leaf = root.eax;
        let maximum_extended_leaf = extended_root.eax;

        let vendor = vendor_bytes(root.ebx, root.edx, root.ecx);

        let leaf1 = if maximum_basic_leaf >= 1 {
            CpuidRegisters::read(1, 0)
        } else {
            CpuidRegisters::ZERO
        };
        let leaf4 = if maximum_basic_leaf >= 4 {
            CpuidRegisters::read(4, 0)
        } else {
            CpuidRegisters::ZERO
        };
        let leaf7 = if maximum_basic_leaf >= 7 {
            CpuidRegisters::read(7, 0)
        } else {
            CpuidRegisters::ZERO
        };

        let extended_leaf1 = if maximum_extended_leaf >= 0x8000_0001 {
            CpuidRegisters::read(0x8000_0001, 0)
        } else {
            CpuidRegisters::ZERO
        };
        let extended_leaf7 = if maximum_extended_leaf >= 0x8000_0007 {
            CpuidRegisters::read(0x8000_0007, 0)
        } else {
            CpuidRegisters::ZERO
        };
        let extended_leaf8 = if maximum_extended_leaf >= 0x8000_0008 {
            CpuidRegisters::read(0x8000_0008, 0)
        } else {
            CpuidRegisters::ZERO
        };

        let topology_1f = TopologyRegisters::capture(LEAF_TOPOLOGY_V2, maximum_basic_leaf);
        let topology_0b = TopologyRegisters::capture(LEAF_TOPOLOGY, maximum_basic_leaf);

        Self {
            vendor,
            maximum_basic_leaf,
            maximum_extended_leaf,
            leaf1,
            leaf4,
            leaf7,
            extended_leaf1,
            extended_leaf7,
            extended_leaf8,
            topology_1f,
            topology_0b,
        }
    }

    fn decode(self) -> CpuInfo {
        let signature = self.leaf1.eax;
        let base_family = ((signature >> 8) & 0x0f) as u16;
        let extended_family = ((signature >> 20) & 0xff) as u16;
        let base_model = ((signature >> 4) & 0x0f) as u16;
        let extended_model = ((signature >> 16) & 0x0f) as u16;

        let family = if base_family == 0x0f {
            base_family + extended_family
        } else {
            base_family
        };
        let model = if base_family == 0x06 || base_family == 0x0f {
            (extended_model << 4) | base_model
        } else {
            base_model
        };
        let stepping = (signature & 0x0f) as u8;

        let topology = decode_topology(
            self.topology_1f,
            TopologySource::Leaf1f,
            self.topology_0b,
            self.leaf1,
            self.leaf4,
        );

        let physical_address_bits = if self.maximum_extended_leaf >= 0x8000_0008 {
            (self.extended_leaf8.eax & 0xff) as u8
        } else {
            36
        };
        let linear_address_bits = if self.maximum_extended_leaf >= 0x8000_0008 {
            ((self.extended_leaf8.eax >> 8) & 0xff) as u8
        } else {
            48
        };

        let apic = self.leaf1.edx & (1 << 9) != 0;
        let x2apic = apic && (self.leaf1.ecx & (1 << 21) != 0);

        let features = CpuFeatures {
            apic,
            x2apic,
            pcid: self.leaf1.ecx & (1 << 17) != 0,
            invpcid: self.maximum_basic_leaf >= 7 && self.leaf7.ebx & (1 << 10) != 0,
            tsc: self.leaf1.edx & (1 << 4) != 0,
            tsc_deadline: self.leaf1.ecx & (1 << 24) != 0,
            invariant_tsc: self.maximum_extended_leaf >= 0x8000_0007
                && self.extended_leaf7.edx & (1 << 8) != 0,
            nx: self.extended_leaf1.edx & (1 << 20) != 0,
            one_gib_pages: self.extended_leaf1.edx & (1 << 26) != 0,
            rdtscp: self.extended_leaf1.edx & (1 << 27) != 0,
            long_mode: self.extended_leaf1.edx & (1 << 29) != 0,
            fsgsbase: self.leaf7.ebx & (1 << 0) != 0,
            smep: self.leaf7.ebx & (1 << 7) != 0,
            smap: self.leaf7.ebx & (1 << 20) != 0,
            la57: self.leaf7.ecx & (1 << 16) != 0,
            rdrand: self.leaf1.ecx & (1 << 30) != 0,
            rdseed: self.leaf7.ebx & (1 << 18) != 0,
            sse2: self.leaf1.edx & (1 << 26) != 0,
            pat: self.leaf1.edx & (1 << 16) != 0,
        };

        CpuInfo {
            vendor: self.vendor,
            max_basic_leaf: self.maximum_basic_leaf,
            max_extended_leaf: self.maximum_extended_leaf,
            family,
            model,
            stepping,
            physical_address_bits,
            linear_address_bits,
            topology,
            features,
        }
    }
}

fn vendor_bytes(ebx: u32, edx: u32, ecx: u32) -> [u8; 12] {
    let mut vendor = [0u8; 12];
    vendor[0..4].copy_from_slice(&ebx.to_le_bytes());
    vendor[4..8].copy_from_slice(&edx.to_le_bytes());
    vendor[8..12].copy_from_slice(&ecx.to_le_bytes());
    vendor
}

fn low_mask(width: u8) -> u32 {
    match width {
        0 => 0,
        1..=31 => (1u32 << width) - 1,
        _ => u32::MAX,
    }
}

fn shift_for_count(count: u32) -> u8 {
    if count <= 1 {
        0
    } else {
        (32 - (count - 1).leading_zeros()) as u8
    }
}

fn decode_topology(
    topology_1f: TopologyRegisters,
    topology_1f_source: TopologySource,
    topology_0b: TopologyRegisters,
    leaf1: CpuidRegisters,
    leaf4: CpuidRegisters,
) -> CpuTopology {
    if let Some(topology) = decode_topology_leaf(topology_1f, topology_1f_source) {
        return topology;
    }
    if let Some(topology) = decode_topology_leaf(topology_0b, TopologySource::Leaf0b) {
        return topology;
    }
    decode_legacy_topology(leaf1, leaf4)
}

fn decode_topology_leaf(
    registers: TopologyRegisters,
    source: TopologySource,
) -> Option<CpuTopology> {
    if registers.count == 0 {
        return None;
    }

    let apic_id = registers.entries[0].edx;
    let mut smt_shift = 0u8;
    let mut core_shift = 0u8;
    let mut highest_shift = 0u8;
    let mut smt_logical_count = 0u32;
    let mut highest_logical_count = 0u32;

    for entry in registers.entries.iter().take(registers.count) {
        let level_type = ((entry.ecx >> 8) & 0xff) as u8;
        let shift = (entry.eax & 0x1f) as u8;
        let logical_count = entry.ebx & 0xffff;

        if shift >= highest_shift {
            highest_shift = shift;
            highest_logical_count = logical_count;
        }

        match level_type {
            1 => {
                smt_shift = shift;
                smt_logical_count = logical_count;
            }
            2 => {
                core_shift = shift;
            }
            _ => {}
        }
    }

    if highest_logical_count == 0 {
        return None;
    }
    if smt_logical_count == 0 {
        smt_logical_count = 1;
    }
    if core_shift == 0 {
        core_shift = smt_shift;
    }
    if core_shift < smt_shift || highest_shift < core_shift {
        return None;
    }

    let core_width = core_shift.saturating_sub(smt_shift);

    Some(CpuTopology {
        apic_id,
        package_id: apic_id >> highest_shift,
        core_id: (apic_id >> smt_shift) & low_mask(core_width),
        thread_id: apic_id & low_mask(smt_shift),
        logical_processors_at_topology_level: highest_logical_count.min(u16::MAX as u32) as u16,
        logical_processors_per_core: smt_logical_count.min(u16::MAX as u32) as u16,
        source,
    })
}

fn decode_legacy_topology(leaf1: CpuidRegisters, leaf4: CpuidRegisters) -> CpuTopology {
    if leaf1.eax == 0 && leaf1.ebx == 0 && leaf1.ecx == 0 && leaf1.edx == 0 {
        return CpuTopology {
            apic_id: 0,
            package_id: 0,
            core_id: 0,
            thread_id: 0,
            logical_processors_at_topology_level: 1,
            logical_processors_per_core: 1,
            source: TopologySource::Unavailable,
        };
    }

    let apic_id = (leaf1.ebx >> 24) & 0xff;
    let logical_count = ((leaf1.ebx >> 16) & 0xff).max(1);
    let core_count = if leaf4.eax == 0 {
        1
    } else {
        ((leaf4.eax >> 26) & 0x3f) + 1
    };
    let logical_per_core = (logical_count / core_count.max(1)).max(1);
    let smt_shift = shift_for_count(logical_per_core);
    let core_width = shift_for_count(core_count.max(1));
    let core_shift = smt_shift.saturating_add(core_width).min(31);
    let package_shift = shift_for_count(logical_count).max(core_shift);

    CpuTopology {
        apic_id,
        package_id: apic_id >> package_shift,
        core_id: (apic_id >> smt_shift) & low_mask(core_width),
        thread_id: apic_id & low_mask(smt_shift),
        logical_processors_at_topology_level: logical_count.min(u16::MAX as u32) as u16,
        logical_processors_per_core: logical_per_core.min(u16::MAX as u32) as u16,
        source: TopologySource::LegacyLeaf1,
    }
}

/// Deterministic decoder tests. No hardware state is modified.
pub fn test_contract() -> bool {
    let mut snapshot = CpuidSnapshot {
        vendor: *b"GenuineIntel",
        maximum_basic_leaf: 0x1f,
        maximum_extended_leaf: 0x8000_0008,
        leaf1: CpuidRegisters {
            eax: (5 << 0) | (0x0a << 4) | (0x06 << 8) | (0x03 << 16),
            ebx: 0,
            ecx: (1 << 17) | (1 << 21) | (1 << 24) | (1 << 30),
            edx: (1 << 4) | (1 << 9) | (1 << 16) | (1 << 26),
        },
        leaf4: CpuidRegisters::ZERO,
        leaf7: CpuidRegisters {
            eax: 0,
            ebx: (1 << 0) | (1 << 7) | (1 << 10) | (1 << 18) | (1 << 20),
            ecx: 1 << 16,
            edx: 0,
        },
        extended_leaf1: CpuidRegisters {
            eax: 0,
            ebx: 0,
            ecx: 0,
            edx: (1 << 20) | (1 << 26) | (1 << 27) | (1 << 29),
        },
        extended_leaf7: CpuidRegisters {
            eax: 0,
            ebx: 0,
            ecx: 0,
            edx: 1 << 8,
        },
        extended_leaf8: CpuidRegisters {
            eax: 52 | (57 << 8),
            ebx: 0,
            ecx: 0,
            edx: 0,
        },
        topology_1f: TopologyRegisters {
            entries: [
                CpuidRegisters {
                    eax: 1,
                    ebx: 2,
                    ecx: 1 << 8,
                    edx: 45,
                },
                CpuidRegisters {
                    eax: 4,
                    ebx: 16,
                    ecx: (2 << 8) | 1,
                    edx: 45,
                },
                CpuidRegisters {
                    eax: 5,
                    ebx: 32,
                    ecx: (5 << 8) | 2,
                    edx: 45,
                },
                CpuidRegisters::ZERO,
                CpuidRegisters::ZERO,
                CpuidRegisters::ZERO,
                CpuidRegisters::ZERO,
                CpuidRegisters::ZERO,
            ],
            count: 3,
        },
        topology_0b: TopologyRegisters::EMPTY,
    };

    let decoded = snapshot.decode();
    if decoded.vendor_bytes() != *b"GenuineIntel"
        || decoded.family() != 6
        || decoded.model() != 0x3a
        || decoded.stepping() != 5
        || decoded.physical_address_bits() != 52
        || decoded.linear_address_bits() != 57
    {
        return false;
    }

    let features = decoded.features();
    if !features.apic()
        || !features.x2apic()
        || !features.pcid()
        || !features.invpcid()
        || !features.tsc()
        || !features.tsc_deadline()
        || !features.invariant_tsc()
        || !features.nx()
        || !features.one_gib_pages()
        || !features.rdtscp()
        || !features.long_mode()
        || !features.fsgsbase()
        || !features.smep()
        || !features.smap()
        || !features.la57()
        || !features.rdrand()
        || !features.rdseed()
        || !features.sse2()
        || !features.pat()
    {
        return false;
    }

    let topology = decoded.topology();
    if topology.source() != TopologySource::Leaf1f
        || topology.apic_id() != 45
        || topology.package_id() != 1
        || topology.core_id() != 6
        || topology.thread_id() != 1
        || topology.logical_processors_at_topology_level() != 32
        || topology.logical_processors_per_core() != 2
    {
        return false;
    }

    // CPUID.0B is preferred when leaf 0x1F is absent or returns no levels.
    snapshot.topology_0b = snapshot.topology_1f;
    snapshot.topology_1f = TopologyRegisters::EMPTY;
    let leaf_0b = snapshot.decode().topology();
    if leaf_0b.source() != TopologySource::Leaf0b
        || leaf_0b.apic_id() != 45
        || leaf_0b.package_id() != 1
        || leaf_0b.core_id() != 6
        || leaf_0b.thread_id() != 1
        || leaf_0b.logical_processors_at_topology_level() != 32
        || leaf_0b.logical_processors_per_core() != 2
    {
        return false;
    }

    // The legacy fallback uses CPUID.1's initial APIC ID and logical count,
    // plus CPUID.4's cores-per-package field.
    snapshot.maximum_basic_leaf = 4;
    snapshot.leaf1 = CpuidRegisters {
        eax: 0x0000_06a5,
        ebx: (0x2a << 24) | (8 << 16),
        ecx: 0,
        edx: 1 << 9,
    };
    snapshot.leaf4 = CpuidRegisters {
        eax: 3 << 26,
        ebx: 0,
        ecx: 0,
        edx: 0,
    };
    snapshot.topology_1f = TopologyRegisters::EMPTY;
    snapshot.topology_0b = TopologyRegisters::EMPTY;

    let legacy = snapshot.decode().topology();
    if legacy.source() != TopologySource::LegacyLeaf1
        || legacy.apic_id() != 0x2a
        || legacy.logical_processors_at_topology_level() != 8
        || legacy.logical_processors_per_core() != 2
        || legacy.thread_id() != 0
        || legacy.core_id() != 1
        || legacy.package_id() != 5
    {
        return false;
    }

    // x2APIC must never be reported without the architectural APIC feature.
    snapshot.leaf1.ecx = 1 << 21;
    snapshot.leaf1.edx = 0;
    snapshot.topology_1f = TopologyRegisters::EMPTY;
    snapshot.topology_0b = TopologyRegisters::EMPTY;
    !snapshot.decode().features().x2apic()
}
