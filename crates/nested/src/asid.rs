//! The address-space identifiers a guest hands its own guests, as the
//! identifiers the processor tags their translations with.
//!
//! The guest is told how many identifiers there are and uses them as a
//! hypervisor does: zero for its own translations, one up to that count less
//! one for its guests'. The processor's identifiers are this hypervisor's, so
//! each of the guest's is mapped onto one of a block set aside for the purpose
//! — by addition, with no table and nothing to allocate. Identifier `a` of the
//! guest's is identifier `base + a − 1` of the processor's, on every processor
//! alike: a broadcast invalidation the guest's guest makes on one processor
//! then reaches exactly the processors that hold its translations, as it would
//! on a machine of the guest's own.

/// How the guest's identifiers map onto the processor's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AsidMap {
    /// The processor's identifier for the guest's own translations.
    own: u32,
    /// The processor's identifier for the guest's identifier one.
    base: u32,
    /// How many identifiers the guest is told of, its own zero included.
    count: u32,
}

impl AsidMap {
    /// The map giving a guest whose own translations carry `own` the `count`
    /// identifiers it is told of, its guests' being the processor's `base` up.
    ///
    /// `None` unless the block is one the processor could hand out: `count` at
    /// least two, so that the guest has an identifier to give a guest at all;
    /// `base` not zero, which is the host's; the whole block within range and
    /// clear of `own`.
    #[must_use]
    pub const fn new(own: u32, base: u32, count: u32) -> Option<Self> {
        if count < MINIMUM_COUNT || base == HOST {
            return None;
        }
        let Some(last) = base.checked_add(count - MINIMUM_COUNT) else {
            return None;
        };
        if own >= base && own <= last {
            return None;
        }
        Some(Self { own, base, count })
    }

    /// How many identifiers the guest is told of.
    #[must_use]
    pub const fn advertised(&self) -> u32 {
        self.count
    }

    /// The processor's identifier for the guest's identifier `asid`, or `None`
    /// for zero, which is the guest's own, and for one the guest was never
    /// told of.
    #[must_use]
    pub const fn translated(&self, asid: u32) -> Option<u32> {
        if asid == HOST || asid >= self.count {
            return None;
        }
        Some(self.base + (asid - 1))
    }

    /// The processor's identifier whose translations the guest's `INVLPGA`
    /// naming `asid` invalidates, or `None` where it invalidates nothing.
    ///
    /// Zero names the guest's own translations, as it names a hypervisor's own
    /// on a machine of the guest's; an identifier the guest was never told of
    /// tags nothing.
    #[must_use]
    pub const fn invalidated(&self, asid: u32) -> Option<u32> {
        if asid == HOST {
            return Some(self.own);
        }
        self.translated(asid)
    }
}

/// The identifier that is a hypervisor's own, at every level.
const HOST: u32 = 0;

/// The fewest identifiers that leave a guest one to give a guest of its own.
const MINIMUM_COUNT: u32 = 2;

#[cfg(test)]
mod tests {
    //! The map's arithmetic at both ends of the block, and the blocks it
    //! refuses.

    use super::AsidMap;

    #[test]
    fn the_guests_identifiers_land_on_the_block() {
        let map = AsidMap::new(1, 2, 16).expect("a block clear of the guest's own");
        assert_eq!(map.advertised(), 16);
        assert_eq!(map.translated(0), None);
        assert_eq!(map.translated(1), Some(2));
        assert_eq!(map.translated(15), Some(16));
        assert_eq!(map.translated(16), None);
        assert_eq!(map.translated(u32::MAX), None);
    }

    #[test]
    fn invalidating_zero_is_the_guests_own() {
        let map = AsidMap::new(1, 2, 16).expect("a block clear of the guest's own");
        assert_eq!(map.invalidated(0), Some(1));
        assert_eq!(map.invalidated(3), Some(4));
        assert_eq!(map.invalidated(16), None);
    }

    #[test]
    fn a_block_the_processor_could_not_hand_out_is_refused() {
        assert_eq!(AsidMap::new(1, 2, 1), None, "no identifier for a guest");
        assert_eq!(AsidMap::new(1, 0, 16), None, "the host's identifier");
        assert_eq!(AsidMap::new(5, 2, 16), None, "the guest's own inside");
        assert_eq!(AsidMap::new(1, u32::MAX, 3), None, "past the last");
        assert!(AsidMap::new(1, u32::MAX, 2).is_some());
        assert!(AsidMap::new(17, 2, 16).is_some());
    }
}
