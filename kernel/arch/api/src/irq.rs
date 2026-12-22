use unitrait::unitrait;

unitrait! {
    /// 关中断并保存状态的能力
    #[symbol_prefix = "_shizios_arch_irq"]
    pub trait IrqSave {
        fn save_and_disable() -> u64;

        fn restore(state: u64);
    }

    pub struct Irq;
    macro irq_impl(path = $crate::irq);
}
