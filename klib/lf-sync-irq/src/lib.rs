#![cfg_attr(not(test), no_std)]

mod irq;

#[cfg(target_arch = "x86_64")]
pub use irq::{IrqGuard, SpinLockIrq, SpinLockIrqGuard};
#[doc(hidden)]
pub use irq::{IrqGuardCore, SpinLockIrqCore, SpinLockIrqGuardCore};

#[cfg(test)]
extern crate std;
