use core::ptr::NonNull;

use lf_sync::SpinLockIrq;
use some_serial::ns16550::{Mmio, Ns16550, Port};

use crate::ConsoleBackend;

enum Uart {
    Port(Ns16550<Port>),
    Mmio(Ns16550<Mmio>),
}

pub struct SerialBackend;

static SERIAL: SerialBackend = SerialBackend;
static UART: SpinLockIrq<Option<Uart>, arch::IrqSaveImpl> = SpinLockIrq::new(None);
const CLEAR_SCREEN: &[u8] = b"\x1b[2J\x1b[H";

fn clear_uart(uart: &mut Uart) {
    for &byte in CLEAR_SCREEN {
        match uart {
            Uart::Port(uart) => uart.write_byte(byte),
            Uart::Mmio(uart) => uart.write_byte(byte),
        }
    }
}

impl SerialBackend {
    pub fn new_port(port: u16, clock: u32) -> &'static dyn ConsoleBackend {
        let mut uart = Ns16550::new_port(port, clock);
        uart.open();
        let mut uart = Uart::Port(uart);
        clear_uart(&mut uart);
        *UART.lock() = Some(uart);
        &SERIAL
    }

    /// # Safety
    ///
    /// `base` 必须是已经映射好的 NS16550 MMIO 虚拟地址
    pub unsafe fn new_mmio(
        base: usize,
        width: usize,
        clock: u32,
    ) -> &'static dyn ConsoleBackend {
        let base = NonNull::new(base as *mut u8).expect("MMIO base is null");
        let mut uart = Ns16550::new_mmio(base, clock, width);
        uart.open();
        let mut uart = Uart::Mmio(uart);
        clear_uart(&mut uart);
        *UART.lock() = Some(uart);
        &SERIAL
    }
}

impl ConsoleBackend for SerialBackend {
    fn write_char(&self, ch: char) {
        let Some(mut guard) = UART.try_lock() else {
            return;
        };
        let Some(uart) = guard.as_mut() else {
            return;
        };

        let mut buf = [0u8; 4];
        for byte in ch.encode_utf8(&mut buf).bytes() {
            match uart {
                Uart::Port(uart) => uart.write_byte(byte),
                Uart::Mmio(uart) => uart.write_byte(byte),
            }
        }
    }
}
