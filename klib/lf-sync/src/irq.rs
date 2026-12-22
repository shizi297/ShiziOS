use core::marker::PhantomData;
use core::ops::{Deref, DerefMut};

use arch_api::Irq;

use crate::{SpinLock, SpinLockGuard};

/// 关中断守卫，析构时恢复
pub struct IrqGuard {
    state: Option<u64>,
    // 中断状态属于当前 CPU，禁止跨 CPU 传递
    _not_send: PhantomData<*const ()>,
}

impl IrqGuard {
    pub fn new() -> Self {
        Self {
            state: Some(Irq::save_and_disable()),
            _not_send: PhantomData,
        }
    }
}

impl Default for IrqGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for IrqGuard {
    fn drop(&mut self) {
        if let Some(state) = self.state.take() {
            Irq::restore(state);
        }
    }
}

/// 关中断的自旋锁
pub struct SpinLockIrq<T> {
    lock: SpinLock<T>,
}

impl<T> SpinLockIrq<T> {
    pub const fn new(value: T) -> Self {
        Self {
            lock: SpinLock::new(value),
        }
    }

    pub fn into_inner(self) -> T {
        self.lock.into_inner()
    }

    pub fn get_mut(&mut self) -> &mut T {
        self.lock.get_mut()
    }

    /// 不拿锁直接访问内部值
    ///
    /// # Safety
    ///
    /// 仅限 panic 这类已经明确知道不会并发修改的路径
    pub unsafe fn get_unchecked(&self) -> &T {
        unsafe { self.lock.get_unchecked() }
    }

    pub fn lock(&self) -> SpinLockIrqGuard<'_, T> {
        let irq = IrqGuard::new();
        let lock = self.lock.lock();
        SpinLockIrqGuard {
            lock: Some(lock),
            _irq: irq,
        }
    }

    pub fn try_lock(&self) -> Option<SpinLockIrqGuard<'_, T>> {
        let irq = IrqGuard::new();

        match self.lock.try_lock() {
            Some(lock) => Some(SpinLockIrqGuard {
                lock: Some(lock),
                _irq: irq,
            }),
            None => None,
        }
    }
}

/// 关中断自旋锁的守卫
pub struct SpinLockIrqGuard<'a, T> {
    lock: Option<SpinLockGuard<'a, T>>,
    _irq: IrqGuard,
}

impl<T> Deref for SpinLockIrqGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.lock.as_ref().expect("lock released")
    }
}

impl<T> DerefMut for SpinLockIrqGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        self.lock.as_mut().expect("lock released")
    }
}

impl<T> Drop for SpinLockIrqGuard<'_, T> {
    fn drop(&mut self) {
        // 先解锁，再恢复中断
        drop(self.lock.take());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread;

    static TEST_LOCK: Mutex<()> = Mutex::new(());
    static IRQ_ENABLED: AtomicBool = AtomicBool::new(true);
    static IRQ_SAVE_COUNT: AtomicUsize = AtomicUsize::new(0);

    struct TestIrq;

    impl arch_api::IrqSave for TestIrq {
        fn save_and_disable() -> u64 {
            IRQ_SAVE_COUNT.fetch_add(1, Ordering::SeqCst);
            IRQ_ENABLED.swap(false, Ordering::SeqCst) as u64
        }

        fn restore(state: u64) {
            IRQ_ENABLED.store(state != 0, Ordering::SeqCst);
        }
    }

    arch_api::irq_impl!(TestIrq);

    fn reset_irq() {
        IRQ_ENABLED.store(true, Ordering::SeqCst);
    }

    #[test]
    fn guard_disables_and_restores_irq() {
        let _test = TEST_LOCK.lock().unwrap();
        reset_irq();
        assert!(IRQ_ENABLED.load(Ordering::SeqCst));

        {
            let _guard = IrqGuard::new();
            assert!(!IRQ_ENABLED.load(Ordering::SeqCst));
        }

        assert!(IRQ_ENABLED.load(Ordering::SeqCst));
    }

    #[test]
    fn nested_guards_restore_in_order() {
        let _test = TEST_LOCK.lock().unwrap();
        reset_irq();

        {
            let _outer = IrqGuard::new();
            {
                let _inner = IrqGuard::new();
                assert!(!IRQ_ENABLED.load(Ordering::SeqCst));
            }
            assert!(!IRQ_ENABLED.load(Ordering::SeqCst));
        }

        assert!(IRQ_ENABLED.load(Ordering::SeqCst));
    }

    #[test]
    fn lock_irq_restores_after_unlock() {
        let _test = TEST_LOCK.lock().unwrap();
        reset_irq();
        static LOCK: SpinLockIrq<usize> = SpinLockIrq::new(0);

        {
            let mut guard = LOCK.lock();
            *guard += 1;
        }

        assert!(IRQ_ENABLED.load(Ordering::SeqCst));
        assert_eq!(*LOCK.lock(), 1);
    }

    #[test]
    fn concurrent_increment_with_irq() {
        let _test = TEST_LOCK.lock().unwrap();
        reset_irq();
        let lock = Arc::new(SpinLockIrq::new(0usize));
        let mut handles = std::vec::Vec::new();

        for _ in 0..4 {
            let lock = lock.clone();
            handles.push(thread::spawn(move || {
                for _ in 0..1000 {
                    *lock.lock() += 1;
                }
            }));
        }

        for handle in handles {
            handle.join().unwrap();
        }

        assert_eq!(*lock.lock(), 4000);
    }

    #[test]
    fn try_lock() {
        let _test = TEST_LOCK.lock().unwrap();
        reset_irq();
        static LOCK: SpinLockIrq<u32> = SpinLockIrq::new(0);
        let guard = LOCK.lock();

        assert!(LOCK.try_lock().is_none());

        drop(guard);

        assert!(LOCK.try_lock().is_some());
    }

    #[test]
    fn state_counter() {
        let _test = TEST_LOCK.lock().unwrap();
        let before = IRQ_SAVE_COUNT.load(Ordering::SeqCst);

        {
            let _guard = IrqGuard::new();
        }

        assert_eq!(IRQ_SAVE_COUNT.load(Ordering::SeqCst), before + 1);
    }
}
