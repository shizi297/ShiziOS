#![no_std]

pub use arch_api::*;

#[cfg(target_arch = "x86_64")]
pub use arch_x86_64::{
    EARLY_SERIAL, NS16550_CLOCK, X86_64IrqSave as IrqSaveImpl, init, set_address_fault_handler,
    smp_irq,
};
