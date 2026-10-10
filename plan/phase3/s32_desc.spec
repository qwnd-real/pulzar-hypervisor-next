        let footprint = self.footprint();
        info!(
            "{who}: npt is built out of {footprint} frames of the chunk, {} KiB, against a budget \
             of {FRAME_BUDGET}",
            footprint * as_usize(chunk::FRAME_SIZE) / 1024,
        );
        if footprint > FRAME_BUDGET {
@@@@
        let footprint = self.footprint();
        // What watching pages cost has a limit of its own, so it is not held
        // against the budget for describing the guest's memory.
        let tracking = self.tracking();
        info!(
            "{who}: npt is built out of {footprint} frames of the chunk, {} KiB, against a budget \
             of {FRAME_BUDGET} besides the {tracking} spent on watched pages",
            footprint * as_usize(chunk::FRAME_SIZE) / 1024,
        );
        if footprint.saturating_sub(tracking) > FRAME_BUDGET {
@@@@
        info!(
            "{who}: npt has spent {} of {TRACKING_BUDGET} table frames describing pages whose \
             writes are watched",
            self.tracking(),
        );
@@@@
        info!(
            "{who}: npt has spent {tracking} of {TRACKING_BUDGET} table frames describing pages \
             whose writes are watched"
        );
