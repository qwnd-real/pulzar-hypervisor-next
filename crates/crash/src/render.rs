//! QR-first pages over immutable crash captures.
//!
//! A roomy surface keeps one summary stationary beside numbered detail
//! codes. A smaller surface cycles through complete summary and detail
//! parts instead. Every packet identifies its stream, byte offset, order
//! and CRC-32/ISO-HDLC checksums; joining bodies by offset reproduces the
//! captured bytes, including any explicit truncation marker.

use core::fmt::{self, Write};

use crc::{CRC_32_ISO_HDLC, Crc};
use display::{
    Colour, Rect, Surface,
    qr::{self, Scratch},
    text::{self, Size},
};

use crate::buffer::Buffer;

/// Static report storage, including its reserved truncation marker.
///
/// A synthetic maximum-width fixture with sixteen transition rings,
/// independently retained events and flight histories exceeds 512 KiB.
pub(crate) const REPORT_BYTES: usize = 768 * 1024;
/// Reserved packet-header space, including the formatter's overflow marker.
const HEADER_BYTES: usize = 192;
/// The largest summary body, leaving room for its packet envelope.
pub(crate) const SUMMARY_BYTES: usize = qr::CAPACITY - HEADER_BYTES;
/// Detail bytes per code on a normal surface, before its packet envelope.
const BODY_BYTES: usize = 984;
/// Quiet-space separation of panels and the surface edge.
const MARGIN: u32 = 16;
/// Space for the short cause, image and paging instructions.
const TOP: u32 = 104;
/// One readable label above each code.
const LABEL: u32 = 24;
/// Camera-readable module width.
const MIN_SCALE: u32 = 2;
/// Preferred minimum before adding a second detail row or column.
const DETAIL_SCALE: u32 = 3;
/// Background behind text and between code quiet zones.
const BACKGROUND: Colour = Colour::new(0x0B, 0x1A, 0x3A);
/// The running machine's capture is identified by timestamp and report CRC.
const CRC: Crc<u32> = Crc::<u32>::new(&CRC_32_ISO_HDLC);

/// Immutable bytes shared by every surface and every rotation.
pub(crate) struct Presentation<'a> {
    report: Stream<'a>,
    summary: Stream<'a>,
    id: u64,
    incomplete: bool,
}

impl<'a> Presentation<'a> {
    /// Checksums the captures once, before any pagination.
    pub(crate) fn new(report: &'a str, summary: &'a str, id: u64, incomplete: bool) -> Self {
        Self {
            report: Stream::new(report.as_bytes()),
            summary: Stream::new(summary.as_bytes()),
            id,
            incomplete,
        }
    }

    /// The capture selected by a packet's kind.
    fn stream(&self, kind: Kind) -> &Stream<'a> {
        match kind {
            Kind::Summary => &self.summary,
            Kind::Detail => &self.report,
        }
    }
}

/// One checksummed byte stream, split without interpreting UTF-8 boundaries.
struct Stream<'a> {
    bytes: &'a [u8],
    crc: u32,
}

impl<'a> Stream<'a> {
    /// A content checksum, not an authenticity claim.
    fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            crc: CRC.checksum(bytes),
        }
    }
}

/// Which independent stream this packet belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Summary,
    Detail,
}

impl Kind {
    /// Stable packet tag and human-readable label.
    const fn name(self) -> &'static str {
        match self {
            Self::Summary => "SUMMARY",
            Self::Detail => "DETAIL",
        }
    }
}

/// A complete code's cell, including its label and quiet zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cell {
    rect: Rect,
    scale: u32,
}

impl Cell {
    /// The largest integer scale for this cell, or no readable code.
    fn new(rect: Rect, modules: u32) -> Option<Self> {
        let side = rect.width.min(rect.height.saturating_sub(LABEL));
        let scale = side / qr::side(modules, 1);
        (scale >= MIN_SCALE).then_some(Self { rect, scale })
    }
}

/// A layout computed once for one retained surface.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Layout {
    summary: Cell,
    detail: Cell,
    columns: u32,
    rows: u32,
    summary_body: usize,
    detail_body: usize,
    summary_parts: usize,
    detail_parts: usize,
    pages: usize,
    stationary: bool,
}

impl Layout {
    /// Pages in one complete repeating cycle.
    pub(crate) const fn pages(self) -> usize {
        self.pages
    }

    /// The detail cell at a grid position.
    fn detail_cell(self, position: u32) -> Cell {
        let mut cell = self.detail;
        cell.rect.x += position % self.columns * (cell.rect.width + MARGIN);
        cell.rect.y += position / self.columns * (cell.rect.height + MARGIN);
        cell
    }
}

/// A preparation or drawing failure; never substituted with a clipped code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// The complete code cannot fit at two pixels per module.
    ScreenTooSmall,
    /// A packet header or index violated the checked envelope.
    Packet,
    /// The encoder or complete-symbol bounds check rejected the code.
    Qr(qr::Unencoded),
}

impl From<fmt::Error> for Refusal {
    fn from(_: fmt::Error) -> Self {
        Self::Packet
    }
}

impl From<qr::Unencoded> for Refusal {
    fn from(error: qr::Unencoded) -> Self {
        Self::Qr(error)
    }
}

/// Shared, statically reserved encoder and packet memory.
pub(crate) struct Canvas {
    qr: Scratch,
    code: [u8; qr::CAPACITY],
}

impl Canvas {
    /// No allocation, including on the stopping processor's stack.
    pub(crate) const fn new() -> Self {
        Self {
            qr: Scratch::new(),
            code: [0; qr::CAPACITY],
        }
    }

    /// Chooses complete codes and computes the cycle before drawing.
    pub(crate) fn layout(
        &mut self,
        surface: &Surface,
        presentation: &Presentation<'_>,
    ) -> Result<Layout, Refusal> {
        let width = surface.width().saturating_sub(2 * MARGIN);
        let height = surface.height().saturating_sub(TOP + MARGIN);
        let summary_body = presentation.summary.bytes.len().clamp(1, SUMMARY_BYTES);
        let summary_modules = self.modules(summary_body)?;
        let detail_body = presentation.report.bytes.len().clamp(1, BODY_BYTES);
        let detail_modules = self.modules(detail_body)?;
        let panel = width.saturating_sub(MARGIN) / 2;
        let summary = Cell::new(
            Rect {
                x: MARGIN,
                y: TOP,
                width: panel,
                height,
            },
            summary_modules,
        );
        let preferred = qr::side(detail_modules, DETAIL_SCALE);
        let columns = if panel >= 2 * preferred + MARGIN {
            2
        } else {
            1
        };
        let rows = if height >= 2 * (preferred + LABEL) + MARGIN {
            2
        } else {
            1
        };
        let detail = Cell::new(
            Rect {
                x: 2 * MARGIN + panel,
                y: TOP,
                width: panel.saturating_sub((columns - 1) * MARGIN) / columns,
                height: height.saturating_sub((rows - 1) * MARGIN) / rows,
            },
            detail_modules,
        );
        if let (Some(summary), Some(detail)) = (summary, detail)
            && summary_body >= presentation.summary.bytes.len()
        {
            let detail_parts = parts(presentation.report.bytes.len(), detail_body);
            let per_page = usize::try_from(columns * rows).map_err(|_| Refusal::Packet)?;
            return Ok(Layout {
                summary,
                detail,
                columns,
                rows,
                summary_body,
                detail_body,
                summary_parts: 1,
                detail_parts,
                pages: detail_parts.div_ceil(per_page),
                stationary: true,
            });
        }
        let rect = Rect {
            x: MARGIN,
            y: TOP,
            width,
            height,
        };
        let (summary_body, summary) = self.fitting(rect, summary_body)?;
        let (detail_body, detail) = self.fitting(rect, detail_body)?;
        let summary_parts = parts(presentation.summary.bytes.len(), summary_body);
        let detail_parts = parts(presentation.report.bytes.len(), detail_body);
        Ok(Layout {
            summary,
            detail,
            columns: 1,
            rows: 1,
            summary_body,
            detail_body,
            summary_parts,
            detail_parts,
            pages: summary_parts + detail_parts,
            stationary: false,
        })
    }

    /// Draws a page using the same captured bytes and retained surface.
    ///
    /// Only the first call clears the stationary summary. Later calls touch
    /// the paging instruction and detail cells, never that summary's pixels.
    pub(crate) fn draw(
        &mut self,
        surface: &mut Surface,
        presentation: &Presentation<'_>,
        layout: Layout,
        turn: usize,
    ) -> Result<(), Refusal> {
        let page = turn % layout.pages;
        if turn == 0 {
            background(surface);
            let report =
                core::str::from_utf8(presentation.report.bytes).map_err(|_| Refusal::Packet)?;
            line(
                surface,
                MARGIN,
                MARGIN,
                report.lines().next().unwrap_or("pulzar stopped"),
            );
            let image = report
                .lines()
                .find(|line| line.starts_with("build ID "))
                .or_else(|| report.lines().find(|line| line.starts_with("image ")))
                .unwrap_or("image identity unavailable");
            line(surface, MARGIN, MARGIN + LABEL, image);
            if layout.stationary {
                self.card(
                    surface,
                    presentation,
                    layout,
                    Kind::Summary,
                    0,
                    layout.summary,
                )?;
            }
        }
        surface.fill(
            Rect {
                x: MARGIN,
                y: MARGIN + 2 * LABEL,
                width: surface.width().saturating_sub(2 * MARGIN),
                height: LABEL,
            },
            BACKGROUND,
        );
        let mut caption = Buffer::<192>::new();
        write!(
            caption,
            "Page {}/{} | 15 s, repeats | {}",
            page + 1,
            layout.pages,
            if presentation.incomplete {
                "TRUNCATED capture"
            } else {
                "scan every numbered part"
            },
        )?;
        line(surface, MARGIN, MARGIN + 2 * LABEL, caption.text());
        if layout.stationary {
            let per_page =
                usize::try_from(layout.columns * layout.rows).map_err(|_| Refusal::Packet)?;
            for position in 0..layout.columns * layout.rows {
                let index =
                    page * per_page + usize::try_from(position).map_err(|_| Refusal::Packet)?;
                let cell = layout.detail_cell(position);
                surface.fill(cell.rect, BACKGROUND);
                if index < layout.detail_parts {
                    self.card(surface, presentation, layout, Kind::Detail, index, cell)?;
                }
            }
        } else {
            let (kind, index, cell) = if page < layout.summary_parts {
                (Kind::Summary, page, layout.summary)
            } else {
                (Kind::Detail, page - layout.summary_parts, layout.detail)
            };
            surface.fill(cell.rect, BACKGROUND);
            self.card(surface, presentation, layout, kind, index, cell)?;
        }
        Ok(())
    }

    /// Shows an explicit display failure rather than a partial QR.
    pub(crate) fn refused(surface: &mut Surface) {
        background(surface);
        line(surface, MARGIN, MARGIN, "QR unavailable");
        line(
            surface,
            MARGIN,
            MARGIN + LABEL,
            "Use another screen or serial.",
        );
    }

    /// Keeps the first page visible while explaining why it cannot rotate.
    pub(crate) fn paused(surface: &mut Surface) {
        surface.fill(
            Rect {
                x: MARGIN,
                y: MARGIN + 2 * LABEL,
                width: surface.width().saturating_sub(2 * MARGIN),
                height: LABEL,
            },
            BACKGROUND,
        );
        line(
            surface,
            MARGIN,
            MARGIN + 2 * LABEL,
            "No clock: page rotation unavailable",
        );
    }

    /// Draws one numbered packet, checking its complete quiet zone.
    fn card(
        &mut self,
        surface: &mut Surface,
        presentation: &Presentation<'_>,
        layout: Layout,
        kind: Kind,
        index: usize,
        cell: Cell,
    ) -> Result<(), Refusal> {
        let (body, count) = match kind {
            Kind::Summary => (layout.summary_body, layout.summary_parts),
            Kind::Detail => (layout.detail_body, layout.detail_parts),
        };
        let length = self.packet(presentation, kind, body, index)?;
        let mut label = Buffer::<96>::new();
        write!(label, "{} {}/{}", kind.name(), index + 1, count)?;
        line(surface, cell.rect.x, cell.rect.y, label.text());
        qr::draw(
            surface,
            cell.rect.x,
            cell.rect.y + LABEL,
            cell.scale,
            &self.code[..length],
            &mut self.qr,
        )?;
        Ok(())
    }

    /// Writes the versioned envelope and raw body into the packet buffer.
    ///
    /// `offset` permits unambiguous reassembly even when two screens choose
    /// different chunk sizes. CRCs cover the stream and this body, not the
    /// textual envelope. The report CRC links summary packets to details.
    fn packet(
        &mut self,
        presentation: &Presentation<'_>,
        kind: Kind,
        body_bytes: usize,
        index: usize,
    ) -> Result<usize, Refusal> {
        if body_bytes == 0 || body_bytes > SUMMARY_BYTES {
            return Err(Refusal::Packet);
        }
        let stream = presentation.stream(kind);
        let count = parts(stream.bytes.len(), body_bytes);
        if index >= count {
            return Err(Refusal::Packet);
        }
        let start = index.checked_mul(body_bytes).ok_or(Refusal::Packet)?;
        let end = start.saturating_add(body_bytes).min(stream.bytes.len());
        let body = stream.bytes.get(start..end).ok_or(Refusal::Packet)?;
        let mut header = Buffer::<HEADER_BYTES>::new();
        writeln!(
            header,
            "PULZAR/1 id={:016x} report={:08x} {} {}/{} offset={} total={} crc32={:08x} part_crc32={:08x}",
            presentation.id,
            presentation.report.crc,
            kind.name(),
            index + 1,
            count,
            start,
            stream.bytes.len(),
            stream.crc,
            CRC.checksum(body),
        )?;
        let header = header.text().as_bytes();
        let length = header
            .len()
            .checked_add(body.len())
            .ok_or(Refusal::Packet)?;
        let packet = self.code.get_mut(..length).ok_or(Refusal::Packet)?;
        packet[..header.len()].copy_from_slice(header);
        packet[header.len()..].copy_from_slice(body);
        Ok(length)
    }

    /// Upper bound for a packet of this body length: binary-mode size
    /// depends on length, not contents. The envelope is conservatively full.
    fn modules(&mut self, body: usize) -> Result<u32, Refusal> {
        let length = HEADER_BYTES.checked_add(body).ok_or(Refusal::Packet)?;
        let bytes = self.code.get(..length).ok_or(Refusal::Packet)?;
        Ok(qr::modules(bytes, &mut self.qr)?)
    }

    /// Reduces the body until one complete code fits at a readable scale.
    fn fitting(&mut self, rect: Rect, mut body: usize) -> Result<(usize, Cell), Refusal> {
        loop {
            if let Some(cell) = Cell::new(rect, self.modules(body)?) {
                return Ok((body, cell));
            }
            if body == 1 {
                return Err(Refusal::ScreenTooSmall);
            }
            body = (body / 2).max(1);
        }
    }
}

/// At least one packet, including for a deliberately empty stream.
fn parts(length: usize, body: usize) -> usize {
    length.div_ceil(body).max(1)
}

/// Clears only during initial presentation or an explicit failure.
fn background(surface: &mut Surface) {
    surface.fill(
        Rect {
            x: 0,
            y: 0,
            width: surface.width(),
            height: surface.height(),
        },
        BACKGROUND,
    );
}

/// A complete short line, with an explicit ellipsis if the caption is too
/// long. The unchanged report remains in the QR stream, never in a clipped
/// wall of screen text.
fn line(surface: &mut Surface, x: u32, y: u32, value: &str) {
    let size = if surface.width() >= 1280 {
        Size::Heading
    } else {
        Size::Body
    };
    if y.saturating_add(size.line_height()) > surface.height() {
        return;
    }
    let columns = surface.width().saturating_sub(x + MARGIN) / size.cell_width();
    let Ok(columns) = usize::try_from(columns) else {
        return;
    };
    let cut = value.char_indices().nth(columns);
    let shown = match cut {
        Some(_) if columns >= 3 => {
            let end = value
                .char_indices()
                .nth(columns - 3)
                .map_or(0, |(at, _)| at);
            &value[..end]
        }
        Some(_) => return,
        None => value,
    };
    let drawn = text::draw(surface, x, y, shown, size, Colour::WHITE, BACKGROUND);
    if cut.is_some() {
        text::draw(
            surface,
            x + drawn * size.cell_width(),
            y,
            "...",
            size,
            Colour::WHITE,
            BACKGROUND,
        );
    }
}

#[cfg(test)]
#[path = "../tests/render/mod.rs"]
mod tests;
