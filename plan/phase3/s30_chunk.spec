/// Bytes in the reserved chunk.
pub const CHUNK_SIZE: u64 = 64 << 20;
@@@@
/// Bytes in the reserved chunk.
///
/// Twice as much where the guest may run guests of its own, because the tables
/// its guests' memory is composed into, the blocks they run with and the pages
/// that write-protecting the guest's own tables splits all come out of here —
/// and none of them exists in an image that cannot run a guest's guest.
pub const CHUNK_SIZE: u64 = if cfg!(feature = "nested") {
    128 << 20
} else {
    64 << 20
};
@@@@
/// fails at the first check rather than at a misread bitmap.
pub const LAYOUT: u64 = 2;
@@@@
/// fails at the first check rather than at a misread bitmap.
///
/// The arrangement depends on the chunk's size as well, since the frame
/// allocator's state grows with it, and the size is checked beside this rather
/// than folded into it: a pair of images that disagree about the size fail on
/// the size, which names what really differs.
pub const LAYOUT: u64 = 3;
@@@@
/// Space set aside for the physical frame allocator's state.
pub const FRAME_STATE_SIZE: u64 = 4 * FRAME_SIZE;
@@@@
/// Space set aside for the physical frame allocator's state.
///
/// Whole frames of exactly what the allocator needs for the chunk's frame
/// count, so that the chunk's size is the one number this follows rather than a
/// second one that has to be kept large enough for it.
pub const FRAME_STATE_SIZE: u64 =
    as_u64(buddy::state_bytes(CHUNK_FRAMES)).next_multiple_of(FRAME_SIZE);
@@@@
use crate::{as_usize, buddy};
@@@@
use crate::{as_u64, as_usize, buddy};
