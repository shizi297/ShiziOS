use core::panic::PanicInfo;
use core::sync::atomic::{AtomicBool, Ordering};

use arch_irq::{Irq, IrqSave};
use arch_smp::{Smp, SmpIrq, SmpIrqMessage, SmpIrqTarget};

use crate::{panic_print, panic_write_str};

static SMP_READY: AtomicBool = AtomicBool::new(false);
static PANIC_OWNER: AtomicBool = AtomicBool::new(false);

/// 标记 SMP 已经就绪
pub fn set_smp_ready() {
    SMP_READY.store(true, Ordering::Release);
}

#[cfg(all(not(test), target_os = "none"))]
#[panic_handler]
fn panic_handler(info: &PanicInfo<'_>) -> ! {
    if !SMP_READY.load(Ordering::Acquire) {
        print_panic(info);
        halt();
    }

    let _ = Irq::save_and_disable();

    if PANIC_OWNER.swap(true, Ordering::AcqRel) {
        halt();
    }

    Smp::send_irq(SmpIrqTarget::AllExceptSelf, SmpIrqMessage::Stop);

    print_panic(info);
    halt();
}

fn print_panic(info: &PanicInfo<'_>) {
    panic_print(format_args!("[ShiziOS] {}", info));
    #[cfg(kaomoji)]
    panic_write_str(" ᗜ - ᗜ💢");
    panic_write_str("\r\n");
}

fn halt() -> ! {
    loop {
        core::hint::spin_loop();
    }
}
