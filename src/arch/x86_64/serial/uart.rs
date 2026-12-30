// SPDX-License-Identifier: MIT OR Apache-2.0
//! Single-BSP COM1 polling policy. No clock is available during early boot.
use core::hint::spin_loop;
use core::sync::atomic::{AtomicU8, Ordering};

const TX_POLLS: usize = 65_536;
const TX_EMPTY: u8 = 0x20;
const RX_READY: u8 = 0x01;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fault {
    FloatingBus = 1,
    TxTimeout = 2,
}

pub(crate) struct Uart {
    disabled: AtomicU8,
}

impl Uart {
    pub(crate) const fn new() -> Self {
        Self {
            disabled: AtomicU8::new(0),
        }
    }

    pub(crate) fn fault(&self) -> Option<Fault> {
        match self.disabled.load(Ordering::Relaxed) {
            0 => None,
            1 => Some(Fault::FloatingBus),
            _ => Some(Fault::TxTimeout),
        }
    }

    // Err reports the transition once. Later calls do no port I/O,
    // including when draining thousands of bytes after a single timeout.
    fn status(&self, read: impl FnOnce() -> u8) -> Result<Option<u8>, Fault> {
        if self.fault().is_some() {
            return Ok(None);
        }
        match read() {
            0xff => self.disable(Fault::FloatingBus),
            value => Ok(Some(value)),
        }
    }

    fn disable<T>(&self, fault: Fault) -> Result<T, Fault> {
        self.disabled.store(fault as u8, Ordering::Relaxed);
        Err(fault)
    }

    pub(crate) fn data_ready(&self, read: impl FnOnce() -> u8) -> Result<bool, Fault> {
        Ok(self.status(read)?.is_some_and(|lsr| lsr & RX_READY != 0))
    }

    pub(crate) fn wait_tx(&self, mut read: impl FnMut() -> u8) -> Result<bool, Fault> {
        for _ in 0..TX_POLLS {
            let Some(lsr) = self.status(&mut read)? else {
                return Ok(false);
            };
            if lsr & TX_EMPTY != 0 {
                return Ok(true);
            }
            spin_loop();
        }
        self.disable(Fault::TxTimeout)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_offline(port: &Uart) {
        assert_eq!(port.wait_tx(|| panic!("TX retried")), Ok(false));
        assert_eq!(port.data_ready(|| panic!("RX retried")), Ok(false));
    }

    #[test]
    fn floating_bus_never_means_input_or_tx_ready() {
        let rx = Uart::new();
        assert_eq!(rx.data_ready(|| 0xff), Err(Fault::FloatingBus));
        assert_offline(&rx);
        assert_eq!(rx.fault(), Some(Fault::FloatingBus));
        let tx = Uart::new();
        assert_eq!(tx.wait_tx(|| 0xff), Err(Fault::FloatingBus));
        assert_offline(&tx);
    }

    #[test]
    fn stalled_transmitter_spends_one_budget_per_boot() {
        let port = Uart::new();
        let mut polls = 0;
        assert_eq!(
            port.wait_tx(|| {
                polls += 1;
                0
            }),
            Err(Fault::TxTimeout)
        );
        assert_eq!(polls, TX_POLLS);
        assert_offline(&port);
        assert_eq!(port.fault(), Some(Fault::TxTimeout));
    }

    #[test]
    fn last_poll_can_succeed_and_normal_input_still_works() {
        let port = Uart::new();
        let mut polls = 0;
        assert_eq!(
            port.wait_tx(|| {
                polls += 1;
                if polls == TX_POLLS {
                    0x60
                } else {
                    0x01
                }
            }),
            Ok(true)
        );
        assert_eq!(polls, TX_POLLS);
        assert_eq!(port.data_ready(|| 0x60), Ok(false));
        assert_eq!(port.data_ready(|| 0x61), Ok(true));
        assert_eq!(port.wait_tx(|| 0x20), Ok(true));
    }
}
