use core::cell::UnsafeCell;
use core::fmt;
use core::fmt::Write as _;
use core::sync::atomic::{AtomicU64, Ordering};

use lf_sync::SpinLockIrq;

use crate::Level;

mod config {
    include!(concat!(env!("OUT_DIR"), "/kmsg_config.rs"));
}

pub(crate) use config::{KMSG_PAYLOAD, KMSG_SLOTS};

#[repr(C)]
struct Slot {
    seq: AtomicU64,
    len: u32,
    level: u8,
    flags: u8,
    cpu: u16,
    timestamp: u64,
    _pad: [u8; 8],
    data: [u8; KMSG_PAYLOAD],
}

impl Slot {
    const fn new() -> Self {
        Self {
            seq: AtomicU64::new(0),
            len: 0,
            level: 0,
            flags: 0,
            cpu: 0,
            timestamp: 0,
            _pad: [0; 8],
            data: [0; KMSG_PAYLOAD],
        }
    }
}

struct WriterState {
    next_seq: u64,
}

struct SlotArray {
    slots: UnsafeCell<[Slot; KMSG_SLOTS]>,
}

// SAFETY: 写者由 WRITER 串行化；读者通过 slot.seq 的 seqlock 校验
unsafe impl Sync for SlotArray {}

static SLOTS: SlotArray = SlotArray {
    slots: UnsafeCell::new([const { Slot::new() }; KMSG_SLOTS]),
};
static WRITER: SpinLockIrq<WriterState, arch::IrqSaveImpl> =
    SpinLockIrq::new(WriterState { next_seq: 0 });
static PUBLISHED: AtomicU64 = AtomicU64::new(0);

struct SlotWriter<'a> {
    data: &'a mut [u8],
    len: &'a mut usize,
    truncated: &'a mut bool,
}

impl fmt::Write for SlotWriter<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let remaining = self.data.len().saturating_sub(*self.len);
        let take = core::cmp::min(remaining, text.len());

        if take < text.len() {
            *self.truncated = true;
        }
        self.data[*self.len..*self.len + take].copy_from_slice(&text.as_bytes()[..take]);
        *self.len += take;
        Ok(())
    }
}

pub(crate) fn push(
    level: Level,
    prefix: Option<&'static str>,
    args: fmt::Arguments<'_>,
    kaomoji: Option<&'static str>,
) {
    let mut writer = WRITER.lock();
    let seq = writer.next_seq;
    let slots = unsafe { &mut *SLOTS.slots.get() };
    let slot = &mut slots[(seq as usize) & (KMSG_SLOTS - 1)];

    slot.seq.store(seq * 2 + 1, Ordering::Relaxed);
    slot.level = level as u8;
    slot.flags = 0;
    slot.cpu = 0;
    slot.timestamp = 0;
    slot.len = 0;

    let mut len = 0usize;
    let mut truncated = false;
    {
        let mut slot_writer = SlotWriter {
            data: &mut slot.data,
            len: &mut len,
            truncated: &mut truncated,
        };

        if let Some(prefix) = prefix {
            let _ = slot_writer.write_str(prefix);
        }
        let _ = fmt::write(&mut slot_writer, args);

        if let Some(kaomoji) = kaomoji {
            let _ = slot_writer.write_str(" ");
            let _ = slot_writer.write_str(kaomoji);
        }
    }
    slot.len = len as u32;

    if truncated {
        slot.flags |= 1;
    }

    slot.seq.store(seq * 2, Ordering::Release);
    PUBLISHED.store(seq + 1, Ordering::Release);
    writer.next_seq += 1;
}

const _: () = assert!(core::mem::size_of::<Slot>() >= 32);
