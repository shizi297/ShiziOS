use arch_api::{SmpIrq, SmpIrqMessage, SmpIrqTarget};

/// x86_64 的跨 CPU 中断发送实现
struct X86_64SmpIrq;

impl SmpIrq for X86_64SmpIrq {
    /// 调用前必须确保 LAPIC 已初始化
    fn send_irq(_target: SmpIrqTarget, _message: SmpIrqMessage) {
        // LAPIC 初始化后再实现
        unimplemented!()
    }
}

arch_api::smp_impl!(X86_64SmpIrq);
