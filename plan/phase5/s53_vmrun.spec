<<<OLD
            tlbsync: self.view.features().contains(SvmFeatures::INVLPGB_TLBSYNC),
===
            tlbsync: self.view.features().contains(SvmFeatures::INVLPGB_TLBSYNC),
            pause_filter: self.view.features().contains(SvmFeatures::PAUSE_FILTER),
            pause_threshold: self
                .view
                .features()
                .contains(SvmFeatures::PAUSE_FILTER_THRESHOLD),
>>>
