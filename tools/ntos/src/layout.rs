//! Where the fields the hypervisor reads are, out of a kernel's type records.
//!
//! The records say, for each structure, where each of its members is. A field
//! the hypervisor wants may be a member of a structure that is itself a member:
//! the thread's process is `ApcState.Process`, so its offset is the sum of the
//! two. And a member may sit inside a union or structure that has no name,
//! which the language lets be written as though its members belonged to the
//! enclosing one, so those are looked through.
//!
//! The records are reached through [`Types`], so that this is judged against a
//! type table made by hand and not only against a real kernel's.

use anyhow::{Context, Result, anyhow, bail};
use hypercall::NtosLayout;

/// The structures whose members are read, which are the ones [`Types::named`]
/// is asked for.
pub const RECORDS: [&str; 5] = ["_KPCR", "_KPRCB", "_KTHREAD", "_KAPC_STATE", "_EPROCESS"];

/// A kernel's structures and their members.
pub trait Types {
    /// Names a structure.
    type Id: Copy;

    /// The structure named `name`, as its complete definition.
    fn named(&self, name: &str) -> Option<Self::Id>;

    /// The members of a structure, in the order it declares them.
    ///
    /// # Errors
    ///
    /// If the records cannot be read.
    fn members(&self, record: Self::Id) -> Result<Vec<Member<Self::Id>>>;
}

/// A member of a structure.
#[derive(Clone, Debug)]
pub struct Member<Id> {
    /// The member's name, which is empty or in angle brackets where it has
    /// none.
    pub name: String,
    /// Where it starts, in bytes from the start of the structure.
    pub offset: u64,
    /// The structure it is, where it is one: not a pointer to one.
    pub record: Option<Id>,
}

/// The layout the hypervisor reads the kernel by.
///
/// # Errors
///
/// If a structure or a member is not in the records, or the offsets are not
/// ones the hypervisor will read by.
pub fn layout<T: Types>(types: &T) -> Result<NtosLayout> {
    let layout = NtosLayout {
        flags: 0,
        kpcr_prcb: field(types, "_KPCR", &["Prcb"])?,
        kprcb_current_thread: field(types, "_KPRCB", &["CurrentThread"])?,
        kthread_process: field(types, "_KTHREAD", &["ApcState", "Process"])?,
        eprocess_unique_process_id: field(types, "_EPROCESS", &["UniqueProcessId"])?,
        eprocess_section_base_address: field(types, "_EPROCESS", &["SectionBaseAddress"])?,
    };
    layout.validate()?;
    Ok(layout)
}

/// The offset of the member reached from `record` by `path`, each step a member
/// of the structure the one before it is.
fn field<T: Types>(types: &T, record: &str, path: &[&str]) -> Result<u32> {
    let mut at = types
        .named(record)
        .with_context(|| format!("the symbols have no complete {record}"))?;
    let mut offset = 0_u64;
    for (index, step) in path.iter().enumerate() {
        let (found, next) = member(types, at, step)?
            .with_context(|| format!("{record} has no member {}", path[..=index].join(".")))?;
        offset += found;
        if index + 1 < path.len() {
            at = next.ok_or_else(|| anyhow!("{record}.{step} is not a structure"))?;
        }
    }
    u32::try_from(offset).with_context(|| format!("{record}.{} is too far in", path.join(".")))
}

/// The member `name` of `record`, as where it is and what it is, looking
/// through the members that have no name.
fn member<T: Types>(types: &T, record: T::Id, name: &str) -> Result<Option<(u64, Option<T::Id>)>> {
    for candidate in types.members(record)? {
        if candidate.name == name {
            return Ok(Some((candidate.offset, candidate.record)));
        }
        if unnamed(&candidate.name)
            && let Some(inner) = candidate.record
            && let Some((offset, found)) = member(types, inner, name)?
        {
            let Some(total) = candidate.offset.checked_add(offset) else {
                bail!("{name} is too far in");
            };
            return Ok(Some((total, found)));
        }
    }
    Ok(None)
}

/// Whether a member's name says it has none.
fn unnamed(name: &str) -> bool {
    name.is_empty() || name.starts_with('<')
}

#[cfg(test)]
mod tests {
    //! Offsets are summed through embedded structures and looked for inside
    //! members that have no name, and a kernel without the structures is
    //! refused with the one that is missing named.

    use std::collections::HashMap;

    use super::{Member, Types, field, layout};

    /// Structures by index, with their members.
    struct Table {
        names: HashMap<&'static str, usize>,
        records: Vec<Vec<Member<usize>>>,
    }

    impl Table {
        fn new() -> Self {
            Self {
                names: HashMap::new(),
                records: Vec::new(),
            }
        }

        /// A structure, given its members as name, offset and what each is.
        fn define(&mut self, name: &'static str, members: &[(&str, u64, Option<usize>)]) -> usize {
            let id = self.records.len();
            self.records.push(
                members
                    .iter()
                    .map(|&(name, offset, record)| Member {
                        name: name.to_owned(),
                        offset,
                        record,
                    })
                    .collect(),
            );
            if !name.is_empty() {
                self.names.insert(name, id);
            }
            id
        }
    }

    impl Types for Table {
        type Id = usize;

        fn named(&self, name: &str) -> Option<usize> {
            self.names.get(name).copied()
        }

        fn members(&self, record: usize) -> anyhow::Result<Vec<Member<usize>>> {
            Ok(self.records[record].clone())
        }
    }

    /// A kernel with every structure the layout needs, shaped as the real ones
    /// are: the thread's attached process is in a structure that is a member of
    /// a union with no name, which is a member of the thread.
    fn kernel() -> Table {
        let mut table = Table::new();
        table.define("_KPCR", &[("NtTib", 0, None), ("Prcb", 0x180, None)]);
        table.define(
            "_KPRCB",
            &[("MxCsr", 0, None), ("CurrentThread", 0x8, None)],
        );
        let apc = table.define(
            "_KAPC_STATE",
            &[("ApcListHead", 0, None), ("Process", 0x20, None)],
        );
        let fill = table.define("", &[("ApcStateFill", 0, None)]);
        let union = table.define("", &[("", 0, Some(fill)), ("ApcState", 0, Some(apc))]);
        table.define(
            "_KTHREAD",
            &[("Header", 0, None), ("<unnamed-tag>", 0x98, Some(union))],
        );
        table.define(
            "_EPROCESS",
            &[
                ("Pcb", 0, None),
                ("UniqueProcessId", 0x440, None),
                ("SectionBaseAddress", 0x520, None),
            ],
        );
        table
    }

    #[test]
    fn the_layout_is_every_field_where_the_records_say() {
        let layout = layout(&kernel()).unwrap();
        assert_eq!(layout.kpcr_prcb, 0x180);
        assert_eq!(layout.kprcb_current_thread, 0x8);
        assert_eq!(layout.kthread_process, 0x98 + 0x20);
        assert_eq!(layout.eprocess_unique_process_id, 0x440);
        assert_eq!(layout.eprocess_section_base_address, 0x520);
        assert_eq!(layout.flags, 0);
    }

    #[test]
    fn a_member_of_a_member_is_the_sum_of_their_offsets() {
        let mut table = Table::new();
        let inner = table.define("_INNER", &[("Field", 0x10, None)]);
        table.define("_OUTER", &[("Embedded", 0x40, Some(inner))]);
        assert_eq!(
            field(&table, "_OUTER", &["Embedded", "Field"]).unwrap(),
            0x50
        );
    }

    #[test]
    fn a_structure_or_member_that_is_not_there_is_named_in_the_refusal() {
        let mut table = kernel();
        assert!(
            field(&table, "_NOTHING", &["Field"])
                .unwrap_err()
                .to_string()
                .contains("_NOTHING")
        );
        assert!(
            field(&table, "_EPROCESS", &["Nothing"])
                .unwrap_err()
                .to_string()
                .contains("_EPROCESS has no member Nothing")
        );
        // A path through a member that is not a structure.
        assert!(
            field(&table, "_EPROCESS", &["UniqueProcessId", "Value"])
                .unwrap_err()
                .to_string()
                .contains("not a structure")
        );
        // And a whole layout is refused for the one that is missing.
        table.names.remove("_EPROCESS");
        assert!(
            layout(&table)
                .unwrap_err()
                .to_string()
                .contains("_EPROCESS")
        );
    }

    #[test]
    fn an_offset_the_hypervisor_will_not_read_by_is_refused() {
        let mut table = kernel();
        table.records[table.names["_EPROCESS"]][1].offset = 0x2_0000;
        assert!(layout(&table).is_err());
    }
}
