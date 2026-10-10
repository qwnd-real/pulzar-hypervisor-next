<<<OLD
/// One page, and the tables shadowing it.
#[derive(Debug)]
#[repr(C)]
struct Slot {
===
/// One page, and the tables shadowing it.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
struct Slot {
>>>
<<<OLD
    /// Takes `shadow`'s registration for `page` away, and stops watching the
    /// page's writes where that was the last one.
    ///
    /// Giving the writes back grants permission, so it owes nothing; a failure
    /// to give them back leaves the page watched by nothing, whose writes fault
    /// and are let through by whoever answers them.
===
    /// Takes `shadow`'s registration for `page` away, and stops watching the
    /// page's writes where that was the last one and nothing holds the page.
>>>
