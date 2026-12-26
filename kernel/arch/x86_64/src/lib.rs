#![cfg_attr(not(test), no_std)]

extern crate alloc;

mod early_serial;
#[cfg(target_arch = "x86_64")]
mod entry;
#[cfg(target_arch = "x86_64")]
mod exceptions;
pub mod extable;
mod init;
mod irq;
mod paging;
mod smp_irq;

pub use early_serial::{NS16550_CLOCK, X86_64EarlySerial};
pub use exceptions::set_address_fault_handler;
#[cfg(target_arch = "x86_64")]
pub use init::init;
pub use irq::X86_64IrqSave;
pub use paging::{PAGE_SIZE, X86_64MapPlan, X86_64Paging, X86_64Root, X86_64TlbFlush};
pub use smp_irq::X86_64SmpIrq;
