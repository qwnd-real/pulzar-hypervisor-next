//! A kernel's type records, as a symbol file holds them.

use std::{collections::HashMap, fs::File, path::Path};

use anyhow::{Context, Result};
use pdb::{FallibleIterator, PDB, TypeData, TypeFinder, TypeIndex};

use crate::layout::{self, Member, RECORDS, Types};

/// The layout of the kernel `symbols` is the symbol file of.
///
/// # Errors
///
/// If the file is not a symbol file, or its records do not describe the
/// structures the hypervisor reads.
pub fn read_layout(symbols: &Path) -> Result<hypercall::NtosLayout> {
    let file = File::open(symbols)
        .with_context(|| format!("{} could not be opened", symbols.display()))?;
    let mut pdb = PDB::open(file).context("the symbol file could not be read")?;
    let information = pdb
        .type_information()
        .context("the symbol file has no type records")?;
    let mut finder = information.finder();
    let mut defined = HashMap::new();
    let mut records = information.iter();
    while let Some(record) = records.next().context("a type record could not be read")? {
        finder.update(&records);
        // A record of a kind this reader does not know is not one of the
        // structures wanted, which are all plain structures.
        if let Ok(TypeData::Class(class)) = record.parse()
            && !class.properties.forward_reference()
        {
            let name = class.name.to_string();
            if RECORDS.contains(&&*name) {
                defined.insert(name.into_owned(), record.index());
            }
        }
    }
    layout::layout(&Records { finder, defined })
}

/// The records of one symbol file.
struct Records<'t> {
    finder: TypeFinder<'t>,
    /// The complete definition of each structure [`RECORDS`] names.
    defined: HashMap<String, TypeIndex>,
}

impl Records<'_> {
    /// The structure `index` is, through whatever qualifies it, where it is
    /// one — as its complete definition where `index` only declares it.
    fn structure(&self, mut index: TypeIndex) -> Result<Option<TypeIndex>> {
        loop {
            match self.finder.find(index)?.parse()? {
                TypeData::Modifier(modifier) => index = modifier.underlying_type,
                TypeData::Class(class) if class.properties.forward_reference() => {
                    return Ok(self.defined.get(&*class.name.to_string()).copied());
                }
                TypeData::Union(union) if union.properties.forward_reference() => {
                    return Ok(self.defined.get(&*union.name.to_string()).copied());
                }
                TypeData::Class(_) | TypeData::Union(_) => return Ok(Some(index)),
                _ => return Ok(None),
            }
        }
    }
}

impl Types for Records<'_> {
    type Id = TypeIndex;

    fn named(&self, name: &str) -> Option<TypeIndex> {
        self.defined.get(name).copied()
    }

    fn members(&self, record: TypeIndex) -> Result<Vec<Member<TypeIndex>>> {
        let mut next = match self.finder.find(record)?.parse()? {
            TypeData::Class(class) => class.fields,
            TypeData::Union(union) => Some(union.fields),
            _ => None,
        };
        let mut members = Vec::new();
        while let Some(index) = next {
            let TypeData::FieldList(list) = self.finder.find(index)?.parse()? else {
                break;
            };
            for field in list.fields {
                if let TypeData::Member(member) = field {
                    members.push(Member {
                        name: member.name.to_string().into_owned(),
                        offset: member.offset,
                        record: self.structure(member.field_type)?,
                    });
                }
            }
            next = list.continuation;
        }
        Ok(members)
    }
}
