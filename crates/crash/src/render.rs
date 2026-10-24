//! Laying the report out on a surface: the cause in a band across the top,
//! the text down the left, and down the right the codes that carry all of it.
//!
//! The text is cut off where the surface ends; the codes are not, because they
//! are the copy meant to leave the machine. Each starts with a line saying
//! which part of how many it is, so that read in any order they can be put
//! back together.

use core::fmt::Write;

use display::{
    Colour, Rect, Surface,
    qr::{self, Scratch},
    text::{self, Size},
};

use crate::buffer::Buffer;

/// Bytes of report each code carries after its header line.
pub(crate) const BODY_BYTES: usize = 984;

/// Bytes of the header line each code starts with, at most: `PULZAR 12/12`.
const HEADER_BYTES: usize = 16;

/// Bytes of one code, its header included.
pub(crate) const CODE_BYTES: usize = HEADER_BYTES + BODY_BYTES;

/// Codes a report is split across, at most.
pub(crate) const MAX_CODES: usize = 12;

/// Bytes of report the codes can carry.
pub(crate) const REPORT_BYTES: usize = BODY_BYTES * MAX_CODES;

/// Pixels between anything and the surface's edge, and between codes.
const MARGIN: u32 = 16;

/// Pixels per module tried, largest first. Fewer than two is not reliably
/// read off a screen by a camera.
const SCALES: [u32; 3] = [4, 3, 2];

/// Columns of text the codes leave at least, when the right half of the
/// surface is not enough for them.
const MIN_TEXT_COLUMNS: u32 = 48;

/// Bytes of the line saying the codes did not all fit.
const NOTE_BYTES: usize = 96;

/// Behind everything.
const BACKGROUND: Colour = Colour::new(0x0B, 0x1A, 0x3A);

/// The band the cause is written in.
const BAND: Colour = Colour::new(0xB0, 0x10, 0x10);

/// Text.
const FOREGROUND: Colour = Colour::WHITE;

/// Where the codes went.
#[derive(Clone, Copy, Debug)]
struct Column {
    /// The column's left edge.
    left: u32,
    /// Codes drawn.
    shown: u32,
    /// Codes the report takes.
    count: u32,
}

/// What drawing a report needs besides the surface: the encoder's memory and
/// one code's bytes.
pub(crate) struct Canvas {
    /// The encoder's buffers.
    qr: Scratch,
    /// One code: its header line and its part of the report.
    code: [u8; CODE_BYTES],
}

impl Canvas {
    /// Nothing drawn yet.
    pub(crate) const fn new() -> Self {
        Self {
            qr: Scratch::new(),
            code: [0; CODE_BYTES],
        }
    }

    /// Draws `report` over all of `surface`.
    pub(crate) fn draw(&mut self, surface: &mut Surface, report: &str) {
        let (width, height) = (surface.width(), surface.height());
        surface.fill(
            Rect {
                x: 0,
                y: 0,
                width,
                height,
            },
            BACKGROUND,
        );
        let mut lines = report.lines();
        let band = Size::Heading.line_height() + MARGIN;
        surface.fill(
            Rect {
                x: 0,
                y: 0,
                width,
                height: band,
            },
            BAND,
        );
        text::draw(
            surface,
            MARGIN,
            MARGIN / 2,
            lines.next().unwrap_or_default(),
            Size::Heading,
            FOREGROUND,
            BAND,
        );
        let top = band + MARGIN;
        let column = self.codes(surface, report, top);
        let text_right = column.map_or(width, |column| column.left.saturating_sub(MARGIN));
        let mut note = Buffer::<NOTE_BYTES>::new();
        match column {
            Some(column) if column.shown < column.count => {
                let _ = write!(
                    note,
                    "only {} of {} codes fit this screen: the rest is in the text",
                    column.shown, column.count
                );
            }
            Some(_) => {}
            None => {
                let _ = write!(note, "no code fits this screen: the report is in the text");
            }
        }
        let note = Some(note.text()).filter(|note| !note.is_empty());
        Self::text(surface, note.into_iter().chain(lines), top, text_right);
    }

    /// Draws the codes carrying `report` against the right edge, from `top`
    /// down, and answers where the column they take starts and how many it
    /// holds — or nothing, if none could be drawn.
    ///
    /// The right half of the surface first, at the largest scale that holds
    /// every code; failing that, as much of the width as leaves the text
    /// [`MIN_TEXT_COLUMNS`]; failing that too, as many codes as fit there at
    /// the smallest scale.
    fn codes(&mut self, surface: &mut Surface, report: &str, top: u32) -> Option<Column> {
        let bytes = report.as_bytes();
        let count = u32::try_from(bytes.len().div_ceil(BODY_BYTES).clamp(1, MAX_CODES)).ok()?;
        let parts = usize::try_from(count).ok()?;
        // The first code is the largest, so every other fits where it fits.
        let modules = qr::modules(part(&mut self.code, bytes, 0, parts), &mut self.qr).ok()?;
        let widths = [
            surface.width() / 2,
            surface
                .width()
                .saturating_sub(MIN_TEXT_COLUMNS * Size::Body.cell_width() + MARGIN),
        ];
        let area_height = surface.height().saturating_sub(top + MARGIN);
        let mut chosen = None;
        'search: for width in widths {
            let area_width = width.saturating_sub(MARGIN);
            for scale in SCALES {
                let pitch = qr::side(modules, scale) + MARGIN;
                let columns = (area_width + MARGIN) / pitch;
                let room = columns * ((area_height + MARGIN) / pitch);
                chosen = Some((scale, pitch, columns, room));
                if room >= count {
                    break 'search;
                }
            }
        }
        let (scale, pitch, columns, room) = chosen?;
        let left = surface.width().checked_sub(columns * pitch)?;
        let mut shown = 0;
        for index in 0..room.min(count) {
            let code = part(&mut self.code, bytes, usize::try_from(index).ok()?, parts);
            let drawn = qr::draw(
                surface,
                left + index % columns * pitch,
                top + index / columns * pitch,
                scale,
                code,
                &mut self.qr,
            );
            shown += u32::from(drawn.is_ok());
        }
        (shown > 0).then_some(Column { left, shown, count })
    }

    /// Draws `lines` from `top` down between the left margin and `right`,
    /// wrapping each at the width there is, until the surface runs out.
    fn text<'a>(surface: &mut Surface, lines: impl Iterator<Item = &'a str>, top: u32, right: u32) {
        let size = Size::Body;
        let columns = right.saturating_sub(MARGIN) / size.cell_width();
        let Ok(columns) = usize::try_from(columns) else {
            return;
        };
        if columns == 0 {
            return;
        }
        let mut y = top;
        for line in lines {
            let mut rest = line;
            loop {
                if y + size.line_height() > surface.height() {
                    return;
                }
                let cut = rest
                    .char_indices()
                    .nth(columns)
                    .map_or(rest.len(), |(at, _)| at);
                let (shown, after) = rest.split_at(cut);
                text::draw(surface, MARGIN, y, shown, size, FOREGROUND, BACKGROUND);
                y += size.line_height();
                rest = after;
                if rest.is_empty() {
                    break;
                }
            }
        }
    }
}

/// Part `index` of `count` of `bytes`, after its header line, written into
/// `code`.
///
/// Cut on byte counts, not characters: the codes carry bytes, and put back
/// together in order they are the report exactly.
fn part<'a>(code: &'a mut [u8; CODE_BYTES], bytes: &[u8], index: usize, count: usize) -> &'a [u8] {
    let mut header = Buffer::<HEADER_BYTES>::new();
    // A buffer never fails a write, and the header fits.
    let _ = writeln!(header, "PULZAR {}/{}", index + 1, count);
    let header = header.text().as_bytes();
    let start = (index * BODY_BYTES).min(bytes.len());
    let end = (start + BODY_BYTES).min(bytes.len());
    let body = &bytes[start..end];
    code[..header.len()].copy_from_slice(header);
    code[header.len()..header.len() + body.len()].copy_from_slice(body);
    &code[..header.len() + body.len()]
}

#[cfg(test)]
mod tests {
    //! Splitting a report across codes, and laying one out on a screen.

    use alloc::{boxed::Box, string::String, vec, vec::Vec};
    use core::{fmt::Write, ptr::NonNull};

    use display::{Depth, Format, Order, Surface};

    use super::{BODY_BYTES, CODE_BYTES, Canvas, Column, MAX_CODES, REPORT_BYTES, part};

    /// A report of `bytes` bytes, lines of hex with a character that takes
    /// more than one byte now and then.
    fn report(bytes: usize) -> String {
        let mut text = String::new();
        let mut line = 0_u64;
        while text.len() < bytes {
            let _ = writeln!(text, "#{line} rip {:#x} \u{e9}", line * 0x1234_5678);
            line += 1;
        }
        while text.len() > bytes {
            text.pop();
        }
        text
    }

    #[test]
    fn parts_put_back_together_are_the_report() {
        let text = report(BODY_BYTES * 3 + 17);
        let count = text.len().div_ceil(BODY_BYTES);
        let mut code = [0; CODE_BYTES];
        let mut joined = Vec::new();
        for index in 0..count {
            let part = part(&mut code, text.as_bytes(), index, count);
            let header = part
                .iter()
                .position(|&byte| byte == b'\n')
                .expect("a header line");
            assert_eq!(
                &part[..header],
                alloc::format!("PULZAR {}/{count}", index + 1).as_bytes()
            );
            joined.extend_from_slice(&part[header + 1..]);
        }
        assert_eq!(joined, text.as_bytes());
    }

    /// Lays a report of `bytes` out on a `width` by `height` surface, and
    /// answers where the codes went.
    fn lay_out(width: u32, height: u32, bytes: usize) -> Option<Column> {
        let format = Format {
            depth: Depth::Bits8,
            order: Order::BlueLow,
        };
        let pixels = usize::try_from(width * height).expect("a small surface");
        let mut memory = vec![0_u32; pixels];
        let base = NonNull::new(memory.as_mut_ptr().cast::<u8>()).expect("a vector's buffer");
        // SAFETY: the vector is `pitch * height` bytes, outlives the surface,
        // and is not touched while the surface exists.
        let mut surface = unsafe { Surface::new(base, width, height, width * 4, format) }
            .expect("an aligned surface");
        let text = report(bytes);
        let mut canvas = Box::new(Canvas::new());
        canvas.draw(&mut surface, &text);
        canvas.codes(&mut surface, &text, 64)
    }

    #[test]
    fn a_full_report_fits_beside_the_text_at_1080p() {
        let column = lay_out(1920, 1080, REPORT_BYTES).expect("codes drawn");
        assert!(column.left >= 1920 / 2, "codes kept to the right half");
        assert_eq!(column.count, u32::try_from(MAX_CODES).expect("a few codes"));
        assert_eq!(column.shown, column.count, "every code shown");
    }

    #[test]
    fn a_small_screen_gives_the_codes_more_of_its_width() {
        let column = lay_out(1280, 720, REPORT_BYTES).expect("codes drawn");
        assert!(
            column.left < 1280 / 2,
            "codes take more than the right half"
        );
        assert!(column.shown < column.count, "not every code fits 720 rows");
        let column = lay_out(1280, 720, BODY_BYTES * 4).expect("codes drawn");
        assert_eq!(column.shown, column.count, "a short report fits");
    }

    #[test]
    fn a_large_screen_shows_every_code() {
        let column = lay_out(3840, 2160, REPORT_BYTES).expect("codes drawn");
        assert_eq!(column.shown, column.count);
        assert!(column.left >= 3840 / 2);
    }
}
