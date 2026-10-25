//! QR codes, for reports too long to copy out of a photograph by hand.
//!
//! One code of the largest version at the lowest error correction holds
//! [`CAPACITY`] bytes. A report longer than that is split across several
//! codes by the caller, each carrying its own part.

use qrcodegen_no_heap::{QrCode, QrCodeEcc, Version};

use crate::{Colour, Rect, Surface};

/// Bytes the largest code holds at the lowest error correction.
pub const CAPACITY: usize = 2953;

/// Modules of margin every side of a code needs to be found by a reader.
pub const QUIET_ZONE: u32 = 4;

/// Modules along one side of the largest code, its margin excluded.
pub const LARGEST: u32 = 177;

/// Bytes each of the encoder's two buffers needs for the largest code.
const BUFFER: usize = Version::MAX.buffer_len();

/// The memory encoding one code takes.
///
/// Kept by the caller rather than on the stack, because it is several pages
/// and a report may be drawn on a stack that is not much larger.
#[derive(Debug)]
pub struct Scratch {
    data: [u8; BUFFER],
    code: [u8; BUFFER],
}

impl Scratch {
    /// Zeroed buffers.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            data: [0; BUFFER],
            code: [0; BUFFER],
        }
    }
}

impl Default for Scratch {
    fn default() -> Self {
        Self::new()
    }
}

/// Why a code was not drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unencoded {
    /// More bytes than [`CAPACITY`].
    TooLong,
    /// Fewer than two pixels per module, unsuitable for camera capture.
    TooSmall,
    /// The whole symbol and its quiet zone do not fit on the surface.
    OutsideSurface,
}

/// Pixels along one side of a code of `modules` with its margin, at `scale`
/// pixels per module.
#[must_use]
pub const fn side(modules: u32, scale: u32) -> u32 {
    (modules + 2 * QUIET_ZONE) * scale
}

/// Modules along one side of the code `bytes` would be drawn as, its margin
/// excluded.
///
/// # Errors
///
/// [`Unencoded::TooLong`] for more than [`CAPACITY`] bytes.
pub fn modules(bytes: &[u8], scratch: &mut Scratch) -> Result<u32, Unencoded> {
    let code = encode(bytes, scratch)?;
    u32::try_from(code.size()).map_err(|_| Unencoded::TooLong)
}

/// Draws `bytes` as a QR code, its margin included, with the top-left corner
/// at `x`, `y` and `scale` pixels per module, and answers its side in pixels.
///
/// # Errors
///
/// [`Unencoded::TooLong`] for more than [`CAPACITY`] bytes,
/// [`Unencoded::TooSmall`] below two pixels per module, or
/// [`Unencoded::OutsideSurface`] if any part, including its quiet zone,
/// would be clipped. A refusal leaves the surface unchanged.
pub fn draw(
    surface: &mut Surface,
    x: u32,
    y: u32,
    scale: u32,
    bytes: &[u8],
    scratch: &mut Scratch,
) -> Result<u32, Unencoded> {
    if scale < 2 {
        return Err(Unencoded::TooSmall);
    }
    let code = encode(bytes, scratch)?;
    let modules = u32::try_from(code.size()).map_err(|_| Unencoded::TooLong)?;
    let total = (modules + 2 * QUIET_ZONE)
        .checked_mul(scale)
        .ok_or(Unencoded::OutsideSurface)?;
    if x.checked_add(total)
        .is_none_or(|right| right > surface.width())
        || y.checked_add(total)
            .is_none_or(|bottom| bottom > surface.height())
    {
        return Err(Unencoded::OutsideSurface);
    }
    surface.fill(
        Rect {
            x,
            y,
            width: total,
            height: total,
        },
        Colour::WHITE,
    );
    let origin = QUIET_ZONE * scale;
    for row in 0..code.size() {
        for column in 0..code.size() {
            if !code.get_module(column, row) {
                continue;
            }
            // Both coordinates are below the code's size, which is positive.
            let (Ok(column), Ok(row)) = (u32::try_from(column), u32::try_from(row)) else {
                continue;
            };
            surface.fill(
                Rect {
                    x: x + origin + column * scale,
                    y: y + origin + row * scale,
                    width: scale,
                    height: scale,
                },
                Colour::BLACK,
            );
        }
    }
    Ok(total)
}

/// `bytes` as the smallest code that holds them at the lowest error
/// correction, raised as far as it goes without growing.
///
/// # Errors
///
/// [`Unencoded::TooLong`] for more than [`CAPACITY`] bytes.
fn encode<'a>(bytes: &[u8], scratch: &'a mut Scratch) -> Result<QrCode<'a>, Unencoded> {
    if bytes.len() > CAPACITY {
        return Err(Unencoded::TooLong);
    }
    scratch.data[..bytes.len()].copy_from_slice(bytes);
    // Every check the encoder makes is met: the data fits the buffer it is
    // copied into, the version range is the whole range, and both buffers are
    // the size the largest version needs.
    QrCode::encode_binary(
        &mut scratch.data,
        bytes.len(),
        &mut scratch.code,
        QrCodeEcc::Low,
        Version::MIN,
        Version::MAX,
        None,
        true,
    )
    .map_err(|_| Unencoded::TooLong)
}

#[cfg(test)]
mod tests {
    //! Sizes, against the standard's numbers.

    use super::{LARGEST, QUIET_ZONE, side};

    #[test]
    fn the_largest_code_with_its_margin_is_185_modules() {
        assert_eq!(side(LARGEST, 1), 185);
        assert_eq!(side(21, 3), (21 + 2 * QUIET_ZONE) * 3);
    }
}
