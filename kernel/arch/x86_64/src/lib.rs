#![cfg_attr(not(test), no_std)]

mod early_serial;
#[cfg(target_arch = "x86_64")]
mod entry;
#[cfg(target_arch = "x86_64")]
mod exceptions;
pub mod extable;
mod init;
mod irq;
mod smp_irq;

pub use early_serial::{NS16550_CLOCK, X86_64EarlySerial};
pub use exceptions::set_address_fault_handler;
#[cfg(target_arch = "x86_64")]
pub use init::init;
pub use irq::X86_64IrqSave;
pub use smp_irq::X86_64SmpIrq;
