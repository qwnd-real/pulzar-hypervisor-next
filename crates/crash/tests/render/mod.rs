//! Host-only packet, layout, framebuffer and photograph fixtures.

extern crate std;

use alloc::{boxed::Box, format, string::String, vec, vec::Vec};
use core::{fmt::Write, ptr::NonNull};
use std::{
    collections::BTreeMap,
    fs,
    io::Write as IoWrite,
    path::{Path, PathBuf},
};

use display::{Colour, Depth, Format, Order, Surface, qr};

use super::{
    BACKGROUND, BODY_BYTES, CRC, Canvas, Cell, Kind, LABEL, Layout, MIN_SCALE, Presentation,
    REPORT_BYTES, Refusal, SUMMARY_BYTES, parts,
};
use crate::buffer::Buffer;

/// A padded, guarded framebuffer in any supported pixel encoding.
struct Pixels {
    storage: Vec<u64>,
    width: u32,
    height: u32,
    pitch: u32,
    format: Format,
}

const GUARD: usize = 16;
const SENTINEL: u64 = 0xA5A5_A5A5_A5A5_A5A5;
const ID: u64 = 0x0123_4567_89AB_CDEF;
const RECENT_EVENTS: usize = 64;
const RETAINED_EVENTS: usize = 23;

impl Pixels {
    fn new(width: u32, height: u32, format: Format) -> Self {
        let pitch = (width * format.bytes()).next_multiple_of(8) + 16;
        let words = usize::try_from(u64::from(pitch) * u64::from(height) / 8).unwrap();
        Self {
            storage: vec![SENTINEL; words + 2 * GUARD],
            width,
            height,
            pitch,
            format,
        }
    }

    fn surface(&mut self) -> Surface {
        let base = NonNull::from(&mut self.storage[GUARD]).cast::<u8>();
        // SAFETY: the aligned vector covers every padded row, remains
        // allocated while the surface is used, and is written only through
        // that surface until it is dropped.
        unsafe { Surface::new(base, self.width, self.height, self.pitch, self.format) }.unwrap()
    }

    fn pixel(&self, x: u32, y: u32) -> u64 {
        let offset = usize::try_from(y * self.pitch + x * self.format.bytes()).unwrap();
        let word = self.storage[GUARD + offset / 8];
        if self.format.bytes() == 4 {
            (word >> ((offset % 8) * 8)) & u64::from(u32::MAX)
        } else {
            word
        }
    }

    fn guards(&self) {
        assert!(self.storage[..GUARD].iter().all(|&word| word == SENTINEL));
        assert!(
            self.storage[self.storage.len() - GUARD..]
                .iter()
                .all(|&word| word == SENTINEL)
        );
        for y in 0..self.height {
            let first = (y * self.pitch + self.width * self.format.bytes()).div_ceil(8);
            let end = (y + 1) * self.pitch / 8;
            for at in first..end {
                assert_eq!(self.storage[GUARD + usize::try_from(at).unwrap()], SENTINEL);
            }
        }
    }

    fn ppm(&self, path: &Path) {
        let mut palette = BTreeMap::new();
        for coverage in 0..=u8::MAX {
            let colour = BACKGROUND.toward(Colour::WHITE, coverage);
            palette.insert(
                self.format.encode(colour),
                [colour.red, colour.green, colour.blue],
            );
        }
        palette.insert(self.format.encode(Colour::BLACK), [0; 3]);
        palette.insert(self.format.encode(Colour::WHITE), [255; 3]);
        let mut file = std::io::BufWriter::new(fs::File::create(path).unwrap());
        write!(file, "P6\n{} {}\n255\n", self.width, self.height).unwrap();
        for y in 0..self.height {
            for x in 0..self.width {
                file.write_all(palette.get(&self.pixel(x, y)).expect("a rendered colour"))
                    .unwrap();
            }
        }
        file.flush().unwrap();
    }
}

fn formats() -> impl Iterator<Item = Format> {
    [Depth::Bits8, Depth::Bits10, Depth::Unorm16, Depth::Half]
        .into_iter()
        .flat_map(|depth| [Order::BlueLow, Order::RedLow].map(|order| Format { depth, order }))
}

fn report(length: usize) -> String {
    let mut text = String::from(
        "pulzar stopped: watchdog: cpu 2 has not executed VMRUN for 5 s\n\
         image base 0xffff800001000000\n",
    );
    while text.len() < length {
        text.push_str("trace seq=18446744073709551615 RIP=0xffff8000deadbeef \u{e9}\n");
    }
    while text.len() > length {
        text.pop();
    }
    text
}

fn summary() -> String {
    let mut text = String::from(
        "pulzar stopped: watchdog victim cpu 2\n\
         image base 0xffff800001000000\n\
         NMI sample: LIVE host RIP +0x8d96d; recorded L1 Port, coherent=true\n\
         guest timer initial=0; raw deadline unavailable; cause unproven\n",
    );
    while text.len() < SUMMARY_BYTES - 64 {
        text.push_str("guest IRR=0; sample provenance=NMI; state is not a root cause\n");
    }
    text
}

fn body(packet: &[u8]) -> (&str, &[u8]) {
    let split = packet.iter().position(|&byte| byte == b'\n').unwrap();
    (
        core::str::from_utf8(&packet[..split]).unwrap(),
        &packet[split + 1..],
    )
}

fn field<'a>(header: &'a str, name: &str) -> &'a str {
    header
        .split_ascii_whitespace()
        .find_map(|word| word.strip_prefix(name))
        .unwrap()
}

fn reassemble(presentation: &Presentation<'_>, kind: Kind, body_bytes: usize) {
    let stream = presentation.stream(kind);
    let mut canvas = Box::new(Canvas::new());
    let count = parts(stream.bytes.len(), body_bytes);
    let mut received = Vec::new();
    for index in (0..count).rev() {
        let length = canvas
            .packet(presentation, kind, body_bytes, index)
            .unwrap();
        assert!(length <= qr::CAPACITY);
        let (header, bytes) = body(&canvas.code[..length]);
        assert!(header.starts_with("PULZAR/1 "));
        assert!(header.contains(&format!("{} {}/{count}", kind.name(), index + 1)));
        assert_eq!(field(header, "id="), format!("{ID:016x}"));
        assert_eq!(
            field(header, "report="),
            format!("{:08x}", presentation.report.crc)
        );
        assert_eq!(
            field(header, "total=").parse::<usize>().unwrap(),
            stream.bytes.len()
        );
        assert_eq!(
            field(header, "crc32="),
            format!("{:08x}", CRC.checksum(stream.bytes))
        );
        assert_eq!(
            field(header, "part_crc32="),
            format!("{:08x}", CRC.checksum(bytes))
        );
        let offset = field(header, "offset=").parse::<usize>().unwrap();
        received.push((offset, bytes.to_vec()));
    }
    received.sort_by_key(|(offset, _)| *offset);
    let mut joined = Vec::new();
    for (offset, bytes) in received {
        assert_eq!(offset, joined.len());
        joined.extend(bytes);
    }
    assert_eq!(joined, stream.bytes);
}

#[test]
fn full_capacity_parts_reassemble_in_reverse_order_with_checksums() {
    let text = report(REPORT_BYTES);
    let summary = summary();
    let presentation = Presentation::new(&text, &summary, ID, false);
    reassemble(&presentation, Kind::Detail, BODY_BYTES);
    reassemble(&presentation, Kind::Summary, SUMMARY_BYTES);
    reassemble(&presentation, Kind::Summary, 157);
}

#[test]
fn utf8_can_cross_packet_boundaries_without_loss() {
    let presentation = Presentation::new("a\u{e9}\u{1f642}z", "", ID, false);
    reassemble(&presentation, Kind::Detail, 2);
    reassemble(&presentation, Kind::Summary, 1);
}

#[test]
fn invalid_packet_requests_fail_without_exposing_a_partial_header() {
    let presentation = Presentation::new("report", "summary", ID, false);
    let mut canvas = Canvas::new();
    for (size, index) in [(0, 0), (SUMMARY_BYTES + 1, 0), (1, usize::MAX), (6, 1)] {
        assert_eq!(
            canvas.packet(&presentation, Kind::Detail, size, index),
            Err(Refusal::Packet)
        );
    }
}

#[test]
fn overflow_is_marked_in_reassembled_bytes_and_presentation() {
    let mut buffer = Box::new(Buffer::<REPORT_BYTES>::new());
    assert!(buffer.write_str(&"x".repeat(REPORT_BYTES)).is_err());
    assert!(buffer.truncated());
    assert!(buffer.text().ends_with("\n[TRUNCATED]\n"));
    let presentation = Presentation::new(buffer.text(), "summary", ID, true);
    assert!(presentation.incomplete);
    reassemble(&presentation, Kind::Detail, BODY_BYTES);
}

#[test]
fn synthetic_sixteen_cpu_fixture_fits_without_loss() {
    #[cfg(not(feature = "no-crash"))]
    {
        assert_eq!(RECENT_EVENTS, vlapic::trace::CAPACITY);
        assert_eq!(RETAINED_EVENTS, vlapic::trace::Sticky::ALL.len());
    }
    let mut text = String::new();
    for cpu in 0..16 {
        writeln!(text, "-- cpu {cpu}").unwrap();
        for _ in 0..RECENT_EVENTS + RETAINED_EVENTS {
            write!(
                text,
                "#{} TSC={:#018x} seq={} L2 VMCB={:#018x}",
                u64::MAX,
                u64::MAX,
                u64::MAX,
                u64::MAX
            )
            .unwrap();
            for word in 0..12 {
                write!(text, " word{word}={:#018x}", u64::MAX).unwrap();
            }
            writeln!(text).unwrap();
        }
        for _ in 0..crate::DEPTH {
            writeln!(
                text,
                "#{} b{} exit={:#018x} rip={:#018x} i1={:#018x} i2={:#018x} vintr={:#018x} -{}t",
                u64::MAX,
                u64::MAX,
                u64::MAX,
                u64::MAX,
                u64::MAX,
                u64::MAX,
                u64::MAX,
                u64::MAX,
            )
            .unwrap();
        }
    }
    let mut buffer = Box::new(Buffer::<REPORT_BYTES>::new());
    buffer.write_str(&text).expect("all bounded histories fit");
    assert!(!buffer.truncated());
    assert_eq!(buffer.text(), text);
    std::println!(
        "synthetic 16 CPU fixture: {} bytes / {REPORT_BYTES}",
        text.len()
    );
}

fn check_cell(canvas: &mut Canvas, pixels: &Pixels, cell: Cell, bytes: &[u8]) {
    assert!(cell.scale >= MIN_SCALE);
    let modules = qr::modules(bytes, &mut canvas.qr).unwrap();
    let side = qr::side(modules, cell.scale);
    let x = cell.rect.x;
    let y = cell.rect.y + LABEL;
    assert!(x + side <= cell.rect.x + cell.rect.width);
    assert!(y + side <= cell.rect.y + cell.rect.height);
    assert!(x + side <= pixels.width);
    assert!(y + side <= pixels.height);
    let white = pixels.format.encode(Colour::WHITE);
    let quiet = qr::QUIET_ZONE * cell.scale;
    for row in 0..side {
        for column in 0..side {
            if row < quiet || row >= side - quiet || column < quiet || column >= side - quiet {
                assert_eq!(
                    pixels.pixel(x + column, y + row),
                    white,
                    "quiet zone {x},{y}"
                );
            }
        }
    }
    assert_eq!(
        pixels.pixel(x + quiet, y + quiet),
        pixels.format.encode(Colour::BLACK)
    );
}

fn visible(layout: Layout, turn: usize) -> Vec<(Kind, usize, usize, Cell)> {
    let page = turn % layout.pages;
    if layout.stationary {
        let per_page = usize::try_from(layout.columns * layout.rows).unwrap();
        let mut codes = vec![(Kind::Summary, 0, layout.summary_body, layout.summary)];
        for position in 0..layout.columns * layout.rows {
            let index = page * per_page + usize::try_from(position).unwrap();
            if index < layout.detail_parts {
                codes.push((
                    Kind::Detail,
                    index,
                    layout.detail_body,
                    layout.detail_cell(position),
                ));
            }
        }
        codes
    } else if page < layout.summary_parts {
        vec![(Kind::Summary, page, layout.summary_body, layout.summary)]
    } else {
        vec![(
            Kind::Detail,
            page - layout.summary_parts,
            layout.detail_body,
            layout.detail,
        )]
    }
}

#[test]
fn every_format_and_resolution_preserves_complete_codes_and_stationary_summary() {
    let text = report(BODY_BYTES * 6 + 37);
    let summary = summary();
    let presentation = Presentation::new(&text, &summary, ID, false);
    for format in formats() {
        for (width, height) in [
            (1280, 720),
            (1920, 1080),
            (2560, 1440),
            (3840, 2160),
            (640, 480),
            (320, 400),
        ] {
            let mut pixels = Pixels::new(width, height, format);
            let mut surface = pixels.surface();
            let mut canvas = Box::new(Canvas::new());
            let layout = canvas.layout(&surface, &presentation).unwrap();
            assert_eq!(layout.stationary, width >= 1280);
            canvas.draw(&mut surface, &presentation, layout, 0).unwrap();
            let before = pixels.storage.clone();
            canvas.draw(&mut surface, &presentation, layout, 1).unwrap();
            if layout.stationary {
                for y in layout.summary.rect.y..height {
                    for x in 0..layout.detail.rect.x {
                        let offset =
                            usize::try_from(y * pixels.pitch + x * format.bytes()).unwrap();
                        assert_eq!(
                            pixels.storage[GUARD + offset / 8],
                            before[GUARD + offset / 8]
                        );
                    }
                }
            }
            for (kind, index, size, cell) in visible(layout, 1) {
                let length = canvas.packet(&presentation, kind, size, index).unwrap();
                let bytes = canvas.code[..length].to_vec();
                check_cell(&mut canvas, &pixels, cell, &bytes);
            }
            pixels.guards();
        }
    }
}

#[test]
fn small_surface_paginates_summary_and_details_and_cycles_without_omissions() {
    let text = report(BODY_BYTES * 2 + 1);
    let summary = summary();
    let presentation = Presentation::new(&text, &summary, ID, false);
    let mut pixels = Pixels::new(320, 400, formats().next().unwrap());
    let mut surface = pixels.surface();
    let mut canvas = Box::new(Canvas::new());
    let layout = canvas.layout(&surface, &presentation).unwrap();
    assert!(!layout.stationary);
    assert!(layout.summary_parts > 1);
    for turn in 0..layout.pages * 2 {
        canvas
            .draw(&mut surface, &presentation, layout, turn)
            .unwrap();
        assert_eq!(visible(layout, turn), visible(layout, turn % layout.pages));
    }
    reassemble(&presentation, Kind::Summary, layout.summary_body);
    reassemble(&presentation, Kind::Detail, layout.detail_body);
    pixels.guards();
}

#[test]
fn a_surface_that_cannot_fit_an_envelope_refuses_without_a_clipped_code() {
    let mut pixels = Pixels::new(96, 160, formats().next().unwrap());
    let surface = pixels.surface();
    let presentation = Presentation::new("cause", "summary", ID, false);
    assert!(matches!(
        Canvas::new().layout(&surface, &presentation),
        Err(Refusal::ScreenTooSmall)
    ));
}

#[test]
fn maximum_summary_body_fits_one_checked_packet() {
    let summary = "S".repeat(SUMMARY_BYTES);
    let presentation = Presentation::new("boundary report", &summary, ID, false);
    let mut canvas = Canvas::new();
    let length = canvas
        .packet(&presentation, Kind::Summary, SUMMARY_BYTES, 0)
        .unwrap();
    assert!(length <= qr::CAPACITY);
    assert_eq!(body(&canvas.code[..length]).1, summary.as_bytes());
    assert!(qr::modules(&canvas.code[..length], &mut canvas.qr).is_ok());
    assert_eq!(
        canvas.packet(&presentation, Kind::Summary, SUMMARY_BYTES, 1),
        Err(Refusal::Packet)
    );
}

/// Writes PPMs, raw packets, and an explicit placement manifest for an
/// independent decoder. No decoding is performed by this encoder-side test.
#[test]
#[ignore = "writes host photograph fixtures to PULZAR_QR_DIR"]
fn emit_photograph_fixtures() {
    let directory = std::env::var_os("PULZAR_QR_DIR").expect("set PULZAR_QR_DIR");
    let directory = Path::new(&directory);
    fs::create_dir_all(directory).unwrap();
    let text = report(BODY_BYTES * 6 + 37);
    let summary = summary();
    let presentation = Presentation::new(&text, &summary, ID, false);
    let mut fixture = Fixture::new(directory.join("representative"), &presentation);
    for (format_index, format) in formats().enumerate() {
        for dimensions in [
            (1280, 720),
            (1920, 1080),
            (2560, 1440),
            (3840, 2160),
            (640, 480),
            (320, 400),
        ] {
            if format_index != 0 && dimensions.0 != 2560 {
                continue;
            }
            fixture.emit(&presentation, dimensions, format, Pages::All);
        }
    }
    fixture.finish();

    let format = formats().next().unwrap();
    let mut maximum = report(REPORT_BYTES);
    while maximum.len() < REPORT_BYTES {
        maximum.push('x');
    }
    let presentation = Presentation::new(&maximum, &summary, ID, false);
    let mut fixture = Fixture::new(directory.join("maximum-report"), &presentation);
    fixture.emit(&presentation, (2560, 1440), format, Pages::Sample);
    fixture.finish();

    let boundary = "S".repeat(SUMMARY_BYTES);
    let presentation = Presentation::new(&text, &boundary, ID, false);
    let mut fixture = Fixture::new(directory.join("maximum-summary"), &presentation);
    fixture.emit(&presentation, (2560, 1440), format, Pages::All);
    fixture.finish();
    emit_ceiling(directory);
    fs::write(
        directory.join("cases.tsv"),
        "case\tcoverage\n\
         representative\tall pages; reassemble each resolution/format independently\n\
         maximum-report\tfirst, middle, last only; compare packet offsets against report.txt\n\
         maximum-summary\tall pages; exact SUMMARY_BYTES body with multipart envelope\n\
         qr-ceiling\traw 2953-byte encoder boundary, no multipart envelope\n",
    )
    .unwrap();
    std::println!("photograph fixtures: {}", directory.display());
}

/// Full representative cycles, or three frames of the maximum stream.
#[derive(Clone, Copy)]
enum Pages {
    All,
    Sample,
}

/// Each case has independent stream files, placements and cycle metadata.
struct Fixture {
    directory: PathBuf,
    manifest: String,
    cycles: String,
}

impl Fixture {
    fn new(directory: PathBuf, presentation: &Presentation<'_>) -> Self {
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("report.txt"), presentation.report.bytes).unwrap();
        fs::write(directory.join("summary.txt"), presentation.summary.bytes).unwrap();
        Self {
            directory,
            manifest: String::from("image\tpacket\tx\ty\tside\tscale\n"),
            cycles: String::from(
                "surface\tpages\tsummary_parts\tdetail_parts\tstationary\temitted_pages\n",
            ),
        }
    }

    fn emit(
        &mut self,
        presentation: &Presentation<'_>,
        (width, height): (u32, u32),
        format: Format,
        pages: Pages,
    ) {
        let mut pixels = Pixels::new(width, height, format);
        let mut surface = pixels.surface();
        let mut canvas = Box::new(Canvas::new());
        let layout = canvas.layout(&surface, presentation).unwrap();
        let turns: Vec<_> = match pages {
            Pages::All => (0..layout.pages).collect(),
            Pages::Sample => vec![0, layout.pages / 2, layout.pages - 1],
        };
        writeln!(
            self.cycles,
            "{width}x{height}-{format}\t{}\t{}\t{}\t{}\t{:?}",
            layout.pages,
            layout.summary_parts,
            layout.detail_parts,
            layout.stationary,
            turns.iter().map(|turn| turn + 1).collect::<Vec<_>>(),
        )
        .unwrap();
        for turn in turns {
            canvas
                .draw(&mut surface, presentation, layout, turn)
                .unwrap();
            let image = format!("{width}x{height}-{format}-page{}.ppm", turn + 1);
            pixels.ppm(&self.directory.join(&image));
            for (kind, index, size, cell) in visible(layout, turn) {
                let packet = format!(
                    "{width}x{height}-{format}-{}-{}.bin",
                    kind.name(),
                    index + 1
                );
                let length = canvas.packet(presentation, kind, size, index).unwrap();
                fs::write(self.directory.join(&packet), &canvas.code[..length]).unwrap();
                let modules = qr::modules(&canvas.code[..length], &mut canvas.qr).unwrap();
                writeln!(
                    self.manifest,
                    "{image}\t{packet}\t{}\t{}\t{}\t{}",
                    cell.rect.x,
                    cell.rect.y + LABEL,
                    qr::side(modules, cell.scale),
                    cell.scale,
                )
                .unwrap();
            }
            pixels.guards();
        }
    }

    fn finish(self) {
        fs::write(self.directory.join("placements.tsv"), self.manifest).unwrap();
        fs::write(self.directory.join("cycles.tsv"), self.cycles).unwrap();
    }
}

/// Exercises the encoder's exact binary ceiling independently of envelope
/// reservation. This payload is deliberately not a multipart packet.
fn emit_ceiling(directory: &Path) {
    let directory = directory.join("qr-ceiling");
    fs::create_dir_all(&directory).unwrap();
    let bytes = "Q".repeat(qr::CAPACITY);
    fs::write(directory.join("summary.txt"), &bytes).unwrap();
    fs::write(directory.join("capacity.bin"), &bytes).unwrap();
    let mut pixels = Pixels::new(2560, 1440, formats().next().unwrap());
    let mut surface = pixels.surface();
    super::background(&mut surface);
    let side = qr::draw(
        &mut surface,
        16,
        128,
        6,
        bytes.as_bytes(),
        &mut qr::Scratch::new(),
    )
    .unwrap();
    pixels.ppm(&directory.join("capacity.ppm"));
    pixels.guards();
    fs::write(
        directory.join("placements.tsv"),
        format!(
            "image\tpacket\tx\ty\tside\tscale\ncapacity.ppm\tcapacity.bin\t16\t128\t{side}\t6\n",
        ),
    )
    .unwrap();
}
