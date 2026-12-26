//! 架构无关的物理地址和虚拟地址

#![no_std]

use core::ops::{Add, AddAssign, Sub, SubAssign};

/// 物理地址
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct PhysAddr(usize);

impl PhysAddr {
    pub const fn new(addr: usize) -> Self {
        Self(addr)
    }

    pub const fn as_usize(self) -> usize {
        self.0
    }

    pub fn align_down(self, align: usize) -> Self {
        Self(self.0 / align * align)
    }

    pub fn align_up(self, align: usize) -> Self {
        Self(self.0.div_ceil(align) * align)
    }

    /// 转换为 HHDM 直接映射地址
    pub fn to_hhdm(self) -> HhdmAddr {
        let hhdm = boot::info().memory.hhdm_offset as usize;

        HhdmAddr(hhdm + self.0)
    }
}

impl Add<usize> for PhysAddr {
    type Output = Self;

    fn add(self, rhs: usize) -> Self {
        Self(self.0 + rhs)
    }
}

impl AddAssign<usize> for PhysAddr {
    fn add_assign(&mut self, rhs: usize) {
        self.0 += rhs;
    }
}

impl Sub<usize> for PhysAddr {
    type Output = Self;

    fn sub(self, rhs: usize) -> Self {
        Self(self.0 - rhs)
    }
}

impl SubAssign<usize> for PhysAddr {
    fn sub_assign(&mut self, rhs: usize) {
        self.0 -= rhs;
    }
}

/// 虚拟地址
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct VirtAddr(usize);

impl VirtAddr {
    pub const fn new(addr: usize) -> Self {
        Self(addr)
    }

    pub const fn as_usize(self) -> usize {
        self.0
    }

    pub fn as_ptr<T>(self) -> *const T {
        self.0 as *const T
    }

    pub fn as_mut_ptr<T>(self) -> *mut T {
        self.0 as *mut T
    }

    pub fn align_down(self, align: usize) -> Self {
        Self(self.0 / align * align)
    }

    pub fn align_up(self, align: usize) -> Self {
        Self(self.0.div_ceil(align) * align)
    }
}

impl Add<usize> for VirtAddr {
    type Output = Self;

    fn add(self, rhs: usize) -> Self {
        Self(self.0 + rhs)
    }
}

impl AddAssign<usize> for VirtAddr {
    fn add_assign(&mut self, rhs: usize) {
        self.0 += rhs;
    }
}

impl Sub<usize> for VirtAddr {
    type Output = Self;

    fn sub(self, rhs: usize) -> Self {
        Self(self.0 - rhs)
    }
}

impl SubAssign<usize> for VirtAddr {
    fn sub_assign(&mut self, rhs: usize) {
        self.0 -= rhs;
    }
}

/// HHDM 直接映射虚拟地址
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct HhdmAddr(usize);

impl HhdmAddr {
    /// 转为物理地址
    pub fn to_phys(self) -> PhysAddr {
        let hhdm = boot::info().memory.hhdm_offset as usize;

        PhysAddr::new(self.0 - hhdm)
    }

    /// 返回地址的整数形式
    pub fn as_usize(self) -> usize {
        self.0
    }

    /// 转为只读指针
    pub fn as_ptr<T>(self) -> *const T {
        self.0 as *const T
    }

    /// 转为可变指针
    pub fn as_mut_ptr<T>(self) -> *mut T {
        self.0 as *mut T
    }
}
