#![cfg_attr(not(test), no_std)]

mod irq;
mod spin;

pub use irq::{IrqGuard, SpinLockIrq, SpinLockIrqGuard};
pub use arch::OnceLock;
pub use spin::{SpinLock, SpinLockGuard};

#[cfg(test)]
extern crate std;
