<<<OLD
/// guest's guests out of the same fields of their blocks, carried across the
/// same way. And nested paging, which the guest's guests run with on tables
/// composed for them — where anything composes them, which
/// [`Advertised::new`] is told.
pub const ADVERTISABLE: SvmFeatures = SvmFeatures::NEXT_RIP
    .union(SvmFeatures::VMCB_CLEAN)
    .union(SvmFeatures::FLUSH_BY_ASID)
    .union(SvmFeatures::DECODE_ASSISTS)
    .union(SvmFeatures::VGIF)
    .union(SvmFeatures::VNMI)
    .union(SvmFeatures::NESTED_PAGING);
===
/// guest's guests out of the same fields of their blocks, carried across the
/// same way. The spin filter and its cycle threshold, which the processor runs
/// for the guest's guests out of their blocks' own count and threshold. And
/// nested paging, which the guest's guests run with on tables composed for
/// them — where anything composes them, which [`Advertised::new`] is told.
pub const ADVERTISABLE: SvmFeatures = SvmFeatures::NEXT_RIP
    .union(SvmFeatures::VMCB_CLEAN)
    .union(SvmFeatures::FLUSH_BY_ASID)
    .union(SvmFeatures::DECODE_ASSISTS)
    .union(SvmFeatures::PAUSE_FILTER)
    .union(SvmFeatures::PAUSE_FILTER_THRESHOLD)
    .union(SvmFeatures::VGIF)
    .union(SvmFeatures::VNMI)
    .union(SvmFeatures::NESTED_PAGING);
>>>
<<<OLD
                edx: 1 | (1 << 3) | (1 << 5) | (1 << 6) | (1 << 7) | (1 << 16) | (1 << 25),
===
                edx: 1
                    | (1 << 3)
                    | (1 << 5)
                    | (1 << 6)
                    | (1 << 7)
                    | (1 << 10)
                    | (1 << 12)
                    | (1 << 16)
                    | (1 << 25),
>>>
