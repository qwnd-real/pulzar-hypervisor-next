//! The table as the controller keeps it: what the guest wrote, what it reads
//! back, and what a write is allowed to change.
//!
//! Three of the bits in an entry are the controller's rather than software's,
//! so what the guest wrote and what the guest reads are deliberately two
//! operations. Which bits exist in which entry is [`Entry::writable`]'s, and
//! what any of it does to real hardware is [`crate::hardware::sources`]'s.

use core::sync::atomic::Ordering;

use crate::{
    hardware::sources,
    registers::{
        Vlapic,
        lvt::{Entry, Lvt, MASKED, TimerMode},
    },
};

impl Vlapic {
    /// One local-vector-table entry as the guest last wrote it.
    ///
    /// What the guest programmed, which is what every source is programmed onto
    /// real hardware from. A guest *reading* the register gets
    /// [`Vlapic::lvt_readback`] instead, because three of the bits in it are
    /// hardware's to report rather than software's to set.
    pub(crate) fn lvt(&self, entry: Entry) -> Lvt {
        Lvt::from_bits(self.lvt[entry.index()].load(Ordering::Acquire))
    }

    /// One local-vector-table entry as the guest reads it.
    ///
    /// Two bits of an entry are the controller's and not software's, and both
    /// are answered from the real entry rather than from anything stored here —
    /// because the source behind the entry is the real one, and the real
    /// controller is what maintains them. The delivery-status bit says a
    /// delivery from this source has been accepted and not yet handed to the
    /// processor, and the remote-IRR bit says a level-triggered interrupt from
    /// this pin has been accepted and not yet acknowledged.
    ///
    /// The mask bit is answered from the stored entry, always. The real entry
    /// may be masked for a reason of this hypervisor's rather than of the
    /// architecture's — a delivery mode or a vector it refuses to put on
    /// hardware, or a programming failure — and answering with that would be a
    /// mask bit the guest never wrote. Software changes one field of one of
    /// these registers by reading the whole of it, changing the field and
    /// writing it back, so an invented mask bit does not merely mislead: the
    /// guest's next write stores it, and the source is off for good with the
    /// guest's own registers saying it asked for that. Where a configuration is
    /// refused, the log is what says so and the register file says nothing —
    /// [`crate::hardware::sources`] carries that as a limitation.
    ///
    /// That includes the performance-counter entry. AMD's controller does not
    /// mask it when a counter overflows (volume 2, sections 13.2.3.2 and
    /// 16.4.3: an overflow raises the interrupt under the mask, and what stops
    /// counting is the counters' own freeze), so a guest written for this
    /// controller never unmasks it in its handler and must not find it masked.
    pub(crate) fn lvt_readback(&self, entry: Entry) -> Lvt {
        let stored = self.lvt(entry);
        let Some(source) = sources::source_of(entry) else {
            return stored;
        };
        let Ok(real) = apic::local().and_then(|local| local.source(source)) else {
            return stored;
        };
        reported(entry, stored, real.pending(), real.remote_irr())
    }

    /// Takes a write to a local-vector-table entry, and answers with what the
    /// entry became.
    ///
    /// Three rules the architecture states about writes here, all enforced:
    /// bits the entry reserves are dropped rather than stored; while the
    /// controller is software-disabled the mask bit cannot be cleared; and a
    /// timer entry that crosses into or out of deadline mode leaves the initial
    /// count behind, because the count registers stop meaning anything there
    /// and hardware clears them as the mode changes. A guest coming back to
    /// a counting mode must not find an old count waiting to start a timer
    /// it never asked for.
    pub(crate) fn write_lvt(&self, entry: Entry, value: u32) -> Lvt {
        let mut kept = value & entry.writable(self.model);
        if !self.software_enabled() {
            kept |= MASKED;
        }
        let was = self.lvt[entry.index()].swap(kept, Ordering::AcqRel);
        if entry == Entry::Timer && waits_for_a_deadline(was) != waits_for_a_deadline(kept) {
            self.timer_initial.store(0, Ordering::Release);
        }
        Lvt::from_bits(kept)
    }

    /// Whether a write of `value` would stop this entry's source delivering.
    ///
    /// Asked before the write, because the answer decides an ordering rather
    /// than a value: real hardware has to stop delivering before the register
    /// file says it has, and only this direction needs it. Masking an entry
    /// that is already masked changes nothing, and unmasking needs no
    /// ordering at all — a masked source cannot fire, so hardware may catch
    /// up afterwards.
    pub(crate) fn masks(&self, entry: Entry, value: u32) -> bool {
        masking(self.lvt(entry), Lvt::from_bits(value))
    }
}

/// What a guest reads from `entry`, which holds `stored`, while its real source
/// reports a delivery `pending` and, for a pin, a level interrupt awaiting its
/// acknowledgement as `remote_irr`.
///
/// Everything but the two report bits is the stored entry's, the mask bit
/// included; remote IRR exists only in the two pin entries.
const fn reported(entry: Entry, stored: Lvt, pending: bool, remote_irr: bool) -> Lvt {
    stored
        .with_send_pending(pending)
        .with_remote_irr(entry.is_pin() && remote_irr)
}

/// Whether going from one value of an entry to another stops a source that was
/// delivering.
///
/// Written out because it is the whole of the ordering rule above and the only
/// part of it that can be checked without a controller.
const fn masking(stored: Lvt, wanted: Lvt) -> bool {
    !stored.masked() && wanted.masked()
}

/// Whether a timer entry selects the mode that counts nothing, and so the mode
/// the count registers mean nothing in.
fn waits_for_a_deadline(entry: u32) -> bool {
    timer_mode(entry) == Some(TimerMode::Deadline)
}

/// The timer mode encoded in a raw local-vector-table entry.
fn timer_mode(entry: u32) -> Option<TimerMode> {
    TimerMode::from_bits(Lvt::from_bits(entry).timer_mode())
}

#[cfg(test)]
mod tests {
    //! The one decision here that needs no controller is which writes have to
    //! reach hardware before they reach the register file, and it is the one a
    //! mistake in lets an interrupt be accepted on a source the guest has
    //! already masked.

    use descriptors::Vector;

    use super::{masking, reported};
    use crate::registers::lvt::{Entry, Lvt};

    #[test]
    fn a_readback_takes_its_mask_from_the_guest_and_its_reports_from_the_source() {
        // Every entry, both mask states, both report bits: the mask is the
        // guest's whatever the source says, and the performance-counter entry
        // is not masked by an overflow on this controller.
        for entry in Entry::ALL {
            for masked in [false, true] {
                for (pending, remote) in
                    [(false, false), (true, false), (false, true), (true, true)]
                {
                    let stored = Lvt::new()
                        .with_vector(Vector::new(0x40))
                        .with_masked(masked);
                    let read = reported(entry, stored, pending, remote);
                    assert_eq!(read.masked(), masked, "{entry:?}");
                    assert_eq!(read.vector(), Vector::new(0x40), "{entry:?}");
                    assert_eq!(read.send_pending(), pending, "{entry:?}");
                    assert_eq!(read.remote_irr(), remote && entry.is_pin(), "{entry:?}");
                }
            }
        }
    }

    #[test]
    fn only_a_write_that_stops_a_delivering_source_is_ordered_against_hardware() {
        let armed = Lvt::new().with_vector(Vector::new(0x30));
        let masked = armed.with_masked(true);
        assert!(masking(armed, masked), "the one that has to go first");
        assert!(!masking(masked, masked), "already masked, nothing stops");
        assert!(!masking(masked, armed), "arming needs no ordering");
        assert!(!masking(armed, armed), "nothing about masking changed");
    }

    #[test]
    fn what_else_the_write_changes_takes_no_part() {
        // The vector, the delivery mode and the wiring bits all move with a mask
        // bit that does not, and none of them is a source that stops delivering.
        let armed = Lvt::new().with_vector(Vector::new(0x30));
        let elsewhere = Lvt::new()
            .with_vector(Vector::new(0x40))
            .with_delivery(0b100)
            .with_level_triggered(true);
        assert!(!masking(armed, elsewhere));
        assert!(masking(armed, elsewhere.with_masked(true)));
    }
}
