#![no_std]

#[cfg(target_arch = "x86_64")]
mod x86_64;

#[cfg(target_arch = "x86_64")]
pub use x86_64::X86_64IrqSave as Irq;

/// 关中断并保存状态的能力
pub trait IrqSave {
    fn save_and_disable() -> u64;

    fn restore(state: u64);
}
