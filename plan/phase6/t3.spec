<<<OLD
//! Everything here is done under one lock, taken to build or retire a
//! composed table, to pass on a write the guest made to a watched page, and to
//! compare composed tables against the guest's — never to describe an address
//! under tables that already exist.
===
//! Everything here is done under one lock, taken to build or retire a
//! composed table, to hold a page or let it go, to pass on a write the guest
//! made to a watched page, and to compare composed tables against the guest's
//! — never to describe an address under tables that already exist.
>>>
