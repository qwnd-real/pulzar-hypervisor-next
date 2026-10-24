//! Display engines of the DCN 3.0 generation: reading what they scan out, and
//! pointing it at linear memory.
//!
//! # The pipeline, as far as this needs it
//!
//! Each pipe fetches one image through its HUBP, converts it in its DPP and
//! hands it to an MPCC. The MPCCs feeding one output form a list from the top
//! layer down, headed by that output's multiplexer: the last MPCC in the list
//! is the image everything else is blended over. That bottom layer is what the
//! report replaces; every layer above it is made fully transparent, so an
//! overlay — a video, a cursor plane — cannot cover the report.
//!
//! # What is changed, and what is not
//!
//! Only what the image's memory layout dictates: the tiling mode becomes
//! linear, compression and protected-content fetching are switched off, and
//! the address becomes memory the hypervisor drew into. The pixel format, the
//! pitch, the viewport, the scaler and the colour pipeline are all left as the
//! guest's driver programmed them, so the memory is drawn in the format the
//! pipe already reads and nothing downstream of the fetch has to agree to
//! anything new. This is the same change Linux makes to show a panic on these
//! engines.
//!
//! Registers that latch at the next frame only do so while nothing holds their
//! update locks, and a driver stopped mid-update may have left one held. Both
//! locks are released.

use bitfield_struct::bitfield;
use display::{Depth, Format, Order, Rect, Refusal};

use crate::mmio::Registers;

/// The most pipes any engine this module drives has.
pub(crate) const MAX_PIPES: usize = 8;

/// Where an engine's registers are, as byte offsets into the register
/// aperture.
///
/// Per-pipe registers are given for the first pipe, with the distance to the
/// next; likewise the MPCCs, the output multiplexers and the timing
/// generators.
#[derive(Debug)]
pub(crate) struct Layout {
    /// Pipes, which is also how many HUBPs, DPPs and MPCCs there are.
    pub(crate) pipes: u8,
    /// Outputs the MPC has a multiplexer for.
    pub(crate) outputs: u8,
    /// Timing generators.
    pub(crate) timing_generators: u8,
    /// The first pipe's HUBP registers.
    pub(crate) hubp: Hubp,
    /// Bytes from one pipe's HUBP registers to the next one's.
    pub(crate) pipe_stride: u32,
    /// The first MPCC's registers.
    pub(crate) mpcc: Mpcc,
    /// Bytes from one MPCC's registers to the next one's.
    pub(crate) mpcc_stride: u32,
    /// The first output's multiplexer.
    pub(crate) output_mux: u32,
    /// Bytes from one output's multiplexer to the next one's.
    pub(crate) output_stride: u32,
    /// The first timing generator's control register.
    pub(crate) otg_control: u32,
    /// The first timing generator's master update lock.
    pub(crate) otg_update_lock: u32,
    /// Bytes from one timing generator's registers to the next one's.
    pub(crate) otg_stride: u32,
    /// The memory hub's frame buffer location base.
    pub(crate) fb_base: u32,
    /// The memory hub's frame buffer location top.
    pub(crate) fb_top: u32,
}

impl Layout {
    /// The highest byte offset this layout names, so a mapping can be checked
    /// to cover all of it.
    pub(crate) const fn extent(&self) -> u32 {
        let last_pipe = (self.pipes as u32).saturating_sub(1);
        let hubp = self.hubp.highest() + last_pipe * self.pipe_stride;
        let mpcc = self.mpcc.control + last_pipe * self.mpcc_stride;
        let outputs =
            self.output_mux + (self.outputs as u32).saturating_sub(1) * self.output_stride;
        let otgs = self.otg_update_lock
            + (self.timing_generators as u32).saturating_sub(1) * self.otg_stride;
        max(
            max(max(hubp, mpcc), max(outputs, otgs)),
            max(self.fb_base, self.fb_top),
        )
    }
}

/// The larger of two offsets.
const fn max(a: u32, b: u32) -> u32 {
    if a > b { a } else { b }
}

/// One pipe's HUBP registers: the HUBP proper, its request and return
/// blocks, and its cursor.
#[derive(Debug)]
pub(crate) struct Hubp {
    /// `DCSURF_SURFACE_CONFIG`.
    pub(crate) surface_config: u32,
    /// `DCSURF_TILING_CONFIG`.
    pub(crate) tiling: u32,
    /// `DCSURF_PRI_VIEWPORT_START`.
    pub(crate) viewport_start: u32,
    /// `DCSURF_PRI_VIEWPORT_DIMENSION`.
    pub(crate) viewport_size: u32,
    /// `DCHUBP_REQ_SIZE_CONFIG`.
    pub(crate) request_size: u32,
    /// `DCHUBP_CNTL`.
    pub(crate) control: u32,
    /// `HUBP_CLK_CNTL`.
    pub(crate) clock: u32,
    /// `DCSURF_SURFACE_PITCH`.
    pub(crate) pitch: u32,
    /// `VMID_SETTINGS_0`.
    pub(crate) vmid: u32,
    /// `DCSURF_PRIMARY_SURFACE_ADDRESS`.
    pub(crate) address: u32,
    /// `DCSURF_PRIMARY_SURFACE_ADDRESS_HIGH`.
    pub(crate) address_high: u32,
    /// `DCSURF_SURFACE_CONTROL`.
    pub(crate) surface_control: u32,
    /// `DCSURF_FLIP_CONTROL`.
    pub(crate) flip: u32,
    /// `HUBPRET_CONTROL`.
    pub(crate) crossbar: u32,
    /// `CURSOR_CONTROL`.
    pub(crate) cursor: u32,
}

impl Hubp {
    /// The highest of these offsets.
    const fn highest(&self) -> u32 {
        let a = max(
            max(self.surface_config, self.tiling),
            max(self.viewport_start, self.viewport_size),
        );
        let b = max(
            max(self.request_size, self.control),
            max(self.clock, self.pitch),
        );
        let c = max(
            max(self.vmid, self.address),
            max(self.address_high, self.surface_control),
        );
        let d = max(max(self.flip, self.crossbar), self.cursor);
        max(max(a, b), max(c, d))
    }
}

/// One MPCC's registers.
#[derive(Debug)]
pub(crate) struct Mpcc {
    /// `MPCC_TOP_SEL`: which pipe feeds this MPCC.
    pub(crate) top: u32,
    /// `MPCC_BOT_SEL`: the MPCC below this one.
    pub(crate) bottom: u32,
    /// `MPCC_CONTROL`.
    pub(crate) control: u32,
}

/// `DCHUBP_CNTL`.
#[bitfield(u32)]
struct HubpControl {
    /// `HUBP_BLANK_EN`: the pipe fetches nothing.
    blank: bool,
    #[bits(31)]
    __: u32,
}

/// `HUBP_CLK_CNTL`.
#[bitfield(u32)]
struct HubpClock {
    /// `HUBP_CLOCK_ENABLE`.
    enabled: bool,
    #[bits(31)]
    __: u32,
}

/// `DCSURF_SURFACE_CONFIG`.
#[bitfield(u32)]
struct SurfaceConfig {
    /// `SURFACE_PIXEL_FORMAT`.
    #[bits(7)]
    pixel_format: u8,
    #[bits(1)]
    __: u8,
    /// `ROTATION_ANGLE`: none, a quarter turn, a half turn or three quarters.
    #[bits(2)]
    rotation: u8,
    /// `H_MIRROR_EN`.
    mirror: bool,
    #[bits(21)]
    __: u32,
}

/// `DCSURF_TILING_CONFIG`.
#[bitfield(u32)]
struct Tiling {
    /// `SW_MODE`: the swizzle the image is stored in, linear at zero.
    #[bits(5)]
    swizzle: u8,
    #[bits(27)]
    __: u32,
}

/// `DCSURF_PRI_VIEWPORT_START` and `DCSURF_PRI_VIEWPORT_DIMENSION`, which
/// share a layout.
#[bitfield(u32)]
struct Extent {
    /// Column, or width.
    #[bits(14)]
    horizontal: u16,
    #[bits(2)]
    __: u8,
    /// Row, or height.
    #[bits(14)]
    vertical: u16,
    #[bits(2)]
    __: u8,
}

/// `DCHUBP_REQ_SIZE_CONFIG`.
#[bitfield(u32)]
struct RequestSize {
    /// `SWATH_HEIGHT`.
    #[bits(3)]
    swath_height: u8,
    #[bits(29)]
    __: u32,
}

/// `DCSURF_SURFACE_PITCH`.
#[bitfield(u32)]
struct Pitch {
    /// `PITCH`: pixels per row, less one.
    #[bits(14)]
    pixels: u16,
    #[bits(2)]
    __: u8,
    /// `META_PITCH`: the compression metadata's, less one.
    #[bits(14)]
    meta: u16,
    #[bits(2)]
    __: u8,
}

/// `VMID_SETTINGS_0`.
#[bitfield(u32)]
struct Vmid {
    /// `VMID`: the address space the pipe fetches through, the physical one
    /// at zero.
    #[bits(4)]
    id: u8,
    #[bits(28)]
    __: u32,
}

/// `DCSURF_SURFACE_CONTROL`.
#[bitfield(u32)]
struct SurfaceControl {
    /// `PRIMARY_SURFACE_TMZ`.
    primary_tmz: bool,
    /// `PRIMARY_SURFACE_DCC_EN`.
    primary_dcc: bool,
    /// `PRIMARY_SURFACE_DCC_IND_BLK`.
    #[bits(2)]
    primary_block: u8,
    /// `PRIMARY_SURFACE_TMZ_C`.
    primary_tmz_chroma: bool,
    /// `PRIMARY_SURFACE_DCC_IND_BLK_C`.
    #[bits(2)]
    primary_block_chroma: u8,
    __: bool,
    /// `SECONDARY_SURFACE_TMZ`.
    secondary_tmz: bool,
    /// `SECONDARY_SURFACE_DCC_EN`.
    secondary_dcc: bool,
    /// `SECONDARY_SURFACE_DCC_IND_BLK`.
    #[bits(2)]
    secondary_block: u8,
    /// `SECONDARY_SURFACE_TMZ_C`.
    secondary_tmz_chroma: bool,
    /// `SECONDARY_SURFACE_DCC_IND_BLK_C`.
    #[bits(2)]
    secondary_block_chroma: u8,
    __: bool,
    /// `PRIMARY_META_SURFACE_TMZ`.
    primary_meta_tmz: bool,
    /// `PRIMARY_META_SURFACE_TMZ_C`.
    primary_meta_tmz_chroma: bool,
    /// `SECONDARY_META_SURFACE_TMZ`.
    secondary_meta_tmz: bool,
    /// `SECONDARY_META_SURFACE_TMZ_C`.
    secondary_meta_tmz_chroma: bool,
    #[bits(12)]
    __: u16,
}

/// `DCSURF_FLIP_CONTROL`.
#[bitfield(u32)]
struct FlipControl {
    /// `SURFACE_UPDATE_LOCK`: address writes do not latch while set.
    update_lock: bool,
    /// `SURFACE_FLIP_TYPE`: a new address latches at once rather than at the
    /// next frame.
    immediate: bool,
    #[bits(30)]
    __: u32,
}

/// `HUBPRET_CONTROL`.
#[bitfield(u32)]
struct Crossbar {
    #[bits(20)]
    __: u32,
    /// `CROSSBAR_SRC_CB_B`.
    #[bits(2)]
    blue: u8,
    /// `CROSSBAR_SRC_CR_R`: which channel of the stored pixel is red.
    #[bits(2)]
    red: u8,
    #[bits(8)]
    __: u8,
}

/// `CURSOR_CONTROL`.
#[bitfield(u32)]
struct Cursor {
    /// `CURSOR_ENABLE`.
    enabled: bool,
    #[bits(31)]
    __: u32,
}

/// `MPCC_TOP_SEL`, `MPCC_BOT_SEL` and `MPC_OUT_MUX`, each of
/// which names one of a handful of units.
#[bitfield(u32)]
struct Selection {
    /// The unit, or [`NONE`].
    #[bits(4)]
    index: u8,
    #[bits(28)]
    __: u32,
}

/// `MPCC_CONTROL`.
#[bitfield(u32)]
struct Blend {
    /// `MPCC_MODE`.
    #[bits(2)]
    mode: u8,
    #[bits(2)]
    __: u8,
    /// `MPCC_ALPHA_BLND_MODE`.
    #[bits(2)]
    alpha_mode: u8,
    #[bits(10)]
    __: u16,
    /// `MPCC_GLOBAL_ALPHA`.
    global_alpha: u8,
    /// `MPCC_GLOBAL_GAIN`.
    global_gain: u8,
}

/// `OTG_CONTROL`.
#[bitfield(u32)]
struct OtgControl {
    /// `OTG_MASTER_EN`: the timing generator runs.
    enabled: bool,
    #[bits(31)]
    __: u32,
}

/// `OTG_MASTER_UPDATE_LOCK`.
#[bitfield(u32)]
struct UpdateLock {
    /// `OTG_MASTER_UPDATE_LOCK`: nothing in the generator's pipes latches.
    locked: bool,
    #[bits(31)]
    __: u32,
}

/// `MMMC_VM_FB_LOCATION_BASE` and `_TOP`.
#[bitfield(u32)]
struct FbLocation {
    /// The address, in units of [`FB_GRANULE`].
    #[bits(24)]
    granule: u32,
    #[bits(8)]
    __: u8,
}

/// What a selection holds when it names no unit.
const NONE: u8 = 0xF;

/// The swizzle mode of a linear image.
const LINEAR: u8 = 0;

/// `MPCC_ALPHA_BLND_MODE` taking the layer's alpha from `MPCC_GLOBAL_ALPHA`
/// alone.
const GLOBAL_ALPHA: u8 = 2;

/// The bits a frame buffer location is shifted by: it is kept in 16 MiB
/// units.
const FB_GRANULE: u32 = 24;

/// `CROSSBAR_SRC_CR_R` reading red from the third channel, as `ARGB` stores
/// it. Any other value is the swapped `ABGR`.
const RED_THIRD: u8 = 3;

/// `SURFACE_PIXEL_FORMAT` values, which name the depth; the crossbar names
/// the order.
mod pixel {
    /// Eight bits per channel.
    pub(super) const ARGB8888: u8 = 8;
    /// Ten bits per channel.
    pub(super) const ARGB2101010: u8 = 10;
    /// Half-precision floating point per channel.
    pub(super) const ARGB16161616F: u8 = 24;
    /// Sixteen-bit unsigned normalized per channel.
    pub(super) const ARGB16161616: u8 = 26;
}

/// One image the engine scans out as a bottom layer, and the pipes that fetch
/// it — more than one where an output is split across pipes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Image {
    /// The pipes fetching it, one bit each.
    pub(crate) pipes: u8,
    /// Its pixel layout, as the pipes already read it.
    pub(crate) format: Format,
    /// Pixels per row of memory.
    pub(crate) pitch: u32,
    /// The part of it the pipes' viewports cover, in its own pixels.
    pub(crate) covered: Rect,
    /// The address the first pipe was fetching it from, for the report.
    pub(crate) address: u64,
}

/// Everything the engine scans out, as [`Engine::survey`] found it.
#[derive(Debug, Default)]
pub(crate) struct Survey {
    /// The images, up to one per pipe.
    pub(crate) images: [Option<Image>; MAX_PIPES],
    /// The MPCCs blending a layer over a bottom layer, one bit each.
    pub(crate) overlays: u8,
    /// Pipes left alone because their image is in a format not drawn here,
    /// one bit each.
    pub(crate) unsupported: u8,
}

/// Where each pipe that is to show a report should fetch it from, worked out
/// by the caller from a [`Survey`].
#[derive(Debug, Default)]
pub(crate) struct Plan {
    /// The address for each pipe, or `None` to leave it alone.
    pub(crate) addresses: [Option<u64>; MAX_PIPES],
    /// The MPCCs to make transparent, one bit each.
    pub(crate) overlays: u8,
}

/// One engine, through its register aperture.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Engine<'a> {
    registers: &'a Registers,
    layout: &'static Layout,
}

impl<'a> Engine<'a> {
    /// The engine `layout` describes, reached through `registers`.
    pub(crate) const fn new(registers: &'a Registers, layout: &'static Layout) -> Self {
        Self { registers, layout }
    }

    /// The memory-controller address video memory begins at.
    ///
    /// # Errors
    ///
    /// A [`Refusal`] if the memory hub reports no frame buffer.
    pub(crate) fn frame_buffer(&self) -> Result<u64, Refusal> {
        let read = |offset| self.registers.read(offset).map(FbLocation::from_bits);
        let (Some(base), Some(top)) = (read(self.layout.fb_base), read(self.layout.fb_top)) else {
            return Err(Refusal("the frame buffer location is not mapped"));
        };
        if top.granule() < base.granule() {
            return Err(Refusal("the memory hub reports no frame buffer"));
        }
        Ok(u64::from(base.granule()) << FB_GRANULE)
    }

    /// Finds every bottom layer the engine scans out and every layer blended
    /// over one.
    pub(crate) fn survey(&self) -> Survey {
        let mut survey = Survey::default();
        for output in 0..self.layout.outputs {
            let head = self.select(self.layout.output_mux, self.layout.output_stride, output);
            let Some(bottom) = self.bottom(head, &mut survey.overlays) else {
                continue;
            };
            let Some(pipe) = self
                .select(self.layout.mpcc.top, self.layout.mpcc_stride, bottom)
                .filter(|&pipe| pipe < self.layout.pipes)
            else {
                continue;
            };
            if !self.fetching(pipe) {
                continue;
            }
            match self.image(pipe) {
                Some(image) => merge(&mut survey.images, image),
                None => survey.unsupported |= 1 << pipe,
            }
        }
        survey
    }

    /// Releases every update lock, hides every overlay `plan` names and
    /// points every pipe it names at its new address.
    pub(crate) fn show(&self, plan: &Plan) {
        for otg in 0..self.layout.timing_generators {
            let stride = u32::from(otg) * self.layout.otg_stride;
            let running = self
                .registers
                .read(self.layout.otg_control + stride)
                .is_some_and(|control| OtgControl::from_bits(control).enabled());
            if running {
                self.update(self.layout.otg_update_lock + stride, |lock| {
                    UpdateLock::from_bits(lock).with_locked(false).into_bits()
                });
            }
        }
        for mpcc in (0..self.layout.pipes).filter(|mpcc| plan.overlays & (1 << mpcc) != 0) {
            let at = self.layout.mpcc.control + u32::from(mpcc) * self.layout.mpcc_stride;
            self.update(at, |blend| {
                Blend::from_bits(blend)
                    .with_alpha_mode(GLOBAL_ALPHA)
                    .with_global_alpha(0)
                    .into_bits()
            });
        }
        for (pipe, address) in (0..self.layout.pipes).zip(plan.addresses) {
            if let Some(address) = address {
                self.point(pipe, address);
            }
        }
    }

    /// Points `pipe` at a linear, uncompressed image at `address`, latching
    /// at once.
    fn point(&self, pipe: u8, address: u64) {
        let hubp = &self.layout.hubp;
        let at = |offset: u32| offset + u32::from(pipe) * self.layout.pipe_stride;
        self.update(at(hubp.cursor), |cursor| {
            Cursor::from_bits(cursor).with_enabled(false).into_bits()
        });
        self.update(at(hubp.flip), |flip| {
            FlipControl::from_bits(flip)
                .with_update_lock(false)
                .with_immediate(true)
                .into_bits()
        });
        self.update(at(hubp.request_size), |size| {
            RequestSize::from_bits(size)
                .with_swath_height(0)
                .into_bits()
        });
        self.update(at(hubp.tiling), |tiling| {
            Tiling::from_bits(tiling).with_swizzle(LINEAR).into_bits()
        });
        self.update(at(hubp.surface_control), |control| {
            SurfaceControl::from_bits(control)
                .with_primary_tmz(false)
                .with_primary_dcc(false)
                .with_primary_block(0)
                .with_primary_tmz_chroma(false)
                .with_primary_block_chroma(0)
                .with_secondary_tmz(false)
                .with_secondary_dcc(false)
                .with_secondary_block(0)
                .with_secondary_tmz_chroma(false)
                .with_secondary_block_chroma(0)
                .with_primary_meta_tmz(false)
                .with_primary_meta_tmz_chroma(false)
                .with_secondary_meta_tmz(false)
                .with_secondary_meta_tmz_chroma(false)
                .into_bits()
        });
        self.update(at(hubp.pitch), |pitch| {
            Pitch::from_bits(pitch).with_meta(0).into_bits()
        });
        self.update(at(hubp.vmid), |vmid| {
            Vmid::from_bits(vmid).with_id(0).into_bits()
        });
        let [low, high] = split(address);
        // The high half first: the write of the low half is what latches the
        // address.
        self.registers.write(at(hubp.address_high), high);
        self.registers.write(at(hubp.address), low);
    }

    /// The last MPCC of the list headed by `head`, collecting every MPCC
    /// above it into `overlays`.
    ///
    /// The walk is bounded by the number of MPCCs, so a list a stopped driver
    /// left looping cannot hold it.
    fn bottom(&self, head: Option<u8>, overlays: &mut u8) -> Option<u8> {
        let mut current = head.filter(|&mpcc| mpcc < self.layout.pipes)?;
        for _ in 0..self.layout.pipes {
            match self
                .select(self.layout.mpcc.bottom, self.layout.mpcc_stride, current)
                .filter(|&below| below < self.layout.pipes)
            {
                Some(below) => {
                    *overlays |= 1 << current;
                    current = below;
                }
                None => return Some(current),
            }
        }
        None
    }

    /// Whether `pipe`'s HUBP is clocked and fetching.
    fn fetching(&self, pipe: u8) -> bool {
        let hubp = &self.layout.hubp;
        let stride = u32::from(pipe) * self.layout.pipe_stride;
        let clocked = self
            .registers
            .read(hubp.clock + stride)
            .is_some_and(|clock| HubpClock::from_bits(clock).enabled());
        let blank = self
            .registers
            .read(hubp.control + stride)
            .is_none_or(|control| HubpControl::from_bits(control).blank());
        clocked && !blank
    }

    /// What `pipe` fetches, or `None` for a format not drawn here.
    fn image(&self, pipe: u8) -> Option<Image> {
        let hubp = &self.layout.hubp;
        let read = |offset: u32| {
            self.registers
                .read(offset + u32::from(pipe) * self.layout.pipe_stride)
        };
        let config = SurfaceConfig::from_bits(read(hubp.surface_config)?);
        // A quarter turn either way scans the image by columns, which the
        // engine cannot do from linear memory (the mode library refuses
        // `dm_sw_linear` with `dm_vert` scan): that screen keeps what it shows.
        // A half turn and a mirror scan by rows, backwards, and the report is
        // drawn the way the guest drew its own image, so the engine turns it
        // upright again.
        if config.rotation() & 1 != 0 {
            return None;
        }
        let crossbar = Crossbar::from_bits(read(hubp.crossbar)?);
        let depth = match config.pixel_format() {
            pixel::ARGB8888 => Depth::Bits8,
            pixel::ARGB2101010 => Depth::Bits10,
            pixel::ARGB16161616F => Depth::Half,
            pixel::ARGB16161616 => Depth::Unorm16,
            _ => return None,
        };
        let order = if crossbar.red() == RED_THIRD {
            Order::BlueLow
        } else {
            Order::RedLow
        };
        let start = Extent::from_bits(read(hubp.viewport_start)?);
        let size = Extent::from_bits(read(hubp.viewport_size)?);
        let pitch = Pitch::from_bits(read(hubp.pitch)?);
        let address =
            (u64::from(read(hubp.address_high)?) << u32::BITS) | u64::from(read(hubp.address)?);
        Some(Image {
            pipes: 1 << pipe,
            format: Format { depth, order },
            pitch: u32::from(pitch.pixels()) + 1,
            covered: Rect {
                x: u32::from(start.horizontal()),
                y: u32::from(start.vertical()),
                width: u32::from(size.horizontal()),
                height: u32::from(size.vertical()),
            },
            address,
        })
    }

    /// The unit the `index`th selection register at `first`, `stride` bytes
    /// apart, names — or `None` for none.
    fn select(&self, first: u32, stride: u32, index: u8) -> Option<u8> {
        self.registers
            .read(first + u32::from(index) * stride)
            .map(|bits| Selection::from_bits(bits).index())
            .filter(|&unit| unit != NONE)
    }

    /// Rewrites the register at `offset` as `change` makes of its value.
    fn update(&self, offset: u32, change: impl FnOnce(u32) -> u32) {
        if let Some(value) = self.registers.read(offset) {
            self.registers.write(offset, change(value));
        }
    }
}

/// Adds `image` to `images`, joining it to an image of the same address:
/// pipes that split one output between them fetch one image.
fn merge(images: &mut [Option<Image>; MAX_PIPES], image: Image) {
    for slot in images.iter_mut() {
        match slot {
            Some(existing)
                if existing.address == image.address && existing.format == image.format =>
            {
                existing.pipes |= image.pipes;
                existing.pitch = existing.pitch.max(image.pitch);
                existing.covered = union(existing.covered, image.covered);
                return;
            }
            Some(_) => {}
            None => {
                *slot = Some(image);
                return;
            }
        }
    }
}

/// The smallest rectangle holding both.
fn union(a: Rect, b: Rect) -> Rect {
    let left = a.x.min(b.x);
    let top = a.y.min(b.y);
    let right = (a.x + a.width).max(b.x + b.width);
    let bottom = (a.y + a.height).max(b.y + b.height);
    Rect {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    }
}

/// An address as the low and high doublewords the address registers take.
const fn split(address: u64) -> [u32; 2] {
    let bytes = address.to_le_bytes();
    [
        u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
        u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
    ]
}

#[cfg(test)]
mod tests {
    //! The arithmetic that does not need a controller.

    use display::{Depth, Format, Order, Rect};

    use super::{Image, MAX_PIPES, merge, split, union};

    fn image(pipe: u8, address: u64, x: u32, width: u32) -> Image {
        Image {
            pipes: 1 << pipe,
            format: Format {
                depth: Depth::Bits8,
                order: Order::BlueLow,
            },
            pitch: 2560,
            covered: Rect {
                x,
                y: 0,
                width,
                height: 1440,
            },
            address,
        }
    }

    #[test]
    fn pipes_splitting_one_output_join_into_one_image() {
        let mut images = [None; MAX_PIPES];
        merge(&mut images, image(0, 0x1000, 0, 1280));
        merge(&mut images, image(1, 0x1000, 1280, 1280));
        merge(&mut images, image(2, 0x9000, 0, 1920));
        let joined = images[0].expect("the first image");
        assert_eq!(joined.pipes, 0b11);
        assert_eq!(joined.covered.width, 2560);
        assert_eq!(images[1].expect("the second image").pipes, 0b100);
        assert!(images[2].is_none());
    }

    #[test]
    fn a_union_holds_both() {
        let a = Rect {
            x: 10,
            y: 10,
            width: 10,
            height: 10,
        };
        let b = Rect {
            x: 0,
            y: 15,
            width: 5,
            height: 20,
        };
        assert_eq!(
            union(a, b),
            Rect {
                x: 0,
                y: 10,
                width: 20,
                height: 25
            }
        );
    }

    #[test]
    fn the_address_splits_low_half_first() {
        assert_eq!(split(0x0000_0080_1234_5600), [0x1234_5600, 0x80]);
    }
}
