/// The header for the C.
fn header() -> String {
    let mut text = String::from(
        "// Where everything of the enclave is, and what its mailbox holds. Generated\n\
         // by the crate's build script, which gives the hypervisor the same.\n\n\
         #ifndef ENCLAVE_LAYOUT_H\n#define ENCLAVE_LAYOUT_H\n\n#include <stdint.h>\n\n",
    );
    let stack = region("STACK");
    let mut write = || -> std::fmt::Result {
        for region in &REGIONS {
            writeln!(text, "{}", comment(region.doc))?;
            writeln!(text, "#define ENCLAVE_{} {:#x}", region.name, region.base)?;
            writeln!(text, "#define ENCLAVE_{}_SIZE {:#x}\n", region.name, region.size)?;
        }
        writeln!(text, "// The address the stack grows down from.")?;
        writeln!(text, "#define ENCLAVE_STACK_TOP {:#x}\n", stack.base + stack.size)?;
        writeln!(text, "// Where the image is linked to run.")?;
        writeln!(text, "#define ENCLAVE_IMAGE_BASE {IMAGE_BASE:#x}\n")?;
        for (name, number, doc) in REQUESTS {
            writeln!(text, "{}\n#define ENCLAVE_REQUEST_{name} {number}", comment(doc))?;
        }
        for (name, number, doc) in CALLS {
            writeln!(text, "\n{}\n#define ENCLAVE_CALL_{name} {number}", comment(doc))?;
        }
        writeln!(text, "\n// The mailbox, at ENCLAVE_MAILBOX.\ntypedef struct\n{{")?;
        let mut next = 0;
        for field in &MAILBOX {
            if field.offset > next {
                writeln!(text, "    uint8_t reserved{next:x}[{}];", field.offset - next)?;
            }
            writeln!(text, "    {}", comment(field.doc).replace('\n', "\n    "))?;
            let name = camel(field.name);
            match field.kind {
                Kind::U32 => writeln!(text, "    uint32_t {name};")?,
                Kind::U64 => writeln!(text, "    uint64_t {name};")?,
                Kind::Bytes(count) => writeln!(text, "    uint8_t {name}[{count}];")?,
            }
            next = field.offset + field.kind.size();
        }
        writeln!(text, "}} EnclaveMailbox;\n")?;
        for field in &MAILBOX {
            writeln!(
                text,
                "_Static_assert(__builtin_offsetof(EnclaveMailbox, {}) == {:#x}, \"{}\");",
                camel(field.name),
                field.offset,
                field.name
            )?;
        }
        writeln!(
            text,
            "_Static_assert(sizeof(EnclaveMailbox) == ENCLAVE_MAILBOX_SIZE, \"mailbox\");\n"
        )?;
        writeln!(text, "#endif  // ENCLAVE_LAYOUT_H")
    };
    write().expect("writing to a string cannot fail");
    text
}

