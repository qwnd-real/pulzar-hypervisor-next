//! Controller takeover is single-shot; subsequent pages reuse its surfaces.

use alloc::{boxed::Box, sync::Arc, vec, vec::Vec};
use core::{
    ptr::NonNull,
    sync::atomic::{AtomicUsize, Ordering},
};

use display::{Depth, Format, Order, Refusal, Screen, Surface, Surfaces};
use spin::Mutex;

use crate::{
    Output,
    render::{Canvas, Presentation},
};

struct Controller {
    prepares: Arc<AtomicUsize>,
    shows: Arc<AtomicUsize>,
    pixels: Mutex<Vec<u64>>,
}

impl Screen for Controller {
    fn name(&self) -> &'static str {
        "host fixture"
    }

    fn prepare(&self, surfaces: &mut Surfaces) -> Result<(), Refusal> {
        assert_eq!(self.prepares.fetch_add(1, Ordering::Relaxed), 0);
        let mut pixels = self.pixels.lock();
        let base = NonNull::new(pixels.as_mut_ptr().cast::<u8>()).unwrap();
        // SAFETY: the vector stays owned by the controller for the entire
        // presentation; prepare runs once and no other code writes its pixels.
        let surface = unsafe {
            Surface::new(
                base,
                1280,
                720,
                1280 * 8,
                Format {
                    depth: Depth::Unorm16,
                    order: Order::RedLow,
                },
            )
        }
        .unwrap();
        assert!(surfaces.push(surface));
        Ok(())
    }

    fn show(&self) -> Result<(), Refusal> {
        assert_eq!(self.shows.fetch_add(1, Ordering::Relaxed), 0);
        Ok(())
    }
}

#[test]
fn repeated_rotation_does_not_prepare_or_program_the_controller_again() {
    let prepares = Arc::new(AtomicUsize::new(0));
    let shows = Arc::new(AtomicUsize::new(0));
    let controller = Controller {
        prepares: Arc::clone(&prepares),
        shows: Arc::clone(&shows),
        pixels: Mutex::new(vec![0; 1280 * 720]),
    };
    let mut output = Output::new(Box::new(controller));
    let report = "immutable captured report\n".repeat(240);
    let presentation = Presentation::new(&report, "curated summary", 1, false);
    let mut canvas = Box::new(Canvas::new());
    output.prepare(&presentation, &mut canvas);
    assert!(output.rotating());
    for _ in 0..20 {
        output.draw(&presentation, &mut canvas);
    }
    assert_eq!(prepares.load(Ordering::Relaxed), 1);
    assert_eq!(shows.load(Ordering::Relaxed), 1);
    assert_eq!(output.turn, 21);
    assert!(output.rotating());
}
