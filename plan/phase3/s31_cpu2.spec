const _: () = assert!(
    PAT_POLICY == 0x0005_0106_0007_0406,
@@@@
const _: () = {
    let mut encoding = 0;
    while encoding <= u8::MAX {
        if let Some(memory_type) = MemoryType::from_encoding(encoding) {
            assert!(
                PatIndex::of(memory_type).memory_type() as u8 == memory_type as u8,
                "every memory type must be named by an entry of the table, so that any type a \
                 guest chooses can be mapped with",
            );
        }
        if encoding == u8::MAX {
            break;
        }
        encoding += 1;
    }
};
const _: () = assert!(
    PatIndex::WRITE_BACK.memory_type() as u8 == MemoryType::WriteBack as u8,
    "entry zero must be write-back, which is what a mapping with none of the three bits set is",
);
const _: () = assert!(
    PAT_POLICY == 0x0005_0106_0007_0406,
