// SPDX-License-Identifier: MIT OR Apache-2.0
//! WP06. Isolated software entries for the spurious and timer vectors.

#[cfg(feature = "qemu-buddy-page-table-test")]
compile_error!("IRQ entry requires an isolated image without Buddy/APIC tests");

#[cfg(any(test, feature = "qemu-irq-timer-test"))]
#[path = "irq/accounting.rs"]
mod accounting;
#[cfg(not(test))]
mod live;
#[cfg(not(test))]
pub(crate) use live::run;

const TIMER: u64 = 0x40;
const SPURIOUS: u64 = 0xff;
const IF: u64 = 1 << 9;
const DF: u64 = 1 << 10;
const CF: u64 = 1;

#[derive(Debug, PartialEq, Eq)]
enum Vector {
    Exception,
    LegacyPic,
    Timer,
    Local,
    External,
    Reschedule,
    Spurious,
    Reserved,
    Invalid,
}

// Match the full slot so a corrupt high byte cannot alias a legal vector.
fn classify(vector: u64) -> Vector {
    match vector {
        0..=31 => Vector::Exception,
        0x20..=0x2f => Vector::LegacyPic,
        TIMER => Vector::Timer,
        0x41..=0x4f => Vector::Local,
        0x50..=0xdf => Vector::External,
        0xf0 => Vector::Reschedule,
        SPURIOUS => Vector::Spurious,
        0x30..=0x3f | 0xe0..=0xef | 0xf1..=0xfe => Vector::Reserved,
        _ => Vector::Invalid,
    }
}

// The aligned interrupted RSP is immediately above the five CPU words.
// There is no synthetic exception error code in this entry path.
#[repr(C)]
#[derive(Clone, Copy)]
struct Frame {
    // r15..r8, rbp, rdi, rsi, rdx, rcx, rbx, rax
    gpr: [u64; 15],
    vector: u64,
    rip: u64,
    cs: u64,
    flags: u64,
    rsp: u64,
    ss: u64,
}

const _: () = assert!(core::mem::size_of::<Frame>() == 168);
const _: () = assert!(core::mem::offset_of!(Frame, vector) == 120);

impl Frame {
    fn accepts_probe(
        &self,
        resume: u64,
        cs: u64,
        ss: u64,
        expected_rsp: u64,
        expected_vector: u64,
    ) -> bool {
        self.vector == expected_vector
            && matches!(classify(self.vector), Vector::Spurious | Vector::Timer)
            && self.rip == resume
            && self.cs == cs
            && cs != 0
            && cs & 7 == 0
            && self.ss == ss
            && ss & 7 == 0
            && self.flags & (IF | DF | CF) == DF | CF
            && self.rsp == expected_rsp
            && self.rsp & 15 == 0
            && self
                .gpr
                .iter()
                .enumerate()
                .all(|(i, &v)| v == (i as u64).wrapping_sub(15))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const GOOD: Frame = Frame {
        gpr: [
            u64::MAX - 14,
            u64::MAX - 13,
            u64::MAX - 12,
            u64::MAX - 11,
            u64::MAX - 10,
            u64::MAX - 9,
            u64::MAX - 8,
            u64::MAX - 7,
            u64::MAX - 6,
            u64::MAX - 5,
            u64::MAX - 4,
            u64::MAX - 3,
            u64::MAX - 2,
            u64::MAX - 1,
            u64::MAX,
        ],
        vector: 255,
        rip: 0x1234,
        cs: 8,
        flags: DF | CF | 2,
        rsp: 0x8000,
        ss: 16,
    };
    fn accepts(frame: Frame) -> bool {
        frame.accepts_probe(0x1234, 8, 16, 0x8000, SPURIOUS)
    }

    #[test]
    fn vector_partition_and_no_truncation() {
        use Vector::*;
        for (range, kind) in [
            (0..=31, Exception),
            (32..=47, LegacyPic),
            (48..=63, Reserved),
            (64..=64, Timer),
            (65..=79, Local),
            (80..=223, External),
            (224..=239, Reserved),
            (240..=240, Reschedule),
            (241..=254, Reserved),
            (255..=255, Spurious),
        ] {
            for vector in range {
                assert_eq!(classify(vector), kind);
                assert_eq!(accepts(Frame { vector, ..GOOD }), vector == 255);
                let frame = Frame { vector, ..GOOD };
                assert_eq!(
                    frame.accepts_probe(0x1234, 8, 16, 0x8000, TIMER),
                    vector == 64
                );
                assert_eq!(
                    frame.accepts_probe(0x1234, 8, 16, 0x8000, vector),
                    matches!(vector, 64 | 255)
                );
            }
        }
        for vector in [256, 0x140, 511, u64::MAX] {
            assert_eq!(classify(vector), Invalid);
            assert!(!accepts(Frame { vector, ..GOOD }));
        }
    }
    #[test]
    fn reject_corrupt_registers_and_return_state() {
        assert!(accepts(GOOD));
        for i in 0..15 {
            let mut frame = GOOD;
            frame.gpr[i] ^= 1 << 40;
            assert!(!accepts(frame));
        }
        for bit in [IF, DF, CF] {
            assert!(!accepts(Frame {
                flags: GOOD.flags ^ bit,
                ..GOOD
            }));
        }
        for frame in [
            Frame {
                rip: 0x1235,
                ..GOOD
            },
            Frame {
                rsp: 0x8010,
                ..GOOD
            },
            Frame { cs: 16, ..GOOD },
            Frame { ss: 8, ..GOOD },
        ] {
            assert!(!accepts(frame));
        }
        assert!(!Frame { cs: 11, ..GOOD }.accepts_probe(0x1234, 11, 16, 0x8000, SPURIOUS));
    }
}
