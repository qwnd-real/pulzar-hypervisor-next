//! Monospaced text, anti-aliased, in two sizes.
//!
//! The glyphs are Noto Sans Mono rasterized ahead of time to one byte of
//! coverage per pixel, which is what keeps edges smooth without floating point
//! at run time. Every glyph of one size is the same width, so text lays out on
//! a grid of cells and a column count is all a caller needs to wrap it.

use noto_sans_mono_bitmap::{FontWeight, RasterHeight, get_raster, get_raster_width};

use crate::{Colour, Rect, Surface};

/// The sizes text is drawn in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    /// The body of a report: small enough for many lines, large enough for a
    /// photograph to read.
    Body,
    /// Headlines, in bold.
    Heading,
}

impl Size {
    /// The weight and raster height glyphs of this size come in.
    const fn raster(self) -> (FontWeight, RasterHeight) {
        match self {
            Self::Body => (FontWeight::Regular, RasterHeight::Size16),
            Self::Heading => (FontWeight::Bold, RasterHeight::Size24),
        }
    }

    /// Pixels one cell is wide.
    #[must_use]
    pub const fn cell_width(self) -> u32 {
        let (weight, height) = self.raster();
        narrow(get_raster_width(weight, height))
    }

    /// Pixels one line is tall.
    #[must_use]
    pub const fn line_height(self) -> u32 {
        let (_, height) = self.raster();
        narrow(height.val())
    }
}

/// A glyph dimension as a pixel count. Every one is a few dozen pixels.
const fn narrow(pixels: usize) -> u32 {
    let [a, b, c, d, ..] = pixels.to_le_bytes();
    u32::from_le_bytes([a, b, c, d])
}

/// What a character the font has no glyph for is drawn as.
const REPLACEMENT: char = '?';

/// Draws `text` in `size` with its top-left corner at `x`, `y`, in
/// `foreground` on `background`, and answers how many columns it took.
///
/// One line: a newline or anything else the font does not have is drawn as
/// [`REPLACEMENT`]. Whatever falls off the surface is not drawn.
pub fn draw(
    surface: &mut Surface,
    x: u32,
    y: u32,
    text: &str,
    size: Size,
    foreground: Colour,
    background: Colour,
) -> u32 {
    let (weight, height) = size.raster();
    let width = size.cell_width();
    let mut column = 0;
    for character in text.chars() {
        let left = x.saturating_add(column * width);
        if left >= surface.width() {
            break;
        }
        let glyph = get_raster(character, weight, height)
            .or_else(|| get_raster(REPLACEMENT, weight, height));
        match glyph {
            Some(glyph) => {
                for (row, coverage) in (y..).zip(glyph.raster()) {
                    for (pixel, &coverage) in (left..).zip(coverage.iter()) {
                        surface.plot(pixel, row, background.toward(foreground, coverage));
                    }
                }
            }
            None => surface.fill(
                Rect {
                    x: left,
                    y,
                    width,
                    height: size.line_height(),
                },
                background,
            ),
        }
        column += 1;
    }
    column
}

#[cfg(test)]
mod tests {
    //! Layout arithmetic, and that the sizes chosen are ones the font was
    //! built with.

    use super::Size;

    #[test]
    fn body_text_is_smaller_than_headings() {
        assert!(Size::Body.line_height() < Size::Heading.line_height());
        assert!(Size::Body.cell_width() < Size::Heading.cell_width());
        assert!(Size::Body.cell_width() > 0);
    }
}
