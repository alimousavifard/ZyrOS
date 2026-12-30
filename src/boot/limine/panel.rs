// SPDX-License-Identifier: MIT OR Apache-2.0
//! One early-boot status panel. No allocator, font file or runtime mapping.

const WIDTH: u64 = 480;
const HEIGHT: u64 = 144;
const INK: u32 = 0x101b30;
const WHITE: u32 = 0xf0f6ff;
const MINT: u32 = 0x48e2bf;
const AMBER: u32 = 0xffbf69;

// The first 41 bytes of the Limine descriptor, common to revisions 0..2.
// No EDID, mode list, or trailing pointer is consumed.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Mode {
    pub(crate) address: u64,
    width: u64,
    height: u64,
    pitch: u64,
    bpp: u16,
    model: u8,
    masks: [u8; 6],
    _unused: [core::mem::MaybeUninit<u8>; 7],
}

const _: () = assert!(core::mem::size_of::<Mode>() == 48);

pub(crate) struct Panel {
    origin: usize,
    stride: usize,
    swap: bool,
}

impl Mode {
    pub(crate) fn validate(self, frame_range: impl FnOnce(u64, u64) -> bool) -> Option<Panel> {
        if !(WIDTH..=8192).contains(&self.width)
            || !(HEIGHT..=8192).contains(&self.height)
            || self.bpp != 32
            || self.model != 1
            || self.address & 3 != 0
            || self.pitch & 3 != 0
            || !(self.width * 4..=65536).contains(&self.pitch)
        {
            return None;
        }
        let swap = match self.masks {
            [8, 16, 8, 8, 8, 0] => false,
            [8, 0, 8, 8, 8, 16] => true,
            _ => return None,
        };
        let bytes = self.pitch * self.height;
        self.address.checked_add(bytes)?;
        if !frame_range(self.address, bytes) {
            return None;
        }
        let stride = self.pitch / 4;
        Some(Panel {
            origin: (((self.height - HEIGHT) / 2) * stride + (self.width - WIDTH) / 2) as usize,
            stride: stride as usize,
            swap,
        })
    }
}

// Each byte encodes a five-pixel row, most significant visible bit first.
fn glyph(ch: u8) -> [u8; 7] {
    match ch {
        b'A' => [14, 17, 17, 31, 17, 17, 17],
        b'B' => [30, 17, 17, 30, 17, 17, 30],
        b'C' => [15, 16, 16, 16, 16, 16, 15],
        b'D' => [30, 17, 17, 17, 17, 17, 30],
        b'E' => [31, 16, 16, 30, 16, 16, 31],
        b'I' => [31, 4, 4, 4, 4, 4, 31],
        b'K' => [17, 18, 20, 24, 20, 18, 17],
        b'L' => [16, 16, 16, 16, 16, 16, 31],
        b'M' => [17, 27, 21, 21, 17, 17, 17],
        b'N' => [17, 25, 25, 21, 19, 19, 17],
        b'O' => [14, 17, 17, 17, 17, 17, 14],
        b'P' => [30, 17, 17, 30, 16, 16, 16],
        b'R' => [30, 17, 17, 30, 20, 18, 17],
        b'S' => [15, 16, 16, 14, 1, 1, 30],
        b'T' => [31, 4, 4, 4, 4, 4, 4],
        b'U' => [17, 17, 17, 17, 17, 17, 14],
        b'V' => [17, 17, 17, 17, 17, 10, 4],
        b'Y' => [17, 17, 10, 4, 4, 4, 4],
        b'Z' => [31, 1, 2, 4, 8, 16, 31],
        _ => [0; 7],
    }
}

impl Panel {
    pub(crate) fn draw(&self, acpi: bool, mut write: impl FnMut(usize, u32)) {
        let mut rect = |x: usize, y: usize, w: usize, h: usize, rgb: u32| {
            let value = if self.swap {
                rgb.swap_bytes() >> 8
            } else {
                rgb
            };
            for row in y..(y + h).min(HEIGHT as usize) {
                for col in x..(x + w).min(WIDTH as usize) {
                    write(self.origin + row * self.stride + col, value);
                }
            }
        };
        rect(0, 0, WIDTH as usize, HEIGHT as usize, INK);
        rect(0, 0, 5, HEIGHT as usize, MINT);
        rect(28, 74, 424, 1, 0x33465f);
        let mut text = |x: usize, y: usize, scale: usize, label: &[u8], rgb| {
            for (i, ch) in label.iter().enumerate() {
                for (row, bits) in glyph(*ch).iter().enumerate() {
                    for col in 0..5 {
                        if bits & (16 >> col) != 0 {
                            rect(
                                x + (6 * i + col) * scale,
                                y + row * scale,
                                scale,
                                scale,
                                rgb,
                            );
                        }
                    }
                }
            }
        };
        text(28, 22, 5, b"ZYROS", WHITE);
        text(334, 34, 2, b"EARLY BOOT", MINT);
        text(28, 98, 2, b"MEMORY MAP OK", WHITE);
        if acpi {
            text(370, 98, 2, b"ACPI OK", MINT);
        } else {
            text(262, 98, 2, b"ACPI UNAVAILABLE", AMBER);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const MODE: Mode = Mode {
        address: 0xffff_8000_fd00_0000,
        width: 641,
        height: 481,
        pitch: 2688,
        bpp: 32,
        model: 1,
        masks: [8, 16, 8, 8, 8, 0],
        _unused: [core::mem::MaybeUninit::uninit(); 7],
    };

    #[test]
    fn requires_full_span_and_supported_geometry() {
        assert!(MODE
            .validate(|addr, n| {
                assert_eq!((addr, n), (MODE.address, 2688 * 481));
                false
            })
            .is_none());
        for bad in [
            Mode { width: 479, ..MODE },
            Mode {
                height: 143,
                ..MODE
            },
            Mode {
                width: u64::MAX,
                ..MODE
            },
            Mode {
                height: 8193,
                ..MODE
            },
            Mode {
                pitch: 2560,
                ..MODE
            },
            Mode {
                pitch: 2689,
                ..MODE
            },
            Mode {
                pitch: 65540,
                ..MODE
            },
            Mode {
                address: u64::MAX - 3,
                ..MODE
            },
            Mode {
                address: MODE.address + 2,
                ..MODE
            },
            Mode { model: 0, ..MODE },
            Mode { bpp: 24, ..MODE },
            Mode {
                masks: [8, 8, 8, 8, 8, 0],
                ..MODE
            },
        ] {
            assert!(bad
                .validate(|_, _| panic!("invalid mode reached range check"))
                .is_none());
        }
    }

    #[test]
    fn centered_odd_geometry_never_touches_padding() {
        let panel = MODE.validate(|_, _| true).unwrap();
        let mut writes = 0;
        let mut pixels = vec![0u32; 672 * 481];
        panel.draw(true, |i, c| {
            assert!((80..560).contains(&(i % 672)));
            assert!((168..312).contains(&(i / 672)));
            pixels[i] = c;
            writes += 1;
        });
        assert!(writes < 100_000);
        assert_eq!(pixels.iter().filter(|v| **v != 0).count(), 480 * 144);
        assert_eq!(pixels[168 * 672 + 80], MINT);
        assert!(pixels.contains(&WHITE));
        assert!(!pixels.contains(&AMBER));
    }

    #[test]
    fn smallest_screen_swaps_red_and_blue_for_every_pixel() {
        let mode = Mode {
            width: 480,
            height: 144,
            pitch: 1920,
            ..MODE
        };
        let reverse = Mode {
            masks: [8, 0, 8, 8, 8, 16],
            ..mode
        };
        let mut a = vec![0u32; 480 * 144];
        let mut b = a.clone();
        mode.validate(|_, _| true)
            .unwrap()
            .draw(false, |i, c| a[i] = c);
        reverse
            .validate(|_, _| true)
            .unwrap()
            .draw(false, |i, c| b[i] = c);
        assert!(a.contains(&AMBER));
        assert!(a
            .iter()
            .zip(b)
            .all(|(rgb, bgr)| rgb.swap_bytes() >> 8 == bgr));
    }
}
