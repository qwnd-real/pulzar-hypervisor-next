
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
