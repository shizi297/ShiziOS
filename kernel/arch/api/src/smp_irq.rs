/// 内核逻辑 CPU 编号
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CpuId(pub u32);

/// IPI 目标
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmpIrqTarget {
    Cpu(CpuId),
    All,
    AllExceptSelf,
    Self_,
}

/// IPI 语义
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmpIrqMessage {
    Reschedule,
    TlbShootdown,
    Stop,
    FunctionCall,
}

// 跨 CPU 中断发送接口
unitrait::unitrait! {
    #[symbol_prefix = "_shizios_arch_smp"]
    pub trait SmpIrq {
        fn send_irq(target: SmpIrqTarget, message: SmpIrqMessage);
    }

    pub struct Smp;
    macro smp_impl(path = $crate::smp_irq);
}
