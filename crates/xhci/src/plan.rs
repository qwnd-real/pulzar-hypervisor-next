//! Which pages of a controller's BAR are intercepted, and how.
//!
//! Interception works a page at a time, so each 4 KiB page of the BAR gets
//! the strictest mode anything on it needs: the capability and operational
//! registers and the runtime registers are read back virtualized, so every
//! access to them is intercepted; the doorbell array and the MSI-X table need
//! only their writes seen. A controller whose doorbells share a page with
//! registers intercepted for reads pays an exit for every access there: its
//! layout is reported as the slow shape.

use core::ops::Range;

use crate::hc::Geometry;

/// Bytes of a page.
const PAGE: u64 = 4096;

/// Bytes from the operational registers to the first port register set
/// (xHCI Table 5-18).
const PORT_SETS: u64 = 0x400;

/// Bytes of a port register set.
const PORT_SET_BYTES: u64 = 0x10;

/// Bytes from the runtime registers to the first interrupter set (xHCI Table
/// 5-35).
const INTERRUPTERS: u64 = 0x20;

/// Bytes of an interrupter register set.
const INTERRUPTER_BYTES: u64 = 0x20;

/// Bytes of a doorbell.
const DOORBELL_BYTES: u64 = 4;

/// Regions a plan has at most.
pub const REGIONS: usize = 16;

/// What accesses to a region are intercepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Trap {
    /// Writes; reads reach the controller unintercepted.
    Writes,
    /// Every access.
    Everything,
}

/// Contiguous pages of the BAR intercepted alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    /// Bytes from the BAR's start to its first page.
    pub offset: u64,
    /// Its bytes, whole pages.
    pub bytes: u64,
    /// What is intercepted.
    pub trap: Trap,
}

/// The regions of a BAR to intercept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// The regions, in the order of the BAR.
    pub regions: heapless::Vec<Region, REGIONS>,
    /// Whether the doorbells share a page with registers intercepted for
    /// reads.
    pub slow: bool,
}

/// What the page at `page` (its first byte) needs, given each range of the
/// BAR and what it needs.
fn need(page: u64, needs: &[(Range<u64>, Trap)]) -> Option<Trap> {
    let span = page..page + PAGE;
    needs
        .iter()
        .filter(|(range, _)| range.start < span.end && span.start < range.end)
        .map(|(_, trap)| *trap)
        .max()
}

/// The plan for a BAR of `bytes` bytes holding a controller of `geometry`,
/// with its MSI-X table, and pending bit array, at `msix` if it is there.
#[must_use]
pub fn plan(geometry: &Geometry, bytes: u64, msix: Option<Range<u64>>) -> Plan {
    let operational =
        0..geometry.operational + PORT_SETS + u64::from(geometry.max_ports) * PORT_SET_BYTES;
    let runtime = geometry.runtime
        ..geometry.runtime
            + INTERRUPTERS
            + u64::from(geometry.max_interrupters) * INTERRUPTER_BYTES;
    let doorbells = geometry.doorbells
        ..geometry.doorbells + (u64::from(geometry.max_slots) + 1) * DOORBELL_BYTES;
    let mut needs = heapless::Vec::<(Range<u64>, Trap), 4>::new();
    let _ = needs.push((operational, Trap::Everything));
    let _ = needs.push((runtime, Trap::Everything));
    let _ = needs.push((doorbells.clone(), Trap::Writes));
    if let Some(msix) = msix {
        let _ = needs.push((msix, Trap::Writes));
    }
    let mut plan = Plan {
        regions: heapless::Vec::new(),
        slow: false,
    };
    for page in (0..bytes.div_ceil(PAGE)).map(|page| page * PAGE) {
        let Some(trap) = need(page, &needs) else {
            continue;
        };
        if trap == Trap::Everything && doorbells.start < page + PAGE && page < doorbells.end {
            plan.slow = true;
        }
        match plan.regions.last_mut() {
            Some(last) if last.trap == trap && last.offset + last.bytes == page => {
                last.bytes += PAGE;
            }
            _ => {
                let _ = plan.regions.push(Region {
                    offset: page,
                    bytes: PAGE,
                    trap,
                });
            }
        }
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::{Region, Trap, plan};
    use crate::{hc::Geometry, layout::ContextStride};

    /// A controller laid out with `doorbells` where its doorbell array is.
    fn geometry(doorbells: u64) -> Geometry {
        Geometry {
            operational: 0x80,
            runtime: 0x2000,
            doorbells,
            max_slots: 64,
            max_interrupters: 8,
            max_ports: 8,
            addressing_64: true,
            context_stride: ContextStride::Bytes32,
        }
    }

    #[test]
    fn each_page_is_intercepted_as_the_strictest_thing_on_it_needs() {
        let plan = plan(&geometry(0x3000), 0x10000, Some(0x8000..0x8100));
        assert!(!plan.slow);
        assert_eq!(
            plan.regions.as_slice(),
            [
                Region {
                    offset: 0,
                    bytes: 0x1000,
                    trap: Trap::Everything
                },
                Region {
                    offset: 0x2000,
                    bytes: 0x1000,
                    trap: Trap::Everything
                },
                Region {
                    offset: 0x3000,
                    bytes: 0x1000,
                    trap: Trap::Writes
                },
                Region {
                    offset: 0x8000,
                    bytes: 0x1000,
                    trap: Trap::Writes
                },
            ]
        );
    }

    #[test]
    fn doorbells_on_a_page_read_back_virtualized_are_the_slow_shape() {
        let plan = plan(&geometry(0x2800), 0x4000, None);
        assert!(plan.slow);
        assert_eq!(
            plan.regions.as_slice(),
            [
                Region {
                    offset: 0,
                    bytes: 0x1000,
                    trap: Trap::Everything
                },
                Region {
                    offset: 0x2000,
                    bytes: 0x1000,
                    trap: Trap::Everything
                },
            ]
        );
    }
}
