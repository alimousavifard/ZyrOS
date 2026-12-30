// SPDX-License-Identifier: MIT OR Apache-2.0
//! WP06-09. Independent, read-only q35 reference counter experiment.
#[cfg(all(
    feature = "qemu-pm-clock-test",
    any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test"
    )
))]
compile_error!("the PM clock requires an isolated QEMU image");

#[cfg(not(test))]
#[path = "pm_clock/live.rs"]
mod live;
#[cfg(feature = "qemu-pm-clock-test")]
pub(crate) use live::run;

pub(crate) const HZ: u32 = 3_579_545;
const MIN_TICKS: u32 = HZ.div_ceil(1000);
const MAX_TICKS: u32 = HZ / 10;
const MAX_POLLS: u32 = 32_768;

#[derive(Clone, Copy)]
struct Gas {
    space: u8,
    bits: u8,
    offset: u8,
    access: u8,
    address: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Clock {
    port: u16,
    mask: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Window {
    pub(crate) end: u32,
    ticks: u32,
    pub(crate) polls: u32,
}

impl Clock {
    pub(crate) fn mask(self) -> u32 {
        self.mask
    }

    // Permit only the observed q35 System I/O resource. The port is
    // derived from the checked FADT and never substituted on mismatch.
    fn select(
        reduced: bool,
        width: u8,
        legacy: u32,
        len: u8,
        extended: Option<Gas>,
    ) -> Option<Self> {
        if reduced || legacy != 0x608 || len != 4 {
            return None;
        }
        if let Some(gas) = extended {
            if gas.space != 1
                || gas.bits != 32
                || gas.offset != 0
                || !matches!(gas.access, 0 | 3)
                || gas.address != u64::from(legacy)
            {
                return None;
            }
        }
        let mask = match width {
            24 => 0x00ff_ffff,
            32 => u32::MAX,
            _ => return None,
        };
        Some(Self {
            port: u16::try_from(legacy).ok()?,
            mask,
        })
    }

    pub(crate) fn read(self, read: &mut impl FnMut(Clock) -> u32) -> u32 {
        read(self) & self.mask()
    }

    // Sum individual modular deltas so a backwards sample cannot be
    // hidden by a later recovery. A whole missed period is unobservable.
    #[cfg(any(test, feature = "qemu-pm-clock-test"))]
    fn window(self, previous: u32, read: &mut impl FnMut(Clock) -> u32) -> Option<Window> {
        self.wait::<1>(previous, read)
    }

    pub(crate) fn wait<const MILLIS: u32>(
        self,
        mut previous: u32,
        read: &mut impl FnMut(Clock) -> u32,
    ) -> Option<Window> {
        const { assert!(MILLIS == 1 || MILLIS == 4 || MILLIS == 16) }
        let mut ticks = 0u32;
        for polls in 1..=MAX_POLLS * MILLIS {
            let end = self.read(read);
            let delta = end.wrapping_sub(previous) & self.mask;
            ticks = ticks.checked_add(delta)?;
            if ticks > MAX_TICKS {
                return None;
            }
            if ticks >= MIN_TICKS * MILLIS {
                return Some(Window { end, ticks, polls });
            }
            previous = end;
            core::hint::spin_loop();
        }
        None
    }

    #[cfg(any(test, feature = "qemu-pm-clock-test"))]
    fn sample(self, mut read: impl FnMut(Clock) -> u32) -> Option<(u32, Window, Window)> {
        let start = self.read(&mut read);
        let first = self.window(start, &mut read)?;
        let second = self.window(first.end, &mut read)?;
        Some((start, first, second))
    }
}

#[cfg(test)]
#[path = "pm_clock/tests.rs"]
pub(crate) mod tests;
