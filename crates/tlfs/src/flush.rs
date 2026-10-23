//! The calls that flush translations, and the processors that owe a flush
//! because of one.
//!
//! # What the calls name
//!
//! The four calls a guest flushes its own linear translations with name an
//! address space, flags, and processors: by a mask of the first sixty-four,
//! or — the `Ex` forms — by a sparse set of banks of sixty-four each, whose
//! banks are the call's variable-sized header. The lists' elements, the
//! address space and the flags that narrow the flush are not looked at here:
//! everything a named processor holds of the caller's guest is flushed, which
//! is never less than was asked for.
//!
//! The two calls a hypervisor flushes its guests' nested translations with
//! name a set of nested tables, by the root it puts in its guests' control
//! blocks, and for the list form ranges of the guest's guest's addresses in
//! it — again flushed whole.
//!
//! # Who owes a flush
//!
//! A flush asked for by a guest's guest is a flush of what processors hold of
//! guests' guests that the call's caller names — by its virtual machine's
//! identifier and its own virtual processors' — wherever they ran. The
//! processor's translations are tagged by address space identifier and
//! nothing finer, and the identifiers the guest hands its guests mean the
//! same on every processor, so where such a guest's guest ran last is no
//! answer: a processor its virtual processor left still holds what it
//! cached, under an identifier that may be entered again.
//!
//! So each processor keeps a [`Post`]: the guests' guests it has entered
//! since it last discarded everything it holds of them, a few of them by name
//! and any more as "anyone". A flush marks every processor whose post may
//! hold a guest's guest it names as owing one, and a processor owing one
//! discards everything at its next entry of a guest's guest. A processor that
//! is inside one when it is marked has to be made to leave, which is the
//! exit loop's to do — and the reason the mark is published before the
//! processor's whereabouts are read, as an entering processor publishes its
//! whereabouts before it reads the mark.

use alloc::boxed::Box;
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};

use crate::hypercall::{Code, Input, Status};

/// The flag that names every processor rather than a mask of them.
pub const ALL_PROCESSORS: u64 = 1 << 0;

/// The flags a linear flush may carry: every processor, every address space,
/// only the mappings that are not global, and the extended range format of a
/// list's elements.
const VIRTUAL_FLAGS: u64 = 0b1111;

/// The most banks a sparse set has.
pub const MAX_BANKS: usize = 64;

/// The format of a sparse set that names its processors bank by bank.
const SPARSE: u64 = 0;

/// The format of a sparse set that names every processor.
const EVERY: u64 = 1;

/// The quadwords of the input of a linear flush naming its processors by a
/// mask: the address space, the flags and the mask.
const MASKED_WORDS: usize = 3;

/// The quadwords of the fixed input of one naming them by a sparse set: the
/// address space, the flags, the set's format and its mask of valid banks.
const SPARSE_WORDS: usize = 4;

/// The quadwords of the fixed input of a nested flush: the root and the
/// flags.
const GUEST_PHYSICAL_WORDS: usize = 2;

/// A set of virtual processors, as a call names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VpSet {
    /// Every processor.
    all: bool,
    /// Which banks the set has.
    valid: u64,
    /// The banks it has, lowest first.
    banks: [u64; MAX_BANKS],
}

impl VpSet {
    /// Every processor.
    pub const ALL: Self = Self {
        all: true,
        valid: 0,
        banks: [0; MAX_BANKS],
    };

    /// The processors of the first sixty-four that `mask` names.
    #[must_use]
    pub const fn masked(mask: u64) -> Self {
        let mut banks = [0; MAX_BANKS];
        banks[0] = mask;
        Self {
            all: false,
            valid: 1,
            banks,
        }
    }

    /// Whether the set names processor `vp`.
    #[must_use]
    pub const fn contains(&self, vp: u32) -> bool {
        if self.all {
            return true;
        }
        let bank = vp / u64::BITS;
        if bank >= u64::BITS || self.valid & (1 << bank) == 0 {
            return false;
        }
        let below = (self.valid & ((1 << bank) - 1)).count_ones() as usize;
        self.banks[below] & (1 << (vp % u64::BITS)) != 0
    }
}

/// How many quadwords the input of the linear flush `input` names takes,
/// fixed and variable-sized header together.
#[must_use]
pub const fn virtual_words(input: Input) -> usize {
    if Code::of(input).sparse() {
        SPARSE_WORDS + input.variable_header() as usize
    } else {
        MASKED_WORDS
    }
}

/// The processors the linear flush `input` names, out of `words`, its input
/// as quadwords however it was passed.
///
/// A mask of zero names every processor, as it does for the hypervisors
/// that guests have come to rely on that from.
///
/// # Errors
///
/// [`Status::InvalidHypercallInput`] for input shorter than the call needs, a
/// variable-sized header that is not one quadword per bank, or a set in no
/// format; [`Status::InvalidParameter`] for a flag no flush has.
pub fn virtual_flush(input: Input, words: &[u64]) -> Result<VpSet, Status> {
    let short = Status::InvalidHypercallInput;
    let flags = *words.get(1).ok_or(short)?;
    if flags & !VIRTUAL_FLAGS != 0 {
        return Err(Status::InvalidParameter);
    }
    if !Code::of(input).sparse() {
        let mask = *words.get(2).ok_or(short)?;
        return Ok(if flags & ALL_PROCESSORS != 0 || mask == 0 {
            VpSet::ALL
        } else {
            VpSet::masked(mask)
        });
    }
    let Some(&[format, valid]) = words.get(2..SPARSE_WORDS) else {
        return Err(short);
    };
    let count = valid.count_ones() as usize;
    if usize::from(input.variable_header()) != count {
        return Err(short);
    }
    match format {
        EVERY => Ok(VpSet::ALL),
        SPARSE => {
            let named = words.get(SPARSE_WORDS..SPARSE_WORDS + count).ok_or(short)?;
            let mut banks = [0; MAX_BANKS];
            banks[..count].copy_from_slice(named);
            Ok(VpSet {
                all: false,
                valid,
                banks,
            })
        }
        _ => Err(short),
    }
}

/// What a nested flush names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuestPhysicalFlush {
    /// The root of the nested tables, as the caller puts it in its guests'
    /// control blocks.
    pub address_space: u64,
    /// How many elements of the list are done once it is: all of them.
    pub reps: u16,
}

/// What the nested flush `input` names, out of the first two quadwords of
/// its input, however they were passed.
///
/// # Errors
///
/// [`Status::InvalidHypercallInput`] for input shorter than that, or
/// [`Status::InvalidParameter`] for flags, of which none is defined.
pub fn guest_physical_flush(input: Input, words: &[u64]) -> Result<GuestPhysicalFlush, Status> {
    let Some(&[address_space, flags]) = words.get(..GUEST_PHYSICAL_WORDS) else {
        return Err(Status::InvalidHypercallInput);
    };
    if flags != 0 {
        return Err(Status::InvalidParameter);
    }
    Ok(GuestPhysicalFlush {
        address_space,
        reps: if Code::of(input).repeats() {
            input.rep_count()
        } else {
            0
        },
    })
}

/// A guest's guest, as a flush names it: its virtual machine's identifier and
/// its virtual processor's, both as the guest gave them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tag {
    /// The virtual machine.
    pub vm: u64,
    /// The virtual processor.
    pub vp: u32,
}

/// Every processor's post.
#[derive(Debug)]
pub struct Posts {
    posts: Box<[Post]>,
}

impl Posts {
    /// A post for each of `processors` processors, each having entered no
    /// guest's guest and owing nothing.
    #[must_use]
    pub fn new(processors: usize) -> Self {
        Self {
            posts: (0..processors).map(|_| Post::new()).collect(),
        }
    }

    /// The post of the processor at index `index` of the roster.
    #[must_use]
    pub fn post(&self, index: usize) -> Option<&Post> {
        self.posts.get(index)
    }

    /// Marks every processor that may hold translations of a guest's guest of
    /// virtual machine `vm` whose virtual processor `set` names as owing a
    /// flush.
    pub fn owe(&self, vm: u64, set: &VpSet) {
        for post in &self.posts {
            if post.holds(vm, set) {
                post.owed.store(true, Ordering::Release);
            }
        }
    }

    /// Marks every processor as owing a flush.
    pub fn owe_all(&self) {
        for post in &self.posts {
            post.owed.store(true, Ordering::Release);
        }
    }

    /// Whether the processor at index `index` still owes a flush.
    #[must_use]
    pub fn owed(&self, index: usize) -> bool {
        self.posts
            .get(index)
            .is_some_and(|post| post.owed.load(Ordering::Acquire))
    }
}

/// One processor's record of the guests' guests it has entered since it last
/// discarded everything it held of them, and whether it owes that discard.
///
/// Written by its own processor alone, read by any that flushes. A reader
/// racing a writer may read a tag half written; it can only be one the
/// processor is about to enter, of which it holds nothing yet — or one it is
/// overwriting because it has just discarded everything.
#[derive(Debug)]
#[repr(align(64))]
pub struct Post {
    /// Whether the processor owes a discard at its next entry of a guest's
    /// guest.
    owed: AtomicBool,
    /// How many tags are recorded, or [`ANYONE`] where more were entered than
    /// fit.
    count: AtomicU8,
    /// The recorded tags' virtual processors.
    vps: [AtomicU32; TAGS],
    /// Their virtual machines.
    vms: [AtomicU64; TAGS],
}

impl Post {
    /// Nothing entered, nothing owed.
    const fn new() -> Self {
        Self {
            owed: AtomicBool::new(false),
            count: AtomicU8::new(0),
            vps: [const { AtomicU32::new(0) }; TAGS],
            vms: [const { AtomicU64::new(0) }; TAGS],
        }
    }

    /// Takes whether the processor owes a discard, answering it — and where
    /// it does, forgets every tag, since the discard it is about to make
    /// leaves nothing of any of them. Asked by the processor on its way into
    /// a guest's guest, after it has published that it is entering.
    pub fn settle(&self) -> bool {
        if !self.owed.swap(false, Ordering::AcqRel) {
            return false;
        }
        self.count.store(0, Ordering::Release);
        true
    }

    /// Records that the processor is entering the guest's guest `tag`.
    /// Asked by the processor itself, before the entry.
    pub fn record(&self, tag: Tag) {
        let count = self.count.load(Ordering::Relaxed);
        if count == ANYONE {
            return;
        }
        let count = usize::from(count);
        let recorded = (0..count).any(|at| {
            self.vms[at].load(Ordering::Relaxed) == tag.vm
                && self.vps[at].load(Ordering::Relaxed) == tag.vp
        });
        if recorded {
            return;
        }
        let Some((vm, vp)) = self.vms.get(count).zip(self.vps.get(count)) else {
            self.count.store(ANYONE, Ordering::Release);
            return;
        };
        vm.store(tag.vm, Ordering::Relaxed);
        vp.store(tag.vp, Ordering::Relaxed);
        // Releasing, so that a reader that finds the count finds the tag.
        self.count.store(next(count), Ordering::Release);
    }

    /// Whether the processor may hold translations of a guest's guest of
    /// virtual machine `vm` whose virtual processor `set` names.
    fn holds(&self, vm: u64, set: &VpSet) -> bool {
        let count = self.count.load(Ordering::Acquire);
        if count == ANYONE {
            return true;
        }
        (0..usize::from(count)).any(|at| {
            self.vms[at].load(Ordering::Relaxed) == vm
                && set.contains(self.vps[at].load(Ordering::Relaxed))
        })
    }
}

/// How many tags a post records by name.
const TAGS: usize = 4;

/// A post's count where more guests' guests were entered than it records.
const ANYONE: u8 = u8::MAX;

/// The count after one more tag is recorded at `count`.
const fn next(count: usize) -> u8 {
    // Below `TAGS`, which a byte holds with room to spare.
    let [low, ..] = (count + 1).to_le_bytes();
    low
}

#[cfg(test)]
mod tests {
    //! The calls' inputs, and who owes a flush for one.

    use super::{
        ALL_PROCESSORS, GuestPhysicalFlush, Posts, TAGS, Tag, VpSet, guest_physical_flush,
        virtual_flush, virtual_words,
    };
    use crate::hypercall::{Code, Input, Status};

    fn input(code: Code, header: u16) -> Input {
        Input::new()
            .with_code(code.bits())
            .with_variable_header(header)
    }

    #[test]
    fn a_mask_names_the_first_sixty_four_and_zero_names_everyone() {
        let space = input(Code::FLUSH_VIRTUAL_ADDRESS_SPACE, 0);
        assert_eq!(virtual_words(space), 3);
        let set = virtual_flush(space, &[0, 0, 0b1010]).expect("valid");
        assert!(set.contains(1) && set.contains(3));
        assert!(!set.contains(0) && !set.contains(2) && !set.contains(64));
        assert_eq!(virtual_flush(space, &[0, 0, 0]), Ok(VpSet::ALL));
        assert_eq!(
            virtual_flush(space, &[0, ALL_PROCESSORS, 1]),
            Ok(VpSet::ALL)
        );
        assert_eq!(
            virtual_flush(space, &[0, 1 << 4, 1]),
            Err(Status::InvalidParameter)
        );
        assert_eq!(
            virtual_flush(space, &[0, 0]),
            Err(Status::InvalidHypercallInput)
        );
    }

    #[test]
    fn a_sparse_set_names_processors_bank_by_bank() {
        let ex = input(Code::FLUSH_VIRTUAL_ADDRESS_LIST_EX, 2);
        assert_eq!(virtual_words(ex), 6);
        // Banks 1 and 3: processors 64 + 0 and 192 + 5.
        let set = virtual_flush(ex, &[0, 0, 0, 0b1010, 1, 1 << 5]).expect("valid");
        assert!(set.contains(64) && set.contains(197));
        assert!(!set.contains(0) && !set.contains(65) && !set.contains(128));
        assert!(!set.contains(u32::MAX));
        assert_eq!(
            virtual_flush(ex, &[0, 0, 0, 0b1, 1, 1]),
            Err(Status::InvalidHypercallInput),
            "one bank, two quadwords of header"
        );
        assert_eq!(
            virtual_flush(ex, &[0, 0, 0, 0b1010, 1]),
            Err(Status::InvalidHypercallInput),
            "a bank short"
        );
        assert_eq!(
            virtual_flush(ex, &[0, 0, 7, 0b1010, 1, 1]),
            Err(Status::InvalidHypercallInput),
            "no such format"
        );
        let every = input(Code::FLUSH_VIRTUAL_ADDRESS_SPACE_EX, 0);
        assert_eq!(virtual_flush(every, &[0, 0, 1, 0]), Ok(VpSet::ALL));
    }

    #[test]
    fn a_nested_flush_names_its_root_and_finishes_its_list() {
        let space = input(Code::FLUSH_GUEST_PHYSICAL_ADDRESS_SPACE, 0);
        assert_eq!(
            guest_physical_flush(space, &[0x5000, 0]),
            Ok(GuestPhysicalFlush {
                address_space: 0x5000,
                reps: 0
            })
        );
        let list = input(Code::FLUSH_GUEST_PHYSICAL_ADDRESS_LIST, 0).with_rep_count(9);
        assert_eq!(
            guest_physical_flush(list, &[0x5000, 0]).map(|flush| flush.reps),
            Ok(9)
        );
        assert_eq!(
            guest_physical_flush(space, &[0x5000, 1]),
            Err(Status::InvalidParameter)
        );
        assert_eq!(
            guest_physical_flush(space, &[0x5000]),
            Err(Status::InvalidHypercallInput)
        );
    }

    #[test]
    fn a_flush_marks_the_processors_that_entered_a_named_guest() {
        let posts = Posts::new(3);
        let tag = |vm, vp| Tag { vm, vp };
        posts.post(0).expect("post").record(tag(7, 1));
        posts.post(1).expect("post").record(tag(7, 2));
        posts.post(2).expect("post").record(tag(8, 1));
        posts.owe(7, &VpSet::masked(0b10));
        assert_eq!(
            [posts.owed(0), posts.owed(1), posts.owed(2)],
            [true, false, false]
        );
        posts.owe(7, &VpSet::ALL);
        assert_eq!(
            [posts.owed(0), posts.owed(1), posts.owed(2)],
            [true, true, false]
        );
        assert!(!posts.owed(3), "no such processor");
    }

    #[test]
    fn settling_forgets_every_guest_and_owes_nothing_more() {
        let posts = Posts::new(1);
        let post = posts.post(0).expect("post");
        post.record(Tag { vm: 1, vp: 1 });
        assert!(!post.settle(), "nothing owed");
        posts.owe(1, &VpSet::ALL);
        assert!(post.settle());
        assert!(!post.settle());
        posts.owe(1, &VpSet::ALL);
        assert!(!posts.owed(0), "forgotten with the discard");
    }

    #[test]
    fn a_full_post_holds_anyone() {
        let posts = Posts::new(1);
        let post = posts.post(0).expect("post");
        for vp in 0..=u32::try_from(TAGS).expect("small") {
            post.record(Tag { vm: 1, vp });
            post.record(Tag { vm: 1, vp });
        }
        posts.owe(99, &VpSet::masked(1 << 40));
        assert!(posts.owed(0));
    }
}
