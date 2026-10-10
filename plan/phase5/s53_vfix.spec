<<<OLD
            pause_filter: self.view.features().contains(SvmFeatures::PAUSE_FILTER),
            pause_threshold: self
                .view
                .features()
                .contains(SvmFeatures::PAUSE_FILTER_THRESHOLD),
===
            pause_filter: self
                .view
                .features()
                .intersection(SvmFeatures::PAUSE_FILTER | SvmFeatures::PAUSE_FILTER_THRESHOLD),
>>>
