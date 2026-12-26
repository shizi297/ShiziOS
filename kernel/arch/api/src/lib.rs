#![no_std]

pub use arch_core::*;

#[cfg(target_arch = "x86_64")]
pub use arch_x86_64::{
    PAGE_SIZE, X86_64EarlySerial as Serial, X86_64IrqSave as Irq, X86_64Paging as Paging,
    X86_64SmpIrq as Smp,
};
