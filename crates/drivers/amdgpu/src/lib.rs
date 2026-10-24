//! AMD display controllers, taken over to show a crash report on what they
//! already drive.
//!
//! The guest's graphics driver owns the controller: it chose the modes, the
//! clocks and the colour pipeline, and it scans out images in a tiled,
//! compressed layout. None of that is touched. At the end, each image a
//! display shows is replaced by linear memory in the same pixel format, which
//! the hypervisor has drawn into — see [`dcn30`] for exactly what changes.
//!
//! # What is done when
//!
//! At bring-up, [`discover`] finds the controllers this driver knows, maps
//! their register aperture and a window of their video memory, and hands back
//! a [`display::Screen`] for each. Nothing is written to a controller then.
//!
//! When the machine stops, [`display::Screen::prepare`] reads what each
//! display shows and lays out a surface in the window for each image, and
//! [`display::Screen::show`] points the displays at them. Before either, the
//! controller's apertures are read back from configuration space: a guest that
//! moved them since bring-up has left the mappings pointing at something else,
//! and nothing is written through them then.
//!
//! # Where the window is
//!
//! At the frame buffer firmware drew its own console in, where this controller
//! drove the boot display: video memory that is certainly reachable through
//! the aperture, even on a machine whose aperture does not cover all of it,
//! and memory nothing of the guest's will miss once the machine has stopped.
//! Elsewhere, at the start of the aperture.
//!
//! # Adding a controller
//!
//! An [`Asic`] names the devices and the register [`dcn30::Layout`] of one
//! ASIC. Another ASIC of the same engine generation is one more layout out of
//! its register headers; another generation is one more engine module beside
//! [`dcn30`].

#![no_std]

extern crate alloc;

mod dcn30;
mod mmio;
mod navi23;

use alloc::{boxed::Box, vec::Vec};
use core::{
    ptr::NonNull,
    sync::atomic::{Ordering, fence},
};

use display::{Refusal, Screen, Surface, Surfaces};
use log::{info, warn};
use paging::{AddressSpace, CacheType, Mapping, Protection};
use pci::{Function, Offset, Topology, header::Command};
use spin::Mutex;
use x86_64::PhysAddr;

use crate::{
    dcn30::{Engine, Layout, MAX_PIPES, Plan},
    mmio::Registers,
};

/// AMD's PCI vendor identifier.
const AMD: u16 = 0x1002;

/// The base address register of the video memory aperture.
const VRAM_BAR: usize = 0;

/// The base address register of the register aperture.
const REGISTER_BAR: usize = 5;

/// Bytes of the register aperture mapped: every register a layout names is
/// below this, and every controller here decodes at least this much.
const REGISTER_SPAN: u32 = 512 * 1024;

/// Bytes of video memory aperture a controller without a resizable one is
/// assumed to decode: the least any of these controllers does.
const MIN_VRAM_APERTURE: u64 = 256 * 1024 * 1024;

/// Bytes of video memory mapped for surfaces: one 3840 by 2160 image at four
/// bytes a pixel, twice over.
const WINDOW: u64 = 64 * 1024 * 1024;

/// What each surface's start is aligned to, which satisfies every alignment
/// the engine asks of an image.
const SURFACE_ALIGNMENT: u64 = 64 * 1024;

/// Where a base address register is in configuration space.
const BARS: u16 = 0x10;

/// Bytes each base address register takes.
const BAR_BYTES: u16 = 4;

/// Where the command register is in configuration space.
const COMMAND: u16 = 0x04;

/// The low bits of a memory base address register, which describe it rather
/// than address anything.
const BAR_FLAGS: u64 = 0xF;

/// One ASIC this driver knows.
#[derive(Debug)]
struct Asic {
    /// What it is called, for the report.
    name: &'static str,
    /// Its PCI device identifiers.
    devices: &'static [u16],
    /// Where its display engine's registers are.
    layout: &'static Layout,
}

/// Every ASIC this driver knows.
const ASICS: &[Asic] = &[Asic {
    name: "amd navi 23 (dcn 3.0.2)",
    devices: navi23::DEVICES,
    layout: &navi23::LAYOUT,
}];

const _: () = {
    let mut index = 0;
    while index < ASICS.len() {
        let layout = ASICS[index].layout;
        assert!(
            layout.extent() + 4 <= REGISTER_SPAN && layout.pipes as usize <= MAX_PIPES,
            "every register a layout names must be inside the mapped aperture"
        );
        index += 1;
    }
};

/// Finds every controller this driver knows and makes it a screen.
///
/// `boot_framebuffer` is where firmware drew its console, if it said.
/// A controller whose apertures will not map is a warning and no screen: the
/// machine runs just the same without a place to report on.
#[must_use]
pub fn discover(
    space: &mut AddressSpace,
    topology: &'static Topology,
    boot_framebuffer: Option<PhysAddr>,
) -> Vec<Box<dyn Screen>> {
    let mut screens: Vec<Box<dyn Screen>> = Vec::new();
    for function in topology.functions() {
        if function.vendor() != AMD {
            continue;
        }
        let Some(asic) = ASICS
            .iter()
            .find(|asic| asic.devices.contains(&function.device()))
        else {
            continue;
        };
        match Controller::attach(space, function, asic, boot_framebuffer) {
            Ok(controller) => {
                info!(
                    "amdgpu: {} {} can show a crash report, window at {:#x}",
                    function.address(),
                    asic.name,
                    controller.window.phys
                );
                screens.push(Box::new(controller));
            }
            Err(refusal) => warn!("amdgpu: {} {}: {refusal}", function.address(), asic.name),
        }
    }
    screens
}

/// One controller, with its apertures mapped.
#[derive(Debug)]
struct Controller {
    asic: &'static Asic,
    function: &'static Function,
    registers: Registers,
    /// Where the register aperture was at bring-up.
    register_base: PhysAddr,
    /// Where the video memory aperture was at bring-up.
    vram_base: PhysAddr,
    window: Window,
    /// What [`Screen::prepare`] worked out, for [`Screen::show`].
    plan: Mutex<Plan>,
    /// Kept for their lifetime: the registers and the window are reached
    /// through them.
    _mappings: [Mapping; 2],
}

/// The part of video memory mapped for surfaces.
#[derive(Debug)]
struct Window {
    base: NonNull<u8>,
    phys: PhysAddr,
    bytes: u64,
    /// Where the window starts in video memory.
    offset: u64,
}

// SAFETY: the window is device memory every processor maps alike, written only
// by the one processor drawing a report.
unsafe impl Send for Window {}
// SAFETY: as above.
unsafe impl Sync for Window {}

impl Controller {
    /// Maps `function`'s apertures, as `asic` lays its registers out.
    fn attach(
        space: &mut AddressSpace,
        function: &'static Function,
        asic: &'static Asic,
        boot_framebuffer: Option<PhysAddr>,
    ) -> Result<Self, Refusal> {
        let bars = function.bars();
        let vram_base = bars[VRAM_BAR]
            .memory_base()
            .ok_or(Refusal("no video memory aperture"))?;
        let register_base = bars[REGISTER_BAR]
            .memory_base()
            .ok_or(Refusal("no register aperture"))?;
        let aperture = function
            .resizable()
            .and_then(|bars| {
                bars.entries()
                    .iter()
                    .find(|entry| usize::from(entry.bar()) == VRAM_BAR)
                    .map(pci::extended::Resizable::bytes)
            })
            .filter(|&bytes| bytes != 0)
            .unwrap_or(MIN_VRAM_APERTURE);
        let end = vram_base.as_u64().saturating_add(aperture);
        let start = boot_framebuffer
            .filter(|base| (vram_base.as_u64()..end).contains(&base.as_u64()))
            .unwrap_or(vram_base);
        let bytes = WINDOW.min(end - start.as_u64());
        // SAFETY: the range is the controller's own register aperture, which
        // nothing else in this image maps, and uncached is how registers are
        // reached.
        let register_map = unsafe {
            space.map_physical(
                register_base,
                u64::from(REGISTER_SPAN),
                Protection::ReadWrite,
                CacheType::Uncached,
            )
        }
        .map_err(|_| Refusal("the register aperture would not map"))?;
        // SAFETY: the range is inside the controller's video memory aperture.
        // Firmware's console mapping of the same memory is never written again
        // once the guest owns the display, and this mapping is written only
        // when the machine has stopped.
        let window_map = unsafe {
            space.map_physical(
                start,
                bytes,
                Protection::ReadWrite,
                CacheType::UncachedMinus,
            )
        }
        .map_err(|_| Refusal("the video memory window would not map"))?;
        let registers_at = NonNull::new(register_map.addr().as_mut_ptr::<u32>())
            .ok_or(Refusal("the register aperture mapped at zero"))?;
        let window_at = NonNull::new(window_map.addr().as_mut_ptr::<u8>())
            .ok_or(Refusal("the video memory window mapped at zero"))?;
        Ok(Self {
            asic,
            function,
            // SAFETY: `register_map` is an uncached mapping of `REGISTER_SPAN`
            // bytes of the register aperture, kept in this controller.
            registers: unsafe { Registers::new(registers_at, REGISTER_SPAN) },
            register_base,
            vram_base,
            window: Window {
                base: window_at,
                phys: start,
                bytes,
                offset: start - vram_base,
            },
            plan: Mutex::new(Plan::default()),
            _mappings: [register_map, window_map],
        })
    }

    /// Whether the apertures are still where they were mapped and still
    /// decoded.
    fn in_place(&self) -> bool {
        let read = |slot: usize| {
            let at = BARS + BAR_BYTES * u16::try_from(slot).unwrap_or(u16::MAX);
            pci::read_u32(self.function, Offset::new(at)).ok()
        };
        let decoding = pci::read_u16(self.function, Offset::new(COMMAND))
            .is_ok_and(|command| Command::from_bits(command).memory_space());
        let vram = read(VRAM_BAR)
            .zip(read(VRAM_BAR + 1))
            .map(|(low, high)| ((u64::from(high) << u32::BITS) | u64::from(low)) & !BAR_FLAGS);
        let registers = read(REGISTER_BAR).map(|low| u64::from(low) & !BAR_FLAGS);
        decoding
            && vram == Some(self.vram_base.as_u64())
            && registers == Some(self.register_base.as_u64())
    }
}

impl Screen for Controller {
    fn name(&self) -> &'static str {
        self.asic.name
    }

    fn prepare(&self, surfaces: &mut Surfaces) -> Result<(), Refusal> {
        if !self.in_place() {
            return Err(Refusal("the controller's apertures moved since bring-up"));
        }
        let mut plan = self
            .plan
            .try_lock()
            .ok_or(Refusal("the controller is being drawn on already"))?;
        let engine = Engine::new(&self.registers, self.asic.layout);
        let frame_buffer = engine.frame_buffer()?;
        let survey = engine.survey();
        *plan = Plan {
            overlays: survey.overlays,
            ..Plan::default()
        };
        let mut used: u64 = 0;
        for image in survey.images.iter().flatten() {
            let pixel = u64::from(image.format.bytes());
            let row = u64::from(image.pitch) * pixel;
            let start = used.next_multiple_of(SURFACE_ALIGNMENT);
            let size = row * u64::from(image.covered.y + image.covered.height);
            if start + size > self.window.bytes {
                continue;
            }
            let corner =
                start + row * u64::from(image.covered.y) + pixel * u64::from(image.covered.x);
            let Some(base) = usize::try_from(corner)
                .ok()
                // SAFETY: the corner is inside the window, checked above.
                .map(|corner| unsafe { self.window.base.add(corner) })
            else {
                continue;
            };
            let Ok(pitch) = u32::try_from(row) else {
                continue;
            };
            // SAFETY: the surface's rows lie inside the window, which is mapped
            // writable for good and written by nothing else once the machine
            // has stopped; no two images are laid out over each other.
            let surface = unsafe {
                Surface::new(
                    base,
                    image.covered.width,
                    image.covered.height,
                    pitch,
                    image.format,
                )
            };
            let Some(surface) = surface else {
                continue;
            };
            if !surfaces.push(surface) {
                break;
            }
            let address = frame_buffer + self.window.offset + start;
            for (pipe, slot) in plan.addresses.iter_mut().enumerate() {
                if image.pipes & (1 << pipe) != 0 {
                    *slot = Some(address);
                }
            }
            used = start + size;
        }
        if plan.addresses.iter().all(Option::is_none) {
            return Err(if survey.unsupported != 0 {
                Refusal("every display shows a format not drawn here")
            } else {
                Refusal("no display is being scanned out")
            });
        }
        Ok(())
    }

    fn show(&self) -> Result<(), Refusal> {
        let plan = self
            .plan
            .try_lock()
            .ok_or(Refusal("the controller is being drawn on already"))?;
        // Every pixel drawn has to have reached video memory before the
        // display starts reading it, and a write-combined store may still be
        // in a buffer: a sequentially consistent fence drains them.
        fence(Ordering::SeqCst);
        Engine::new(&self.registers, self.asic.layout).show(&plan);
        Ok(())
    }
}
