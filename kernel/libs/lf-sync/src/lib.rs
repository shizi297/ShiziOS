#![cfg_attr(not(test), no_std)]

mod once;
mod spin;

pub use once::OnceLock;
pub use spin::{SpinLock, SpinLockGuard};

#[cfg(test)]
extern crate std;
