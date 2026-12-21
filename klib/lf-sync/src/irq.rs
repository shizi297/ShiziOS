use core::marker::PhantomData;
use core::ops::{Deref, DerefMut};

use arch::IrqSave;

use crate::{SpinLock, SpinLockGuard};

/// 关中断守卫，析构时恢复
pub struct IrqGuard<I: IrqSave> {
    state: Option<I::State>,
    // 中断状态属于当前 CPU，禁止跨 CPU 传递
    _not_send: PhantomData<*const ()>,
}

impl<I: IrqSave> IrqGuard<I> {
    pub fn new() -> Self {
        Self {
            state: Some(I::save_and_disable()),
            _not_send: PhantomData,
        }
    }
}

impl<I: IrqSave> Default for IrqGuard<I> {
    fn default() -> Self {
        Self::new()
    }
}

impl<I: IrqSave> Drop for IrqGuard<I> {
    fn drop(&mut self) {
        if let Some(state) = self.state.take() {
            I::restore(state);
        }
    }
}

/// 关中断的自旋锁
pub struct SpinLockIrq<T, I: IrqSave> {
    lock: SpinLock<T>,
    _marker: PhantomData<I>,
}

impl<T, I: IrqSave> SpinLockIrq<T, I> {
    pub const fn new(value: T) -> Self {
        Self {
            lock: SpinLock::new(value),
            _marker: PhantomData,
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

    pub fn lock(&self) -> SpinLockIrqGuard<'_, T, I> {
        let irq = IrqGuard::<I>::new();
        let lock = self.lock.lock();
        SpinLockIrqGuard {
            lock: Some(lock),
            _irq: irq,
        }
    }

    pub fn try_lock(&self) -> Option<SpinLockIrqGuard<'_, T, I>> {
        let irq = IrqGuard::<I>::new();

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
pub struct SpinLockIrqGuard<'a, T, I: IrqSave> {
    lock: Option<SpinLockGuard<'a, T>>,
    _irq: IrqGuard<I>,
}

impl<T, I: IrqSave> Deref for SpinLockIrqGuard<'_, T, I> {
    type Target = T;

    fn deref(&self) -> &T {
        self.lock.as_ref().expect("lock released")
    }
}

impl<T, I: IrqSave> DerefMut for SpinLockIrqGuard<'_, T, I> {
    fn deref_mut(&mut self) -> &mut T {
        self.lock.as_mut().expect("lock released")
    }
}

impl<T, I: IrqSave> Drop for SpinLockIrqGuard<'_, T, I> {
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

    struct FakeIrq;
    struct NoopIrq;

    static IRQ_ENABLED: AtomicBool = AtomicBool::new(true);

    impl arch::IrqSave for FakeIrq {
        type State = bool;

        fn save_and_disable() -> Self::State {
            IRQ_ENABLED.swap(false, Ordering::SeqCst)
        }

        fn restore(state: Self::State) {
            IRQ_ENABLED.store(state, Ordering::SeqCst);
        }
    }

    impl arch::IrqSave for NoopIrq {
        type State = ();

        fn save_and_disable() -> Self::State {}
        fn restore(_: Self::State) {}
    }

    #[test]
    fn guard_disables_and_restores_irq() {
        let _test = TEST_LOCK.lock().unwrap();
        assert!(IRQ_ENABLED.load(Ordering::SeqCst));

        {
            let _guard = IrqGuard::<FakeIrq>::new();
            assert!(!IRQ_ENABLED.load(Ordering::SeqCst));
        }

        assert!(IRQ_ENABLED.load(Ordering::SeqCst));
    }

    #[test]
    fn nested_guards_restore_in_order() {
        let _test = TEST_LOCK.lock().unwrap();

        {
            let _outer = IrqGuard::<FakeIrq>::new();
            {
                let _inner = IrqGuard::<FakeIrq>::new();
                assert!(!IRQ_ENABLED.load(Ordering::SeqCst));
            }
            assert!(!IRQ_ENABLED.load(Ordering::SeqCst));
        }

        assert!(IRQ_ENABLED.load(Ordering::SeqCst));
    }

    #[test]
    fn lock_irq_restores_after_unlock() {
        let _test = TEST_LOCK.lock().unwrap();
        static LOCK: SpinLockIrq<usize, FakeIrq> = SpinLockIrq::new(0);

        {
            let mut guard = LOCK.lock();
            *guard += 1;
        }

        assert!(IRQ_ENABLED.load(Ordering::SeqCst));
        assert_eq!(*LOCK.lock(), 1);
    }

    #[test]
    fn concurrent_increment_with_irq() {
        let lock = Arc::new(SpinLockIrq::<usize, NoopIrq>::new(0));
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
        static LOCK: SpinLockIrq<u32, FakeIrq> = SpinLockIrq::new(0);
        let guard = LOCK.lock();

        assert!(LOCK.try_lock().is_none());

        drop(guard);

        assert!(LOCK.try_lock().is_some());
    }

    #[test]
    fn state_counter() {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        struct CountingIrq;

        impl arch::IrqSave for CountingIrq {
            type State = bool;

            fn save_and_disable() -> Self::State {
                COUNT.fetch_add(1, Ordering::SeqCst);
                true
            }

            fn restore(_: Self::State) {}
        }

        {
            let _guard = IrqGuard::<CountingIrq>::new();
        }

        assert_eq!(COUNT.load(Ordering::SeqCst), 1);
    }
}
