//! Full-symbol bounds and pixel encodings for every supported framebuffer.

use core::ptr::NonNull;

use display::{
    Colour, Depth, Format, Order, Surface,
    qr::{self, Scratch, Unencoded},
};

#[test]
fn the_existing_binary_capacity_is_an_exact_ceiling() {
    let mut scratch = Scratch::new();
    assert_eq!(
        qr::modules(&[0xA5; qr::CAPACITY], &mut scratch),
        Ok(qr::LARGEST)
    );
    assert_eq!(
        qr::modules(&[0xA5; qr::CAPACITY + 1], &mut scratch),
        Err(Unencoded::TooLong)
    );
}

#[test]
fn refused_codes_never_touch_pixels() {
    let format = Format {
        depth: Depth::Bits8,
        order: Order::BlueLow,
    };
    let mut memory = vec![0xA5A5_A5A5_u32; 100 * 100];
    let base = NonNull::new(memory.as_mut_ptr().cast::<u8>()).unwrap();
    // SAFETY: the aligned vector backs all 100 rows, remains allocated, and
    // is not written by anything but this surface until it is dropped.
    let mut surface = unsafe { Surface::new(base, 100, 100, 400, format) }.unwrap();
    let mut scratch = Scratch::new();
    assert_eq!(
        qr::draw(&mut surface, 0, 0, 1, b"x", &mut scratch),
        Err(Unencoded::TooSmall)
    );
    for (x, y, scale) in [(99, 0, 2), (0, 99, 2), (u32::MAX, 0, 2), (0, 0, u32::MAX)] {
        assert_eq!(
            qr::draw(&mut surface, x, y, scale, b"x", &mut scratch),
            Err(Unencoded::OutsideSurface)
        );
    }
    assert_eq!(
        qr::draw(&mut surface, 0, 0, 2, &[0; qr::CAPACITY + 1], &mut scratch),
        Err(Unencoded::TooLong)
    );
    assert!(memory.iter().all(|&pixel| pixel == 0xA5A5_A5A5));
}

#[test]
fn every_depth_and_channel_order_preserves_black_white_and_quiet_zones() {
    for depth in [Depth::Bits8, Depth::Bits10, Depth::Unorm16, Depth::Half] {
        for order in [Order::BlueLow, Order::RedLow] {
            let format = Format { depth, order };
            let mut scratch = Scratch::new();
            let modules = qr::modules(b"pulzar QR fixture", &mut scratch).unwrap();
            let scale = 2;
            let side = qr::side(modules, scale);
            let pitch = (side * format.bytes()).next_multiple_of(8);
            let mut memory = vec![0_u64; usize::try_from(pitch * side / 8).unwrap()];
            let base = NonNull::new(memory.as_mut_ptr().cast::<u8>()).unwrap();
            // SAFETY: the aligned vector backs every padded row and outlives
            // the surface; no other writer touches it while drawing.
            let mut surface = unsafe { Surface::new(base, side, side, pitch, format) }.unwrap();
            assert_eq!(
                qr::draw(
                    &mut surface,
                    0,
                    0,
                    scale,
                    b"pulzar QR fixture",
                    &mut scratch
                ),
                Ok(side)
            );
            let quiet = qr::QUIET_ZONE * scale;
            for y in 0..side {
                for x in 0..side {
                    let offset = usize::try_from(y * pitch + x * format.bytes()).unwrap();
                    let stored = memory[offset / 8];
                    let pixel = if format.bytes() == 4 {
                        (stored >> ((offset % 8) * 8)) & u64::from(u32::MAX)
                    } else {
                        stored
                    };
                    let black = format.encode(Colour::BLACK);
                    let white = format.encode(Colour::WHITE);
                    assert!(pixel == black || pixel == white);
                    if x < quiet || y < quiet || x >= side - quiet || y >= side - quiet {
                        assert_eq!(pixel, white);
                    }
                    if x == quiet && y == quiet {
                        assert_eq!(pixel, black);
                    }
                }
            }
        }
    }
}
