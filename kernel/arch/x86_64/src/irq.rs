use core::arch::asm;

use arch_api::IrqSave;

/// x86_64 的中断状态实现
struct X86_64IrqSave;

const IF: u64 = 1 << 9;

impl IrqSave for X86_64IrqSave {
    fn save_and_disable() -> u64 {
        let flags: u64;
        // SAFETY: `pushfq`/`pop` 读写 RFLAGS，随后关中断
        unsafe {
            asm!("pushfq", "pop {}", out(reg) flags, options(nomem));
            asm!("cli", options(nomem, nostack));
        }
        flags
    }

    fn restore(state: u64) {
        // 只有原本开中断才恢复开中断，原本关闭则保持关闭
        if state & IF != 0 {
            // SAFETY: 恢复保存的中断状态
            unsafe {
                asm!("sti", options(nomem, nostack));
            }
        }
    }
}

arch_api::irq_impl!(X86_64IrqSave);
