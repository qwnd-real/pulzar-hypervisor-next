//! Navi 23 — the Radeon RX 6600 family — and its DCN 3.0.2 display engine.
//!
//! Register offsets are the engine's own doubleword offsets added to the base
//! of the segment the block is in, as this ASIC's IP discovery places them,
//! and turned into bytes. Both come from the published register headers for
//! DCN 3.0.2 and MMHUB 2.0 and from this ASIC's IP base table.

use crate::dcn30::{Hubp, Layout, Mpcc};

/// The PCI device identifiers of Navi 23 parts, all under AMD's vendor
/// identifier.
pub(crate) const DEVICES: &[u16] = &[
    0x73E0, 0x73E1, 0x73E2, 0x73E3, 0x73E8, 0x73E9, 0x73EA, 0x73EB, 0x73EC, 0x73ED, 0x73EF, 0x73FF,
];

/// The display engine's second register segment, which holds the pipes and
/// timing generators.
const DCN_SEGMENT_2: u32 = 0x0000_34C0;
/// The display engine's third register segment, which holds the MPC.
const DCN_SEGMENT_3: u32 = 0x0000_9000;
/// The memory hub's first register segment.
const MMHUB_SEGMENT_0: u32 = 0x0001_A000;

/// The byte offset of register `offset` in the segment based at `segment`.
const fn at(segment: u32, offset: u32) -> u32 {
    (segment + offset) * 4
}

/// The doublewords from one pipe's HUBP registers to the next one's.
const PIPE_STRIDE: u32 = 0xDC;
/// The doublewords from one MPCC's registers to the next one's.
const MPCC_STRIDE: u32 = 0x20;
/// The doublewords from one output multiplexer to the next.
const OUTPUT_STRIDE: u32 = 0x4;
/// The doublewords from one timing generator's registers to the next one's.
const OTG_STRIDE: u32 = 0x80;

/// The DCN 3.0.2 engine: five pipes, five outputs, five timing generators.
pub(crate) const LAYOUT: Layout = Layout {
    pipes: 5,
    outputs: 5,
    timing_generators: 5,
    hubp: Hubp {
        surface_config: at(DCN_SEGMENT_2, 0x05E5),
        tiling: at(DCN_SEGMENT_2, 0x05E7),
        viewport_start: at(DCN_SEGMENT_2, 0x05E9),
        viewport_size: at(DCN_SEGMENT_2, 0x05EA),
        request_size: at(DCN_SEGMENT_2, 0x05F1),
        control: at(DCN_SEGMENT_2, 0x05F3),
        clock: at(DCN_SEGMENT_2, 0x05F4),
        pitch: at(DCN_SEGMENT_2, 0x0607),
        vmid: at(DCN_SEGMENT_2, 0x0609),
        address: at(DCN_SEGMENT_2, 0x060A),
        address_high: at(DCN_SEGMENT_2, 0x060B),
        surface_control: at(DCN_SEGMENT_2, 0x061A),
        flip: at(DCN_SEGMENT_2, 0x061B),
        crossbar: at(DCN_SEGMENT_2, 0x066C),
        cursor: at(DCN_SEGMENT_2, 0x0678),
    },
    pipe_stride: PIPE_STRIDE * 4,
    mpcc: Mpcc {
        top: at(DCN_SEGMENT_3, 0x0000),
        bottom: at(DCN_SEGMENT_3, 0x0001),
        control: at(DCN_SEGMENT_3, 0x0003),
    },
    mpcc_stride: MPCC_STRIDE * 4,
    output_mux: at(DCN_SEGMENT_3, 0x0580),
    output_stride: OUTPUT_STRIDE * 4,
    otg_control: at(DCN_SEGMENT_2, 0x1B41),
    otg_update_lock: at(DCN_SEGMENT_2, 0x1B8B),
    otg_stride: OTG_STRIDE * 4,
    fb_base: at(MMHUB_SEGMENT_0, 0x086C),
    fb_top: at(MMHUB_SEGMENT_0, 0x086D),
};

#[cfg(test)]
mod tests {
    //! Spot checks against registers of the last pipe and generator, which the
    //! strides have to land on exactly.

    use super::{DCN_SEGMENT_2, DCN_SEGMENT_3, LAYOUT, at};

    #[test]
    fn the_strides_land_on_the_last_units_registers() {
        assert_eq!(
            LAYOUT.hubp.surface_config + 4 * LAYOUT.pipe_stride,
            at(DCN_SEGMENT_2, 0x0955)
        );
        assert_eq!(
            LAYOUT.hubp.surface_control + 4 * LAYOUT.pipe_stride,
            at(DCN_SEGMENT_2, 0x098A)
        );
        assert_eq!(
            LAYOUT.otg_control + 4 * LAYOUT.otg_stride,
            at(DCN_SEGMENT_2, 0x1D41)
        );
        assert_eq!(
            LAYOUT.mpcc.control + 4 * LAYOUT.mpcc_stride,
            at(DCN_SEGMENT_3, 0x0083)
        );
        assert_eq!(
            LAYOUT.output_mux + 4 * LAYOUT.output_stride,
            at(DCN_SEGMENT_3, 0x0590)
        );
    }
}
