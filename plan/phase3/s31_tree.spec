            spa: entry::frame(at.value) + offset,
@@@@
            spa: entry::leaf_frame(at.value, at.level) + offset,
@@@@
    /// The entry describing the `level` region containing `gpa`, as the verdict
    /// says that region is.
    fn describes(&self, verdict: Verdict, level: Level, gpa: PhysAddr) -> u64 {
        let base = gpa.align_down(level.span());
        encode(Entry::Leaf {
            kind: verdict.kind,
            level,
            frame: self.behind(verdict, base),
        })
    }
@@@@
    /// The entry describing the `level` region containing `gpa`, as the verdict
    /// says that region is.
    ///
    /// Write-back, as every entry describing the guest's own memory is: the
    /// identity element of the combination with the guest's own type.
    fn describes(&self, verdict: Verdict, level: Level, gpa: PhysAddr) -> u64 {
        let base = gpa.align_down(level.span());
        encode(Entry::Leaf {
            kind: verdict.kind,
            level,
            frame: self.behind(verdict, base),
            memory: PatIndex::WRITE_BACK,
        })
    }
@@@@
            Some(entry::narrowed(at.value, below, slot))
@@@@
            Some(entry::narrowed(at.value, at.level, below, slot))
@@@@
use log::info;
use paging::{DirectMap, as_usize};
@@@@
use log::info;
use paging::{DirectMap, as_usize, cpu::PatIndex};
