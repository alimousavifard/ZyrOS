// SPDX-License-Identifier: MIT OR Apache-2.0
//! Q35 opt-in, firmware-configured i8042 with US translated set 1.
//! No controller commands, IRQ routing, raw key logs or allocation.
const STATUS: u16 = 0x64;
const DATA: u16 = 0x60;
const READY: u8 = 1;
const AUX: u8 = 0x20;
const FAULT: u8 = 0xc0; // parity or timeout
pub(crate) const SCAN_BUDGET: usize = 32;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Event {
    Pending,
    Byte(u8),
    Cancel,
}

#[derive(Default)]
pub(crate) struct Keyboard {
    pub(crate) armed: bool,
    shifts: u8,
    modifiers: u8,
    caps: bool,
    caps_down: bool,
    extended: bool,
    pause: u8,
    discard: bool,
    pub(crate) bytes: u64,
}

impl Keyboard {
    /// Discard firmware/type-ahead data until an empty controller is
    /// observed. A missing or permanently full controller never arms.
    pub(crate) fn arm(&mut self, mut read: impl FnMut(u16) -> u8) -> bool {
        for _ in 0..SCAN_BUDGET {
            let status = read(STATUS);
            if status == 0xff {
                return false;
            }
            if status & READY == 0 {
                self.armed = true;
                return true;
            }
            read(DATA);
        }
        false
    }

    /// Share the raw scan budget across the entire dispatcher pass, even
    /// when an input stream contains nothing but breaks or auxiliary data.
    pub(crate) fn poll(&mut self, budget: &mut usize, mut read: impl FnMut(u16) -> u8) -> Event {
        if !self.armed {
            return Event::Pending;
        }
        while *budget > 0 {
            *budget -= 1;
            let status = read(STATUS);
            if status == 0xff {
                *self = Self {
                    bytes: self.bytes,
                    ..Self::default()
                };
                return Event::Cancel;
            }
            if status & READY == 0 {
                return Event::Pending;
            }
            let scan = read(DATA);
            if status & AUX != 0 {
                continue;
            }
            if status & FAULT != 0 || matches!(scan, 0x00 | 0xff) {
                self.shifts = 0;
                self.modifiers = 0;
                self.caps_down = false;
                self.extended = false;
                self.pause = 0;
                self.discard = true;
                continue;
            }
            let event = self.decode(scan);
            if let Event::Byte(_) = event {
                self.bytes += 1;
            }
            if event != Event::Pending {
                return event;
            }
        }
        Event::Pending
    }

    fn decode(&mut self, scan: u8) -> Event {
        if self.pause != 0 {
            self.pause -= 1;
            return Event::Pending;
        }
        if scan == 0xe1 {
            self.extended = false;
            self.pause = 5;
            return Event::Pending;
        }
        if scan == 0xe0 {
            self.extended = true;
            return Event::Pending;
        }
        let extended = core::mem::take(&mut self.extended);
        let code = scan & 0x7f;
        let down = scan < 0x80;
        let shift = match code {
            0x2a => 1,
            0x36 => 2,
            _ => 0,
        };
        if !extended && shift != 0 {
            if down {
                self.shifts |= shift;
            } else {
                self.shifts &= !shift;
            }
            return Event::Pending;
        }
        if matches!(code, 0x1d | 0x38) {
            let bit = (if code == 0x1d { 1 } else { 2 }) << (2 * u8::from(extended));
            if down {
                self.modifiers |= bit;
                self.discard = true;
            } else {
                self.modifiers &= !bit;
            }
            return Event::Pending;
        }
        if !extended && code == 0x3a {
            if down && !self.caps_down {
                self.caps = !self.caps;
            }
            self.caps_down = down;
            return Event::Pending;
        }
        if !down {
            return Event::Pending;
        }
        if self.modifiers != 0 {
            self.discard = true;
        }
        if code == 0x1c {
            return if core::mem::take(&mut self.discard) {
                Event::Cancel
            } else {
                Event::Byte(b'\r')
            };
        }
        if !extended && code == 1 {
            self.discard = false;
            return Event::Cancel;
        }
        if self.discard {
            return Event::Pending;
        }
        // Do not turn an unrecognized chord or damaged line into a
        // shorter valid operator command. Require an explicit boundary.
        if extended && code != 0x35 {
            self.discard = true;
            return Event::Pending;
        }
        let shifted = self.shifts != 0;
        let byte = match code {
            0x0e => 8,
            0x39 => b' ',
            0x35 if extended => b'/',
            0x02..=0x0d => {
                let row = if shifted {
                    b"!@#$%^&*()_+"
                } else {
                    b"1234567890-="
                };
                row[(code - 2) as usize]
            }
            0x10..=0x1b | 0x1e..=0x29 | 0x2b..=0x35 => {
                let (start, plain, upper): (u8, &[u8], &[u8]) = match code {
                    0x10..=0x1b => (0x10, b"qwertyuiop[]", b"QWERTYUIOP{}"),
                    0x1e..=0x29 => (0x1e, b"asdfghjkl;'\x60", b"ASDFGHJKL:\"~"),
                    _ => (0x2b, b"\\zxcvbnm,./", b"|ZXCVBNM<>?"),
                };
                let i = (code - start) as usize;
                if shifted ^ (self.caps && plain[i].is_ascii_lowercase()) {
                    upper[i]
                } else {
                    plain[i]
                }
            }
            _ => {
                self.discard = true;
                return Event::Pending;
            }
        };
        Event::Byte(byte)
    }
}

#[cfg(test)]
mod tests {
    use super::{Event::*, *};

    fn ready() -> Keyboard {
        let mut keyboard = Keyboard::default();
        assert!(keyboard.arm(|port| {
            assert_eq!(port, STATUS);
            0
        }));
        keyboard
    }

    fn step(k: &mut Keyboard, status: u8, data: u8) -> Event {
        let mut budget = 1;
        k.poll(&mut budget, |port| match port {
            STATUS => status,
            DATA => data,
            _ => panic!("unexpected port"),
        })
    }

    fn scan(k: &mut Keyboard, codes: &[u8]) -> Vec<Event> {
        codes
            .iter()
            .map(|&b| step(k, READY, b))
            .filter(|e| *e != Pending)
            .collect()
    }

    #[test]
    fn requires_emptied_controller_and_bounds_every_pass() {
        let mut k = Keyboard::default();
        assert!(!k.arm(|p| {
            assert_eq!(p, STATUS);
            0xff
        }));
        assert_eq!(step(&mut k, READY, 0x1c), Pending);
        let mut calls = 0;
        assert!(!k.arm(|_| {
            calls += 1;
            1
        }));
        assert_eq!(calls, 2 * SCAN_BUDGET);
        let mut stale = [READY, 0x1c, 0].into_iter();
        assert!(k.arm(|_| stale.next().unwrap()));
        let mut remaining = SCAN_BUDGET;
        assert_eq!(
            k.poll(&mut remaining, |p| if p == STATUS { READY } else { 0x9e }),
            Pending
        );
        assert_eq!(remaining, 0);
        assert_eq!(
            k.poll(&mut remaining, |_| panic!("budget exhausted")),
            Pending
        );
        assert_eq!(k.bytes, 0);
    }

    #[test]
    fn release_dual_shift_caps_repeat_and_punctuation() {
        let mut k = ready();
        assert_eq!(
            scan(
                &mut k,
                &[0x2a, 0x36, 0xaa, 0x1e, 0x9e, 0x02, 0xb6, 0x1e, 0x39]
            ),
            [Byte(b'A'), Byte(b'!'), Byte(b'a'), Byte(b' ')]
        );
        assert_eq!(
            scan(
                &mut k,
                &[0x3a, 0x3a, 0xba, 0x1e, 0x0c, 0x2a, 0x1e, 0x0c, 0xaa, 0x0e, 0x1c]
            ),
            [
                Byte(b'A'),
                Byte(b'-'),
                Byte(b'a'),
                Byte(b'_'),
                Byte(8),
                Byte(13)
            ]
        );
        assert_eq!(k.bytes, 10);
    }

    #[test]
    fn prefixes_survive_poll_boundaries_and_mouse_bytes() {
        let mut k = ready();
        assert_eq!(step(&mut k, READY, 0xe0), Pending);
        assert_eq!(step(&mut k, READY | AUX, 0x1c), Pending);
        assert_eq!(
            scan(
                &mut k,
                &[0x35, 0xe0, 0xb5, 0xe1, 0x1d, 0x45, 0xe1, 0x9d, 0xc5, 0xe0, 0x1c]
            ),
            [Byte(b'/'), Byte(13)]
        );
        assert_eq!(
            scan(&mut k, &[0xe0, 0x48, 0x1c, 0x1e, 1]),
            [Cancel, Byte(b'a'), Cancel]
        );
    }

    #[test]
    fn errors_and_unsupported_chords_do_not_submit_partial_commands() {
        let mut k = ready();
        for fault in [0x40, 0x80] {
            assert_eq!(step(&mut k, READY | fault, 0x1c), Pending);
            assert_eq!(scan(&mut k, &[0x1e, 0x1c, 0x1e]), [Cancel, Byte(b'a')]);
        }
        assert_eq!(
            scan(&mut k, &[0x1d, 0x1c, 0x1e, 0x9d, 0x1c, 0x1e]),
            [Cancel, Cancel, Byte(b'a')]
        );
        assert_eq!(step(&mut k, 0xff, 0x1c), Cancel);
        assert!(!k.armed);
        assert_eq!(step(&mut k, READY, 0x1c), Pending);
    }
}
