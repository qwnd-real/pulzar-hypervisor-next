//! The registers as a driver reaches them: by offset and width.

/// How many bytes an access moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Width {
    /// One byte.
    Byte,
    /// Two bytes.
    Word,
    /// Four bytes: the access every register is meant to be reached with.
    Dword,
    /// Eight bytes: the access a register holding an address is meant to be
    /// written with (xHCI §5.1).
    Qword,
}

impl Width {
    /// Bytes the access moves.
    pub(crate) const fn bytes(self) -> u64 {
        match self {
            Self::Byte => 1,
            Self::Word => 2,
            Self::Dword => 4,
            Self::Qword => 8,
        }
    }

    /// The bits of a value the access moves.
    pub(crate) const fn mask(self) -> u64 {
        match self {
            Self::Byte => 0xFF,
            Self::Word => 0xFFFF,
            Self::Dword => 0xFFFF_FFFF,
            Self::Qword => u64::MAX,
        }
    }
}

/// A controller's registers, reached as a driver reaches them.
///
/// An implementation is shared by everything that touches the controller, so
/// it takes `&self`.
pub(crate) trait Mmio {
    /// Reads `width` bytes at `offset` into the BAR.
    fn read(&self, offset: u64, width: Width) -> u64;

    /// Writes the low `width` bytes of `value` at `offset` into the BAR.
    fn write(&self, offset: u64, width: Width, value: u64);
}
