<<<OLD
    pub const fn left(&mut self) {
        self.injected = None;
        self.interrupted = None;
    }
===
    pub const fn left(&mut self) {
        self.injected = None;
        self.interrupted = None;
        self.request = None;
        self.window = false;
    }
>>>
