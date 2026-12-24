/// 关中断并保存状态的能力
pub trait IrqSave {
    fn save_and_disable() -> u64;

    fn restore(state: u64);
}
