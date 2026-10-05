//! The frames composed tables are built out of, and when one may be built
//! again.
//!
//! One run of the chunk, carved at bring-up and never given back, so that the
//! largest consumer of the chunk a guest's guests have is bounded by
//! construction rather than by how much of the chunk happens to be free.
//!
//! # Three places a frame can be
//!
//! **Free**, in a list nothing walks. **Kept aside** by one processor, a few at
//! a time, so that describing an address never waits for another processor and
//! never runs out part-way: a processor tops its own list up before it starts,
//! and takes from it while it holds tables half-built. **Retired**, unreachable
//! from any root but possibly still being read — by the processor's page
//! walker, which caches entries above a leaf as well as the leaf, and by
//! another processor describing an address, which read the entry naming the
//! table before it was taken away.
//!
//! A retired frame becomes free only once both readers are done with it. The
//! first is a barrier, which makes every processor inside the guest leave it
//! and discard what it cached. The second is [`Pool::synchronize`]: every
//! processor says, on a word of its own, when it is reading composed tables,
//! and a retired frame waits for every processor that was reading when it was
//! taken away to have stopped.

use alloc::boxed::Box;
use core::{
    hint,
    ptr::NonNull,
    sync::atomic::{AtomicU32, AtomicU64, Ordering, fence},
};

use paging::{DirectMap, Frames, as_usize, chunk};
use spin::Mutex;
use x86_64::PhysAddr;

use crate::{
    NptError,
    frames::{List, here},
    tree::walk,
};

/// The frames of the run, where each of them is, and who is reading composed
/// tables.
#[derive(Debug)]
pub(crate) struct Pool {
    /// The first frame of the run.
    base: PhysAddr,
    /// How many frames the run holds.
    count: u32,
    /// The window the frames are reached through.
    window: DirectMap,
    /// For each frame on the free list or the retired list, the one after it.
    links: &'static [AtomicU32],
    /// The frames nothing holds.
    free: Mutex<Chain>,
    /// How many those are, for a reader without the lock.
    free_count: AtomicU32,
    /// The frames waiting for every reader to be done with them.
    retired: Mutex<Chain>,
    /// How many those are, for a reader without the lock.
    retired_count: AtomicU32,
    /// A few free frames for each processor.
    reserves: Box<[List]>,
    /// Whether each processor is reading composed tables, as a count that is
    /// odd while it is.
    readers: Box<[Reader]>,
}

/// A list of frames, threaded through [`Pool::links`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct Chain {
    /// The first frame, or [`NONE`].
    head: u32,
    /// How many frames it holds.
    len: u32,
}

impl Chain {
    /// A list of no frames.
    const EMPTY: Self = Self { head: NONE, len: 0 };

    /// How many frames it holds.
    pub(crate) const fn len(self) -> u32 {
        self.len
    }
}

/// One processor's word saying whether it is reading composed tables.
///
/// A cache line each, because a processor writes its own around every
/// description it makes.
#[derive(Debug)]
#[repr(align(64))]
struct Reader {
    /// Odd while the processor is reading.
    count: AtomicU64,
}

/// A processor reading composed tables, until this is dropped.
///
/// What [`Pool::synchronize`] waits for. A frame that stopped being reachable
/// before this was made cannot be reached through anything read while it
/// lives, and one that stops being reachable while it lives is not reused until
/// it is gone.
#[derive(Debug)]
pub(crate) struct Reading<'a> {
    /// The word of the processor reading.
    count: &'a AtomicU64,
}

impl Drop for Reading<'_> {
    fn drop(&mut self) {
        // Releasing, so that nothing read while reading is reordered after the
        // word saying the reading is over.
        let count = self.count.load(Ordering::Relaxed);
        self.count.store(count.wrapping_add(1), Ordering::Release);
    }
}

impl Pool {
    /// A run of `1 << ORDER` frames out of `frames`, every one of them free,
    /// for a machine of `processors` processors.
    ///
    /// # Errors
    ///
    /// [`NptError::OutOfFrames`] if the chunk has no run that large, or
    /// [`NptError::Unreachable`] if the window does not reach it.
    pub(crate) fn create(
        frames: &mut Frames,
        window: DirectMap,
        processors: usize,
    ) -> Result<Self, NptError> {
        let base = frames
            .allocate(ORDER)
            .map_err(|_| NptError::OutOfFrames)?
            .start_address();
        let count = 1 << ORDER;
        window
            .reach(base, u64::from(count) * chunk::FRAME_SIZE)
            .map_err(|_| NptError::Unreachable {
                phys: base.as_u64(),
            })?;
        let links = carve::<AtomicU32>(frames, window, as_usize(u64::from(count)))?;
        // SAFETY: the run was carved for these links alone and is never given
        // back, and an `AtomicU32` is valid as the zeroes the allocator wrote.
        let links =
            unsafe { core::slice::from_raw_parts(links.as_ptr(), as_usize(u64::from(count))) };
        for (index, link) in (0..count).zip(links) {
            link.store(index + 1, Ordering::Relaxed);
        }
        // The last frame's link is one past the run, which is what `NONE` is.
        Ok(Self {
            base,
            count,
            window,
            links,
            free: Mutex::new(Chain {
                head: 0,
                len: count,
            }),
            free_count: AtomicU32::new(count),
            retired: Mutex::new(Chain::EMPTY),
            retired_count: AtomicU32::new(0),
            reserves: (0..processors.max(1)).map(|_| List::new()).collect(),
            readers: (0..processors.max(1))
                .map(|_| Reader {
                    count: AtomicU64::new(0),
                })
                .collect(),
        })
    }

    /// Where frame `index` of the run is.
    pub(crate) fn frame(&self, index: u32) -> PhysAddr {
        self.base + u64::from(index) * chunk::FRAME_SIZE
    }

    /// Which frame of the run `frame` is, or `None` for one outside it.
    pub(crate) fn index(&self, frame: PhysAddr) -> Option<u32> {
        let offset = frame.as_u64().checked_sub(self.base.as_u64())?;
        u32::try_from(offset / chunk::FRAME_SIZE)
            .ok()
            .filter(|index| *index < self.count)
    }

    /// How many frames the run holds.
    pub(crate) const fn count(&self) -> u32 {
        self.count
    }

    /// The window the frames are reached through.
    pub(crate) const fn window(&self) -> DirectMap {
        self.window
    }

    /// How many frames are free, as of a moment ago.
    pub(crate) fn free(&self) -> u32 {
        self.free_count.load(Ordering::Relaxed)
    }

    /// How many frames are retired, as of a moment ago.
    pub(crate) fn retired(&self) -> u32 {
        self.retired_count.load(Ordering::Relaxed)
    }

    /// Brings this processor's frames kept aside up to [`KEPT`], out of the
    /// free list, each one zeroed, and answers how many it then holds.
    ///
    /// Zeroed here rather than when it was freed, because a retired frame is
    /// one the page walker may still be reading until a barrier has passed —
    /// and a table built out of one has to start describing nothing.
    pub(crate) fn top_up(&self) -> usize {
        let list = self.mine();
        let mut held = list.held();
        while held < KEPT {
            let Some(index) = self.pop() else {
                break;
            };
            let frame = self.frame(index);
            // A frame of the run, which the window reaches by construction.
            if walk::store_each(self.window, frame, |_| Some(0)).is_err() || !list.give(frame) {
                self.push(index);
                break;
            }
            held += 1;
        }
        held
    }

    /// One of this processor's frames kept aside, zeroed, or `None` where it
    /// has none left.
    pub(crate) fn take(&self) -> Option<u32> {
        self.mine().take().and_then(|frame| self.index(frame))
    }

    /// Puts back a frame taken from this processor's list that nothing ever
    /// reached, still zeroed.
    pub(crate) fn give(&self, index: u32) {
        if !self.mine().give(self.frame(index)) {
            self.push(index);
        }
    }

    /// Adds a frame no root reaches any more to those waiting for every reader
    /// to be done with it.
    pub(crate) fn retire(&self, index: u32) {
        let mut retired = self.retired.lock();
        self.link(index, retired.head);
        retired.head = index;
        retired.len += 1;
        self.retired_count.store(retired.len, Ordering::Relaxed);
    }

    /// Takes every retired frame, for the caller to free once both readers are
    /// done with them.
    pub(crate) fn take_retired(&self) -> Chain {
        let mut retired = self.retired.lock();
        self.retired_count.store(0, Ordering::Relaxed);
        core::mem::replace(&mut *retired, Chain::EMPTY)
    }

    /// Puts every frame of `chain` back among the retired, because a barrier
    /// for them could not be passed.
    pub(crate) fn requeue(&self, chain: Chain) {
        let mut at = chain.head;
        while at != NONE {
            let next = self.next(at);
            self.retire(at);
            at = next;
        }
    }

    /// Frees every frame of `chain`.
    ///
    /// The caller has passed a barrier since the frames stopped being
    /// reachable, and [`Pool::synchronize`] since.
    pub(crate) fn recycle(&self, chain: Chain) {
        let mut at = chain.head;
        while at != NONE {
            let next = self.next(at);
            self.push(at);
            at = next;
        }
    }

    /// Says that this processor is reading composed tables, until what this
    /// answers is dropped.
    ///
    /// The store, the fence and the reads that follow are this side of the
    /// same handshake a barrier makes with a processor entering the guest:
    /// [`Pool::synchronize`] either sees the odd count and waits for it, or
    /// the reads that follow see the table already taken away.
    pub(crate) fn read(&self) -> Reading<'_> {
        let count = &self.readers[here(self.readers.len())].count;
        let now = count.load(Ordering::Relaxed);
        count.store(now.wrapping_add(1), Ordering::Relaxed);
        fence(Ordering::SeqCst);
        Reading { count }
    }

    /// Waits for every processor that was reading composed tables when this
    /// was called to have stopped.
    ///
    /// Not to be called while reading: a processor would be waiting for
    /// itself.
    pub(crate) fn synchronize(&self) {
        fence(Ordering::SeqCst);
        for reader in &self.readers {
            let seen = reader.count.load(Ordering::Acquire);
            if seen & 1 == 0 {
                continue;
            }
            while reader.count.load(Ordering::Acquire) == seen {
                hint::spin_loop();
            }
        }
    }

    /// This processor's frames kept aside.
    fn mine(&self) -> &List {
        &self.reserves[here(self.reserves.len())]
    }

    /// One free frame, or `None` where there are none.
    fn pop(&self) -> Option<u32> {
        let mut free = self.free.lock();
        let index = free.head;
        if index == NONE {
            return None;
        }
        free.head = self.next(index);
        free.len -= 1;
        self.free_count.store(free.len, Ordering::Relaxed);
        Some(index)
    }

    /// Frees one frame.
    fn push(&self, index: u32) {
        let mut free = self.free.lock();
        self.link(index, free.head);
        free.head = index;
        free.len += 1;
        self.free_count.store(free.len, Ordering::Relaxed);
    }

    /// The frame after `index` on whichever list it is on.
    fn next(&self, index: u32) -> u32 {
        self.links
            .get(as_usize(u64::from(index)))
            .map_or(NONE, |link| link.load(Ordering::Relaxed))
    }

    /// Makes `next` the frame after `index`.
    fn link(&self, index: u32, next: u32) {
        if let Some(link) = self.links.get(as_usize(u64::from(index))) {
            link.store(next, Ordering::Relaxed);
        }
    }
}

/// Room for `count` values of `T`, in zeroed frames carved out of `frames`
/// for the life of the machine, reached through `window`.
///
/// Answered as a pointer rather than a slice, for the caller to make the one
/// reference to it that the use it was carved for wants — shared or exclusive.
///
/// # Errors
///
/// [`NptError::OutOfFrames`] if the chunk has no run large enough, or
/// [`NptError::Unreachable`] if the window does not reach it.
pub(crate) fn carve<T>(
    frames: &mut Frames,
    window: DirectMap,
    count: usize,
) -> Result<NonNull<T>, NptError> {
    let bytes = size_of::<T>() * count.max(1);
    let pages = bytes.div_ceil(as_usize(chunk::FRAME_SIZE));
    let order = usize::try_from(pages.next_power_of_two().trailing_zeros())
        .map_err(|_| NptError::OutOfFrames)?;
    let base = frames
        .allocate(order)
        .map_err(|_| NptError::OutOfFrames)?
        .start_address();
    window
        .bytes_ptr::<T>(base, bytes)
        .map_err(|_| NptError::Unreachable {
            phys: base.as_u64(),
        })
}

/// The order of the run: 8 192 frames, 32 MiB.
const ORDER: usize = 13;

/// How many frames each processor keeps aside: more than one description can
/// take, which is a table at each of the three levels below the root, and one
/// more for a root.
pub(crate) const KEPT: usize = 4;

/// The end of a list of frames: one past the last frame of the run.
const NONE: u32 = 1 << ORDER;

const _: () = assert!(
    KEPT <= 16,
    "a processor's frames kept aside fit one list of frames"
);

#[cfg(test)]
mod tests {
    //! Where a frame of the pool goes and comes back from, over a run of host
    //! memory standing in for the chunk.

    use x86_64::structures::paging::PageTableIndex;

    use super::{KEPT, Pool};
    use crate::tree::walk;

    #[test]
    fn a_frame_retired_comes_back_zeroed_only_once_recycled() {
        let (mut frames, window) = crate::tests::reserved();
        let pool = Pool::create(&mut frames, window, 1).expect("a pool");
        let count = pool.count();
        assert_eq!(pool.free(), count, "every frame starts free");

        assert_eq!(pool.top_up(), KEPT, "a processor keeps a few aside");
        assert_eq!(pool.free(), count - 4);
        let taken: [u32; KEPT] = core::array::from_fn(|_| pool.take().expect("a frame kept"));
        assert_eq!(pool.take(), None, "and has no more than it kept");
        for &table in &taken {
            let frame = pool.frame(table);
            assert!(
                !walk::any(window, frame, |value| value != 0).expect("the window reaches it"),
                "a frame handed out describes nothing"
            );
            walk::store(window, frame, PageTableIndex::new(7), 0xDEAD_0001)
                .expect("the window reaches it");
            pool.retire(table);
        }
        assert_eq!(pool.retired(), 4);
        assert_eq!(pool.free(), count - 4, "a retired frame is not free");

        pool.synchronize();
        pool.recycle(pool.take_retired());
        assert_eq!((pool.retired(), pool.free()), (0, count));
        pool.top_up();
        while let Some(table) = pool.take() {
            assert!(
                !walk::any(window, pool.frame(table), |value| value != 0)
                    .expect("the window reaches it"),
                "and one handed out again describes nothing, whatever it held"
            );
        }
    }
}
