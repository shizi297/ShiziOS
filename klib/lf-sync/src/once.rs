use core::cell::UnsafeCell;
use core::mem::MaybeUninit;
use core::sync::atomic::{AtomicU8, Ordering};

const EMPTY: u8 = 0;
const INITIALIZING: u8 = 1;
const READY: u8 = 2;

/// 最多初始化一次的共享格子
pub struct OnceLock<T> {
    state: AtomicU8,
    value: UnsafeCell<MaybeUninit<T>>,
}

// SAFETY: 写入只在状态迁移到 READY 前发生，之后只读
unsafe impl<T: Send + Sync> Sync for OnceLock<T> {}
unsafe impl<T: Send> Send for OnceLock<T> {}

impl<T> OnceLock<T> {
    pub const fn new() -> Self {
        Self {
            state: AtomicU8::new(EMPTY),
            value: UnsafeCell::new(MaybeUninit::uninit()),
        }
    }

    pub fn get(&self) -> Option<&T> {
        if self.state.load(Ordering::Acquire) == READY {
            // SAFETY: READY 表示初始化已完成，且不会再修改
            Some(unsafe { (*self.value.get()).assume_init_ref() })
        } else {
            None
        }
    }

    pub fn set(&self, value: T) -> Result<(), T> {
        if self
            .state
            .compare_exchange(EMPTY, INITIALIZING, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            return Err(value);
        }

        // SAFETY: 状态已从 EMPTY 迁移到 INITIALIZING，独占写入
        unsafe {
            (*self.value.get()).write(value);
        }
        self.state.store(READY, Ordering::Release);
        Ok(())
    }

    pub fn get_or_init<F>(&self, f: F) -> &T
    where
        F: FnOnce() -> T,
    {
        if let Some(value) = self.get() {
            return value;
        }

        match self.set(f()) {
            Ok(()) => {}
            // 其他 CPU 正在初始化，等待完成
            Err(_) => {
                while self.get().is_none() {
                    core::hint::spin_loop();
                }
            }
        }

        self.get().expect("OnceLock initialized")
    }

    pub fn get_or_try_init<E, F>(&self, f: F) -> Result<&T, E>
    where
        F: FnOnce() -> Result<T, E>,
    {
        if let Some(value) = self.get() {
            return Ok(value);
        }

        match f() {
            Ok(value) => {
                match self.set(value) {
                    Ok(()) => {}
                    // 其他 CPU 已经完成，丢弃本次结果
                    Err(_) => {
                        while self.get().is_none() {
                            core::hint::spin_loop();
                        }
                    }
                }
                Ok(self.get().expect("OnceLock initialized"))
            }
            Err(err) => Err(err),
        }
    }
}

impl<T> Default for OnceLock<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Drop for OnceLock<T> {
    fn drop(&mut self) {
        if self.state.load(Ordering::Relaxed) == READY {
            // SAFETY: 只析构已完成初始化的值
            unsafe {
                self.value.get_mut().assume_init_drop();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    #[test]
    fn set_and_get() {
        let cell = OnceLock::new();

        assert!(cell.set(42).is_ok());
        assert_eq!(cell.get(), Some(&42));

        assert!(cell.set(1).is_err());
        assert_eq!(cell.get(), Some(&42));
    }

    #[test]
    fn get_or_init_concurrent() {
        let cell = Arc::new(OnceLock::new());
        let mut handles = std::vec::Vec::new();

        for _ in 0..8 {
            let cell = cell.clone();
            handles.push(thread::spawn(move || {
                for _ in 0..1000 {
                    assert_eq!(*cell.get_or_init(|| 7), 7);
                }
            }));
        }

        for handle in handles {
            handle.join().unwrap();
        }
    }

    #[test]
    fn drop_initialized_value() {
        static DROPPED: AtomicBool = AtomicBool::new(false);

        struct Guard;
        impl Drop for Guard {
            fn drop(&mut self) {
                DROPPED.store(true, Ordering::SeqCst);
            }
        }

        {
            let cell = OnceLock::new();
            assert!(cell.set(Guard).is_ok());
        }

        assert!(DROPPED.load(Ordering::SeqCst));
    }

    use core::sync::atomic::AtomicBool;
}
