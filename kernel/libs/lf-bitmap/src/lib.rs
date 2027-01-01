//! 内核通用位图
//!
//! 存储由调用者提供，Bitmap 借用 `&mut [u64]`，AtomicBitmap 借用 `&[AtomicU64]`
//! 不变量：bits 之后的所有位恒为 0，包括多给的整字

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

use core::cell::Cell;
use core::iter::from_fn;
use core::sync::atomic::{AtomicU64, Ordering};

mod sealed {
    pub trait Sealed {}
}

/// 位值，同时用于 scan 的匹配目标和 init 的填充值
pub trait Kind: sealed::Sealed {
    const WANT: bool;
}

/// 位值 0
pub enum Zero {}

/// 位值 1
pub enum One {}

impl sealed::Sealed for Zero {}
impl sealed::Sealed for One {}
impl sealed::Sealed for Keep {}

impl Kind for Zero {
    const WANT: bool = false;
}

impl Kind for One {
    const WANT: bool = true;
}

/// 决定位图的初始内容由谁提供
pub trait Init: sealed::Sealed {
    fn init(words: &mut [u64], bits: usize);
}

/// 保留已有内容，只收口尾部
pub enum Keep {}

impl<K: Kind> Init for K {
    fn init(words: &mut [u64], bits: usize) {
        let want = K::WANT;
        let full = bits / 64;
        let rem = bits % 64;

        for word in &mut words[..full] {
            *word = if want { u64::MAX } else { 0 };
        }

        if rem != 0 {
            words[full] = if want { low_mask(rem) } else { 0 };
        }

        let start = full + usize::from(rem != 0);

        for word in &mut words[start..] {
            *word = 0;
        }
    }
}

impl Init for Keep {
    fn init(words: &mut [u64], bits: usize) {
        let full = bits / 64;
        let rem = bits % 64;

        if rem != 0 {
            words[full] &= low_mask(rem);
        }

        let start = full + usize::from(rem != 0);

        for word in &mut words[start..] {
            *word = 0;
        }
    }
}

/// 一张位图
pub struct Bitmap<'a> {
    words: &'a mut [u64],
    bits: usize,
}

/// 原子位图，允许多个 CPU 通过共享引用并发置位
pub struct AtomicBitmap<'a> {
    words: &'a [AtomicU64],
    bits: usize,
}

/// 一次命中的写句柄
#[derive(Clone, Copy)]
pub struct Marker<'a> {
    word: &'a Cell<u64>,
    mask: u64,
}

impl Marker<'_> {
    /// 当前位的值
    pub fn get(&self) -> bool {
        self.word.get() & self.mask != 0
    }

    /// 写入当前位
    pub fn set(&self, value: bool) {
        let old = self.word.get();
        let new = if value {
            old | self.mask
        } else {
            old & !self.mask
        };
        self.word.set(new);
    }
}

/// 位图的一段区间 [from, to)
pub struct Bits<'a> {
    words: &'a mut [u64],
    from: usize,
    to: usize,
}

/// 扫描状态机，一次 next 推进到下一个命中
#[derive(Debug, Clone)]
struct ScanState {
    idx: usize,
    base: usize,
    candidates: u64,
    first: bool,
}

trait WordLoad {
    fn load(&self, word: usize) -> u64;
}

trait WordAccess: WordLoad {
    fn store(&mut self, word: usize, value: u64);
    fn or(&mut self, word: usize, mask: u64);
    fn and(&mut self, word: usize, mask: u64);
}

struct PlainRead<'a>(&'a [u64]);

struct PlainAccess<'a>(&'a mut [u64]);

struct AtomicAccess<'a>(&'a [AtomicU64]);

impl WordLoad for PlainRead<'_> {
    fn load(&self, word: usize) -> u64 {
        self.0[word]
    }
}

impl WordLoad for PlainAccess<'_> {
    fn load(&self, word: usize) -> u64 {
        self.0[word]
    }
}

impl WordAccess for PlainAccess<'_> {
    fn store(&mut self, word: usize, value: u64) {
        self.0[word] = value;
    }

    fn or(&mut self, word: usize, mask: u64) {
        self.0[word] |= mask;
    }

    fn and(&mut self, word: usize, mask: u64) {
        self.0[word] &= mask;
    }
}

impl WordLoad for AtomicAccess<'_> {
    fn load(&self, word: usize) -> u64 {
        self.0[word].load(Ordering::Acquire)
    }
}

impl WordAccess for AtomicAccess<'_> {
    fn store(&mut self, word: usize, value: u64) {
        self.0[word].store(value, Ordering::Release);
    }

    fn or(&mut self, word: usize, mask: u64) {
        self.0[word].fetch_or(mask, Ordering::AcqRel);
    }

    fn and(&mut self, word: usize, mask: u64) {
        self.0[word].fetch_and(mask, Ordering::AcqRel);
    }
}

impl ScanState {
    fn new(from: usize) -> Self {
        Self {
            idx: from,
            base: 0,
            candidates: 0,
            first: true,
        }
    }

    fn next<F: Fn(usize) -> u64>(
        &mut self,
        bits: usize,
        from: usize,
        want: bool,
        load: F,
    ) -> Option<(usize, usize, u64)> {
        loop {
            if self.candidates != 0 {
                let off = self.candidates.trailing_zeros() as usize;
                self.candidates &= self.candidates - 1;

                return Some((self.base + off, self.base / 64, 1u64 << off));
            }

            if self.idx >= bits {
                return None;
            }

            let word_index = self.idx / 64;
            self.base = word_index * 64;
            let lo = if self.first { from % 64 } else { 0 };
            self.first = false;
            let end = (bits - self.base).min(64);
            let valid = low_mask(end);
            let raw = load(word_index);
            let matched = if want { raw } else { !raw };
            self.candidates = matched & valid & (!0u64 << lo);
            self.idx = self.base + 64;
        }
    }
}

impl<'a> Bitmap<'a> {
    /// 接管 words，有效位数为 bits
    ///
    /// bits 超过容量时返回 None
    pub fn init<K: Init>(words: &'a mut [u64], bits: usize) -> Option<Self> {
        let capacity = words.len().checked_mul(64)?;

        if bits > capacity {
            return None;
        }

        K::init(words, bits);
        Some(Self { words, bits })
    }

    /// 有效位数
    pub fn bits(&self) -> usize {
        self.bits
    }

    /// 底层字，长度即物理容量除以 64
    pub fn as_words(&self) -> &[u64] {
        self.words
    }

    /// 已置位的位数
    pub fn count_ones(&self) -> usize {
        let access = PlainRead(&*self.words);

        count_ones(&access, self.bits)
    }

    /// 读第 i 位，越界返回 None
    pub fn get(&self, i: usize) -> Option<bool> {
        let access = PlainRead(&*self.words);

        get_bit(&access, self.bits, i)
    }

    /// 写第 i 位，越界返回 None
    pub fn set(&mut self, i: usize, value: bool) -> Option<()> {
        let mut access = PlainAccess(&mut *self.words);

        set_bit(&mut access, self.bits, i, value)
    }

    /// 取区间 [from, to)，to 越界返回 None
    ///
    /// from > to 时返回空区间
    pub fn range(&mut self, from: usize, to: usize) -> Option<Bits<'_>> {
        if to > self.bits {
            return None;
        }
        Some(Bits {
            words: self.words,
            from,
            to,
        })
    }

    /// 从 from 起升序产出所有匹配 K 的位置
    pub fn scan<'s, K: Kind>(&'s self, from: usize) -> impl Iterator<Item = usize> + 's {
        let bits = self.bits;
        let want = K::WANT;
        let access = PlainRead(&*self.words);
        let from = from.min(bits);
        let mut state = ScanState::new(from);

        from_fn(move || {
            state
                .next(bits, from, want, |i| access.load(i))
                .map(|(pos, _, _)| pos)
        })
    }

    /// 从 from 起升序产出匹配 K 的位置和写句柄
    pub fn scan_mut<'s, K: Kind>(
        &'s mut self,
        from: usize,
    ) -> impl Iterator<Item = (usize, Marker<'s>)> + 's {
        let bits = self.bits;
        let want = K::WANT;
        let cells = Cell::from_mut(&mut *self.words).as_slice_of_cells();
        let from = from.min(bits);
        let mut state = ScanState::new(from);

        from_fn(move || {
            state
                .next(bits, from, want, |i| cells[i].get())
                .map(|(pos, word, mask)| {
                    (
                        pos,
                        Marker {
                            word: &cells[word],
                            mask,
                        },
                    )
                })
        })
    }
}

impl<'a> AtomicBitmap<'a> {
    /// 接管 words，有效位数为 bits
    ///
    /// bits 超过容量时返回 None
    fn new(words: &'a [AtomicU64], bits: usize) -> Option<Self> {
        let capacity = words.len().checked_mul(64)?;

        if bits > capacity {
            return None;
        }

        Some(Self { words, bits })
    }

    /// 接管 words 并清零
    ///
    /// bits 超过容量时返回 None
    pub fn init_zero(words: &'a [AtomicU64], bits: usize) -> Option<Self> {
        let bitmap = Self::new(words, bits)?;

        bitmap.clear();
        Some(bitmap)
    }

    /// 有效位数
    pub fn bits(&self) -> usize {
        self.bits
    }

    /// 清空所有字
    pub fn clear(&self) {
        let mut access = AtomicAccess(self.words);

        for word in 0..self.words.len() {
            access.store(word, 0);
        }
    }

    /// 已置位的位数
    pub fn count_ones(&self) -> usize {
        let access = AtomicAccess(self.words);

        count_ones(&access, self.bits)
    }

    /// 读第 i 位，越界返回 None
    pub fn get(&self, i: usize) -> Option<bool> {
        let access = AtomicAccess(self.words);

        get_bit(&access, self.bits, i)
    }

    /// 写第 i 位，越界返回 None
    pub fn set(&self, i: usize, value: bool) -> Option<()> {
        let mut access = AtomicAccess(self.words);

        set_bit(&mut access, self.bits, i, value)
    }

    /// 从 from 起升序产出所有匹配 K 的位置
    pub fn scan<'s, K: Kind>(&'s self, from: usize) -> impl Iterator<Item = usize> + 's {
        let bits = self.bits;
        let want = K::WANT;
        let access = AtomicAccess(self.words);
        let from = from.min(bits);
        let mut state = ScanState::new(from);

        from_fn(move || {
            state
                .next(bits, from, want, |i| access.load(i))
                .map(|(pos, _, _)| pos)
        })
    }

    /// 所有 target 中置位的位是否都已置位
    pub fn all_set(&self, target: &[u64]) -> bool {
        if target.len() > self.words.len() {
            return false;
        }

        let access = AtomicAccess(self.words);
        let full = self.bits / 64;
        let rem = self.bits % 64;

        target.iter().enumerate().all(|(word, target_word)| {
            let valid = if word < full {
                u64::MAX
            } else if word == full && rem != 0 {
                low_mask(rem)
            } else {
                0
            };

            if target_word & !valid != 0 {
                return false;
            }

            access.load(word) & target_word == *target_word
        })
    }
}

impl<'a> Bits<'a> {
    /// 把整个区间写成 value
    pub fn fill(self, value: bool) {
        let Self { words, from, to } = self;

        if from >= to {
            return;
        }

        let start_word = from / 64;
        let end_word = (to - 1) / 64;

        if start_word == end_word {
            let mask = low_mask(to - from) << (from % 64);
            write_bits(&mut words[start_word], mask, value);

            return;
        }

        let first_mask = !low_mask(from % 64);
        write_bits(&mut words[start_word], first_mask, value);

        for word in &mut words[start_word + 1..end_word] {
            *word = if value { u64::MAX } else { 0 };
        }

        let last_mask = low_mask((to - 1) % 64 + 1);
        write_bits(&mut words[end_word], last_mask, value);
    }

    /// 本区间内已置位的位数
    pub fn count_ones(&self) -> usize {
        if self.from >= self.to {
            return 0;
        }

        let start_word = self.from / 64;
        let end_word = (self.to - 1) / 64;

        if start_word == end_word {
            let mask = low_mask(self.to - self.from) << (self.from % 64);

            return (self.words[start_word] & mask).count_ones() as usize;
        }

        let first_mask = !low_mask(self.from % 64);
        let mut count = (self.words[start_word] & first_mask).count_ones() as usize;

        for word in &self.words[start_word + 1..end_word] {
            count += word.count_ones() as usize;
        }

        let last_mask = low_mask((self.to - 1) % 64 + 1);
        count + (self.words[end_word] & last_mask).count_ones() as usize
    }

    /// 区间长度，单位为位
    pub fn len(&self) -> usize {
        self.to.saturating_sub(self.from)
    }

    /// 区间是否为空
    pub fn is_empty(&self) -> bool {
        self.from >= self.to
    }
}

#[inline]
fn get_bit<L: WordLoad>(access: &L, bits: usize, i: usize) -> Option<bool> {
    if i >= bits {
        return None;
    }

    Some((access.load(i / 64) >> (i % 64)) & 1 != 0)
}

#[inline]
fn set_bit<A: WordAccess>(access: &mut A, bits: usize, i: usize, value: bool) -> Option<()> {
    if i >= bits {
        return None;
    }

    let word = i / 64;
    let mask = 1u64 << (i % 64);

    if value {
        access.or(word, mask);
    } else {
        access.and(word, !mask);
    }

    Some(())
}

fn count_ones<L: WordLoad>(access: &L, bits: usize) -> usize {
    let full = bits / 64;
    let rem = bits % 64;
    let mut count = 0;

    for word in 0..full {
        count += access.load(word).count_ones() as usize;
    }

    if rem != 0 {
        count += (access.load(full) & low_mask(rem)).count_ones() as usize;
    }

    count
}

#[inline]
const fn low_mask(bits: usize) -> u64 {
    if bits >= 64 {
        u64::MAX
    } else {
        (1u64 << bits) - 1
    }
}

#[inline]
fn write_bits(word: &mut u64, mask: u64, value: bool) {
    if value {
        *word |= mask;
    } else {
        *word &= !mask;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::AtomicU64;

    fn zeros(words: usize) -> Vec<u64> {
        vec![0; words]
    }

    #[test]
    fn init_one_clears_padding() {
        let mut words = zeros(2);
        let bm = Bitmap::init::<One>(&mut words, 70).unwrap();

        assert_eq!(bm.count_ones(), 70);
        assert_eq!(bm.as_words()[1] & !low_mask(6), 0);
        assert_eq!(bm.as_words()[1], low_mask(6));
    }

    #[test]
    fn init_keep_clears_tail() {
        let mut words = vec![u64::MAX; 2];
        let bm = Bitmap::init::<Keep>(&mut words, 70).unwrap();

        assert_eq!(bm.as_words()[0], u64::MAX);
        assert_eq!(bm.as_words()[1], low_mask(6));
    }

    #[test]
    fn get_set_bounds() {
        let mut words = zeros(2);
        let mut bm = Bitmap::init::<Zero>(&mut words, 70).unwrap();

        assert_eq!(bm.get(0), Some(false));
        assert_eq!(bm.get(70), None);
        assert!(bm.set(69, true).is_some());
        assert!(bm.set(70, true).is_none());
        assert_eq!(bm.get(69), Some(true));
    }

    #[test]
    fn range_fill_and_count() {
        let mut words = zeros(3);
        let mut bm = Bitmap::init::<Zero>(&mut words, 130).unwrap();

        bm.range(10, 20).unwrap().fill(true);
        bm.range(60, 70).unwrap().fill(true);
        bm.range(120, 130).unwrap().fill(true);

        assert_eq!(bm.range(10, 20).unwrap().count_ones(), 10);
        assert_eq!(bm.count_ones(), 30);
        assert!(bm.range(0, 131).is_none());
    }

    #[test]
    fn scan_from_offset() {
        let mut words = zeros(2);
        let mut bm = Bitmap::init::<Zero>(&mut words, 70).unwrap();

        assert!(bm.set(5, true).is_some());
        assert!(bm.set(64, true).is_some());
        assert_eq!(bm.scan::<Zero>(6).next(), Some(6));
        assert_eq!(bm.scan::<Zero>(65).next(), Some(65));
        assert_eq!(bm.scan::<One>(0).collect::<Vec<_>>(), vec![5, 64]);
    }

    #[test]
    fn scan_mut_collect_markers() {
        let mut words = zeros(2);
        let mut bm = Bitmap::init::<Zero>(&mut words, 70).unwrap();

        assert!(bm.set(1, true).is_some());
        let marks: Vec<_> = bm.scan_mut::<Zero>(0).take(3).collect();

        assert_eq!(
            marks.iter().map(|(p, _)| *p).collect::<Vec<_>>(),
            vec![0, 2, 3]
        );
        assert!(!marks[0].1.get());

        for (_, mark) in &marks {
            mark.set(true);
        }

        assert!(marks[0].1.get());
        assert_eq!(bm.count_ones(), 4);
    }

    #[test]
    fn init_zero_clears_tail() {
        let mut words = vec![u64::MAX; 3];
        let bm = Bitmap::init::<Zero>(&mut words, 130).unwrap();

        assert_eq!(bm.count_ones(), 0);
        assert!(bm.as_words().iter().all(|&w| w == 0));
    }

    #[test]
    fn scan_state_cross_word() {
        let words = [0b1010u64, 0b1];
        let mut state = ScanState::new(0);
        let mut out = Vec::new();

        while let Some((pos, _, _)) = state.next(128, 0, true, |i| words[i]) {
            out.push(pos);
        }

        assert_eq!(out, vec![1, 3, 64]);
    }

    #[test]
    fn atomic_init_zero_and_bounds() {
        let words = [
            AtomicU64::new(u64::MAX),
            AtomicU64::new(u64::MAX),
            AtomicU64::new(u64::MAX),
        ];
        let bm = AtomicBitmap::init_zero(&words, 130).unwrap();

        assert_eq!(bm.count_ones(), 0);
        assert_eq!(bm.get(0), Some(false));
        assert_eq!(bm.get(130), None);
        assert!(bm.set(129, true).is_some());
        assert!(bm.set(130, true).is_none());
        assert_eq!(bm.get(129), Some(true));
    }

    #[test]
    fn atomic_set_and_all_set() {
        let words = [AtomicU64::new(0), AtomicU64::new(0)];
        let bm = AtomicBitmap::init_zero(&words, 70).unwrap();

        for i in [0, 63, 64, 69] {
            assert!(bm.set(i, true).is_some());
        }

        let mut target = [(1u64 << 0) | (1u64 << 63), (1u64 << 0) | (1u64 << 5)];

        assert!(bm.all_set(&target));
        target[0] |= 1u64 << 1;
        assert!(!bm.all_set(&target));
    }

    #[test]
    fn atomic_concurrent_set() {
        let words = [AtomicU64::new(0), AtomicU64::new(0)];
        let bm = AtomicBitmap::init_zero(&words, 70).unwrap();
        let bitmap = &bm;

        std::thread::scope(|scope| {
            for i in [0, 1, 63, 64, 69] {
                scope.spawn(move || {
                    assert!(bitmap.set(i, true).is_some());
                });
            }
        });

        assert_eq!(bm.count_ones(), 5);
        assert_eq!(
            bm.scan::<One>(0).collect::<Vec<_>>(),
            vec![0, 1, 63, 64, 69]
        );
    }
}
