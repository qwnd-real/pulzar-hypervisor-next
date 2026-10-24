//! Screens the hypervisor can take over when it has something to say.
//!
//! Pulzar has no display of its own once its guest is running: the guest's
//! graphics driver owns the controller and scans out whatever it likes, in a
//! tiled and compressed layout only that driver understands. A machine with
//! no serial port has nowhere else to report a failure, so a driver here knows
//! just enough about one family of display controllers to point what it scans
//! out at plain linear memory the hypervisor can draw into.
//!
//! # Shape
//!
//! - [`Screen`] is what such a driver implements: [`Screen::prepare`] works out
//!   where it can draw and hands back [`Surface`]s, and [`Screen::show`] makes
//!   what was drawn visible.
//! - [`Surface`] is linear pixel memory in one of the [`Format`]s a controller
//!   may already be scanning out, so a driver never has to reprogram the colour
//!   pipeline behind the memory.
//! - [`text`] draws anti-aliased monospaced text, and [`qr`] draws QR codes.
//!
//! # Where this runs
//!
//! On a machine that has stopped. Nothing here allocates, takes a lock or
//! panics on any input the caller can give it: the QR encoder's own checks are
//! met before it is called, and every coordinate is clipped to its surface.

#![no_std]

pub mod qr;
pub mod text;

use core::{
    fmt::{self, Display, Formatter},
    ptr::NonNull,
};

/// How many surfaces one screen can hand back: one for each image a
/// controller scans out, which is one per display attached to it.
pub const MAX_SURFACES: usize = 8;

/// A display a report can be drawn on.
///
/// Both methods run on the one processor still running, with every other
/// processor stopped wherever it was. They must not allocate, block or take a
/// lock another processor could be holding.
pub trait Screen: Send + Sync {
    /// What this screen is, for the report.
    fn name(&self) -> &'static str;

    /// Takes the display over and adds a surface to `surfaces` for every
    /// image it scans out, without yet changing what is shown.
    ///
    /// # Errors
    ///
    /// A [`Refusal`] saying why nothing can be drawn here.
    fn prepare(&self, surfaces: &mut Surfaces) -> Result<(), Refusal>;

    /// Makes the surfaces [`Screen::prepare`] handed back what the display
    /// shows.
    ///
    /// # Errors
    ///
    /// A [`Refusal`] saying why the display could not be switched over.
    fn show(&self) -> Result<(), Refusal>;
}

/// Why a screen cannot be drawn on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refusal(pub &'static str);

impl Display for Refusal {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0)
    }
}

/// A colour, as eight bits of each channel in the display's own encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colour {
    /// Red.
    pub red: u8,
    /// Green.
    pub green: u8,
    /// Blue.
    pub blue: u8,
}

impl Colour {
    /// Black.
    pub const BLACK: Self = Self::new(0, 0, 0);
    /// White.
    pub const WHITE: Self = Self::new(0xFF, 0xFF, 0xFF);

    /// The colour with these channels.
    #[must_use]
    pub const fn new(red: u8, green: u8, blue: u8) -> Self {
        Self { red, green, blue }
    }

    /// The colour `coverage` of the way from `self` to `toward`, where 255
    /// is all the way: what an anti-aliased edge is drawn in.
    #[must_use]
    pub const fn toward(self, toward: Self, coverage: u8) -> Self {
        Self {
            red: mix(self.red, toward.red, coverage),
            green: mix(self.green, toward.green, coverage),
            blue: mix(self.blue, toward.blue, coverage),
        }
    }
}

/// One channel `coverage` of the way from `from` to `to`.
const fn mix(from: u8, to: u8, coverage: u8) -> u8 {
    let (from, to, coverage) = (from as u32, to as u32, coverage as u32);
    let mixed = (from * (CHANNEL_MAX - coverage) + to * coverage) / CHANNEL_MAX;
    // The weighted mean of two channels is a channel.
    let [low, ..] = mixed.to_le_bytes();
    low
}

/// The largest value of an eight-bit channel.
const CHANNEL_MAX: u32 = 0xFF;

/// How a channel's value is stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    /// Eight bits per channel, four bytes per pixel.
    Bits8,
    /// Ten bits per channel and two of alpha, four bytes per pixel.
    Bits10,
    /// Sixteen-bit unsigned normalized channels, eight bytes per pixel.
    Unorm16,
    /// Sixteen-bit floating-point channels, eight bytes per pixel, one
    /// meaning the reference white.
    Half,
}

/// Which end of the pixel red is stored at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// Blue in the lowest channel, red in the third: `ARGB`.
    BlueLow,
    /// Red in the lowest channel, blue in the third: `ABGR`.
    RedLow,
}

/// How a pixel is laid out in memory, little-endian, alpha in the highest
/// channel and always opaque.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    /// How each channel is stored.
    pub depth: Depth,
    /// Which channel is stored lowest.
    pub order: Order,
}

impl Format {
    /// Bytes one pixel occupies.
    #[must_use]
    pub const fn bytes(self) -> u32 {
        match self.depth {
            Depth::Bits8 | Depth::Bits10 => 4,
            Depth::Unorm16 | Depth::Half => 8,
        }
    }

    /// `colour` as the bits a pixel holds.
    #[must_use]
    pub const fn encode(self, colour: Colour) -> u64 {
        let (low, high) = match self.order {
            Order::BlueLow => (colour.blue, colour.red),
            Order::RedLow => (colour.red, colour.blue),
        };
        let (low, green, high) = (low, colour.green, high);
        match self.depth {
            Depth::Bits8 => pack([widen8(low), widen8(green), widen8(high)], 8, ALPHA8),
            Depth::Bits10 => pack([widen10(low), widen10(green), widen10(high)], 10, ALPHA10),
            Depth::Unorm16 => pack([widen16(low), widen16(green), widen16(high)], 16, ALPHA16),
            Depth::Half => pack([half(low), half(green), half(high)], 16, HALF_ONE),
        }
    }
}

impl Display for Format {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        let order = match self.order {
            Order::BlueLow => "argb",
            Order::RedLow => "abgr",
        };
        let depth = match self.depth {
            Depth::Bits8 => "8888",
            Depth::Bits10 => "2101010",
            Depth::Unorm16 => "16161616",
            Depth::Half => "16161616f",
        };
        write!(formatter, "{order}{depth}")
    }
}

/// Three channels of `bits` each, lowest first, and `alpha` above them.
const fn pack(channels: [u64; 3], bits: u32, alpha: u64) -> u64 {
    channels[0] | (channels[1] << bits) | (channels[2] << (2 * bits)) | (alpha << (3 * bits))
}

/// An opaque alpha channel of eight bits.
const ALPHA8: u64 = 0xFF;
/// An opaque alpha channel of two bits.
const ALPHA10: u64 = 0b11;
/// An opaque alpha channel of sixteen bits.
const ALPHA16: u64 = 0xFFFF;
/// One, as a half-precision float: an opaque alpha, and the reference white.
const HALF_ONE: u64 = 0x3C00;

/// An eight-bit channel as eight bits.
const fn widen8(value: u8) -> u64 {
    value as u64
}

/// An eight-bit channel as ten, by repeating its top bits below it.
const fn widen10(value: u8) -> u64 {
    let value = value as u64;
    (value << 2) | (value >> 6)
}

/// An eight-bit channel as sixteen, by repeating it.
const fn widen16(value: u8) -> u64 {
    let value = value as u64;
    (value << 8) | value
}

/// An eight-bit channel as the half-precision float of the same fraction of
/// one.
///
/// Integer arithmetic only, because the image is built without floating point.
/// The fraction is taken to twenty-four bits, its leading bit sets the
/// exponent and the ten bits below that are the mantissa, truncated.
const fn half(value: u8) -> u64 {
    if value == 0 {
        return 0;
    }
    let scaled = ((value as u64) << FRACTION_BITS) / CHANNEL_MAX as u64;
    // The leading bit of a nonzero value below 2^25.
    let leading = u64::BITS - 1 - scaled.leading_zeros();
    let exponent = leading as u64 + HALF_BIAS - FRACTION_BITS as u64;
    let mantissa = (scaled << HALF_MANTISSA_BITS >> leading) & HALF_MANTISSA_MASK;
    (exponent << HALF_MANTISSA_BITS) | mantissa
}

/// Fractional bits a channel is scaled to before it is turned into a float.
const FRACTION_BITS: u32 = 24;
/// The exponent bias of a half-precision float.
const HALF_BIAS: u64 = 15;
/// Mantissa bits of a half-precision float.
const HALF_MANTISSA_BITS: u32 = 10;
/// The mantissa of a half-precision float.
const HALF_MANTISSA_MASK: u64 = (1 << HALF_MANTISSA_BITS) - 1;

/// A rectangle of a surface, in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    /// Leftmost column.
    pub x: u32,
    /// Topmost row.
    pub y: u32,
    /// Columns.
    pub width: u32,
    /// Rows.
    pub height: u32,
}

/// Linear pixel memory a screen scans out.
///
/// Stores go through volatile writes: the memory is a device's, and what it
/// holds is read by the display engine rather than by anything the compiler
/// can see.
#[derive(Debug)]
pub struct Surface {
    base: NonNull<u8>,
    width: u32,
    height: u32,
    pitch: u32,
    format: Format,
}

// SAFETY: a surface is memory its creator vouched no one else writes, so the
// processor holding it may be any processor.
unsafe impl Send for Surface {}

impl Surface {
    /// Linear memory at `base`, `width` by `height` pixels in `format`, each
    /// row `pitch` bytes after the one before.
    ///
    /// `None` if a row of `width` pixels does not fit in `pitch` bytes, if the
    /// pitch or the base is not aligned to a pixel, or if the extent does not
    /// fit in an address.
    ///
    /// # Safety
    ///
    /// `pitch * height` bytes from `base` must be mapped writable, must stay so
    /// for as long as the surface exists, and must not be written by anything
    /// else meanwhile.
    #[must_use]
    pub unsafe fn new(
        base: NonNull<u8>,
        width: u32,
        height: u32,
        pitch: u32,
        format: Format,
    ) -> Option<Self> {
        let bytes = format.bytes();
        let fits = u64::from(width) * u64::from(bytes) <= u64::from(pitch);
        let aligned =
            pitch.is_multiple_of(bytes) && base.addr().get().is_multiple_of(bytes as usize);
        let extent = usize::try_from(u64::from(pitch) * u64::from(height)).ok()?;
        base.addr().get().checked_add(extent)?;
        (fits && aligned).then_some(Self {
            base,
            width,
            height,
            pitch,
            format,
        })
    }

    /// Columns.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Rows.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// The pixel layout.
    #[must_use]
    pub const fn format(&self) -> Format {
        self.format
    }

    /// Paints every pixel of `rect` that lies on the surface.
    pub fn fill(&mut self, rect: Rect, colour: Colour) {
        let bits = self.format.encode(colour);
        let right = rect.x.saturating_add(rect.width).min(self.width);
        let bottom = rect.y.saturating_add(rect.height).min(self.height);
        for y in rect.y..bottom {
            for x in rect.x..right {
                self.store(x, y, bits);
            }
        }
    }

    /// Paints the pixel at `x`, `y`, if it lies on the surface.
    pub fn plot(&mut self, x: u32, y: u32, colour: Colour) {
        if x < self.width && y < self.height {
            self.store(x, y, self.format.encode(colour));
        }
    }

    /// Writes `bits` into the pixel at `x`, `y`, which the caller checked lies
    /// on the surface.
    #[expect(
        clippy::cast_ptr_alignment,
        reason = "`new` refuses a base or pitch not aligned to a pixel"
    )]
    fn store(&mut self, x: u32, y: u32, bits: u64) {
        let offset =
            u64::from(y) * u64::from(self.pitch) + u64::from(x) * u64::from(self.format.bytes());
        // `new` proved the whole extent fits in an address, and the pixel is
        // inside it.
        let Ok(offset) = usize::try_from(offset) else {
            return;
        };
        // SAFETY: `x` and `y` are on the surface, so the pixel lies inside the
        // `pitch * height` bytes `new`'s caller vouched for; `new` checked the
        // base and the pitch are aligned to a pixel, so the store is aligned.
        unsafe {
            let pixel = self.base.as_ptr().add(offset);
            match self.format.bytes() {
                4 => pixel.cast::<u32>().write_volatile(low_word(bits)),
                _ => pixel.cast::<u64>().write_volatile(bits),
            }
        }
    }
}

/// The low four bytes of a pixel's bits, which is the whole of a four-byte
/// pixel.
const fn low_word(bits: u64) -> u32 {
    let [a, b, c, d, ..] = bits.to_le_bytes();
    u32::from_le_bytes([a, b, c, d])
}

/// The surfaces a screen handed back, up to [`MAX_SURFACES`].
#[derive(Debug, Default)]
pub struct Surfaces {
    list: [Option<Surface>; MAX_SURFACES],
}

impl Surfaces {
    /// None yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            list: [const { None }; MAX_SURFACES],
        }
    }

    /// Adds `surface`, answering whether there was room for it.
    pub fn push(&mut self, surface: Surface) -> bool {
        match self.list.iter_mut().find(|slot| slot.is_none()) {
            Some(slot) => {
                *slot = Some(surface);
                true
            }
            None => false,
        }
    }

    /// Every surface handed back.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Surface> {
        self.list.iter_mut().flatten()
    }

    /// Whether none was handed back.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.list.iter().all(Option::is_none)
    }
}

#[cfg(test)]
mod tests {
    //! The encodings, checked against the values the formats define.

    use super::{Colour, Depth, Format, Order, half};

    #[test]
    fn white_and_black_are_the_ends_of_every_encoding() {
        let argb = Format {
            depth: Depth::Bits8,
            order: Order::BlueLow,
        };
        assert_eq!(argb.encode(Colour::WHITE), 0xFFFF_FFFF);
        assert_eq!(argb.encode(Colour::BLACK), 0xFF00_0000);
        let deep = Format {
            depth: Depth::Bits10,
            order: Order::RedLow,
        };
        assert_eq!(deep.encode(Colour::WHITE), 0xFFFF_FFFF);
        let float = Format {
            depth: Depth::Half,
            order: Order::RedLow,
        };
        assert_eq!(float.encode(Colour::WHITE), 0x3C00_3C00_3C00_3C00);
        assert_eq!(float.encode(Colour::BLACK), 0x3C00_0000_0000_0000);
    }

    #[test]
    fn the_order_says_which_end_red_is_at() {
        let red = Colour::new(0xFF, 0, 0);
        let argb = Format {
            depth: Depth::Bits8,
            order: Order::BlueLow,
        };
        let abgr = Format {
            depth: Depth::Bits8,
            order: Order::RedLow,
        };
        assert_eq!(argb.encode(red), 0xFFFF_0000);
        assert_eq!(abgr.encode(red), 0xFF00_00FF);
    }

    #[test]
    fn half_floats_are_the_fraction_of_one() {
        assert_eq!(half(0xFF), 0x3C00);
        // One half, exactly representable after truncation of 128/255.
        assert_eq!(half(0x80) >> 10, 14);
        assert!(half(1) > 0 && half(1) < 0x3C00);
    }

    #[test]
    fn mixing_reaches_both_ends() {
        let grey = Colour::BLACK.toward(Colour::WHITE, 0x80);
        assert_eq!(Colour::BLACK.toward(Colour::WHITE, 0), Colour::BLACK);
        assert_eq!(Colour::BLACK.toward(Colour::WHITE, 0xFF), Colour::WHITE);
        assert_eq!(grey, Colour::new(0x80, 0x80, 0x80));
    }
}
