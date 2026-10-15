//! The pages of a controller the guest reaches through the layer: each answers
//! the guest's accesses to the registers, the doorbells and the MSI-X table
//! on it.

use core::ops::Range;

use emulate::{Capability, Data, Device, Hardware, Read, Write};

use super::{Adopted, stir};
use crate::{
    Identity,
    mmio::{Commit, Width},
};

/// What a region of pages holds.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Holds {
    /// Pages of the controller's BAR, the region starting `start` bytes into
    /// it; the MSI-X table lies at `table` there, if it is in that BAR.
    Bar {
        /// Where the region starts in the BAR.
        start: u64,
        /// Where the MSI-X table is in the BAR.
        table: Option<Range<u64>>,
    },
    /// Pages of another BAR holding the MSI-X table, which lies at `table`
    /// into the region.
    Table {
        /// Where the table lies in the region.
        table: Range<u64>,
    },
}

/// Where an access to a region lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lands {
    /// The controller's registers, this far into its BAR.
    Registers(u64),
    /// The MSI-X table, this far into it.
    Table(u64),
    /// Something the layer leaves alone: the pending bit array, or what else
    /// shares a page with the table.
    Elsewhere,
}

impl Holds {
    /// Where an access `offset` bytes into the region lands.
    fn lands(&self, offset: u64) -> Lands {
        match self {
            Self::Bar { start, table } => {
                let at = start + offset;
                match table {
                    Some(table) if table.contains(&at) => Lands::Table(at - table.start),
                    _ => Lands::Registers(at),
                }
            }
            Self::Table { table } if table.contains(&offset) => Lands::Table(offset - table.start),
            Self::Table { .. } => Lands::Elsewhere,
        }
    }
}

/// A region of a controller's pages.
pub(super) struct Pages {
    /// The controller.
    adopted: &'static Adopted,
    /// What the region holds.
    holds: Holds,
}

impl Pages {
    /// The pages of `adopted`'s BAR from `start` on, its MSI-X table at
    /// `table` in the BAR if it is there.
    pub(super) const fn bar(
        adopted: &'static Adopted,
        start: u64,
        table: Option<Range<u64>>,
    ) -> Self {
        Self {
            adopted,
            holds: Holds::Bar { start, table },
        }
    }

    /// Pages of another BAR of `adopted` holding its MSI-X table at `table`
    /// into them.
    pub(super) const fn table(adopted: &'static Adopted, table: Range<u64>) -> Self {
        Self {
            adopted,
            holds: Holds::Table { table },
        }
    }
}

/// The width of an access as the layer takes it, or `None` for one no
/// register is reached with.
const fn width(width: emulate::Width) -> Option<Width> {
    match width {
        emulate::Width::Byte => Some(Width::Byte),
        emulate::Width::Word => Some(Width::Word),
        emulate::Width::Long => Some(Width::Dword),
        emulate::Width::Quad => Some(Width::Qword),
        emulate::Width::Vector => None,
    }
}

impl Device for Pages {
    fn capability(&self) -> Capability {
        Capability::scalar()
    }

    fn hardware(&self) -> Hardware {
        Hardware::Reached
    }

    fn read(&self, access: Read<'_>) -> Data {
        let wide = access.width();
        let answered = match (
            self.adopted.answering(),
            self.holds.lands(access.offset()),
            width(wide),
        ) {
            (true, Lands::Registers(offset), Some(width)) => {
                let adopted = self.adopted;
                let now = super::now();
                adopted.partition.with_physical(|physical| {
                    adopted
                        .controller
                        .read(&Identity::new(physical), offset, width, now)
                })
            }
            _ => None,
        };
        answered.map_or_else(
            || access.hardware().unwrap_or_else(|| Data::from_u64(0, wide)),
            |value| Data::from_u64(value, wide),
        )
    }

    fn write(&self, access: Write<'_>) -> emulate::Commit {
        let Some(width) = width(access.width()) else {
            return emulate::Commit::Hardware;
        };
        if !self.adopted.answering() {
            return emulate::Commit::Hardware;
        }
        let adopted = self.adopted;
        let value = access.value().as_u64();
        let now = super::now();
        let commit = match self.holds.lands(access.offset()) {
            Lands::Registers(offset) => adopted.partition.with_physical(|physical| {
                adopted
                    .controller
                    .write(&Identity::new(physical), offset, width, value, now)
            }),
            Lands::Table(offset) => adopted.controller.msix_write(offset, width, value, now),
            Lands::Elsewhere => Commit::Hardware,
        };
        match commit {
            Commit::Hardware => emulate::Commit::Hardware,
            Commit::Done => {
                // The layer did something with it, which may have changed
                // what the controller needs of time.
                stir();
                emulate::Commit::Discard
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Holds, Lands};

    #[test]
    fn an_access_lands_on_the_registers_or_the_table_it_reaches() {
        let bar = Holds::Bar {
            start: 0x2000,
            table: Some(0x3000..0x3080),
        };
        assert_eq!(bar.lands(0x40), Lands::Registers(0x2040));
        assert_eq!(bar.lands(0x1010), Lands::Table(0x10));
        assert_eq!(bar.lands(0x1080), Lands::Registers(0x3080));
        let table = Holds::Table {
            table: 0x800..0x840,
        };
        assert_eq!(table.lands(0x80C), Lands::Table(0xC));
        assert_eq!(table.lands(0x840), Lands::Elsewhere);
        assert_eq!(table.lands(0), Lands::Elsewhere);
    }
}
