use crate::{SmpIrq, SmpIrqMessage, SmpIrqTarget};

/// x86_64 的跨 CPU 中断发送实现
pub struct X86_64SmpIrq;

impl SmpIrq for X86_64SmpIrq {
    fn send_irq(_target: SmpIrqTarget, _message: SmpIrqMessage) -> Option<()> {
        // LAPIC 尚未接入，暂不发送 IPI
        None
    }
}
