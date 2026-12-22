#![no_std]

pub use arch_api::*;

#[cfg(target_arch = "x86_64")]
pub use arch_x86_64::{NS16550_CLOCK, init, set_address_fault_handler};
