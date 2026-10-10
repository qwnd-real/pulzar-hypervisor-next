def edit(p, pairs):
    s = open(p, encoding='utf-8').read()
    for old, new in pairs:
        assert s.count(old) == 1, (p, old[:200], s.count(old))
        s = s.replace(old, new)
    open(p, 'w', encoding='utf-8', newline='').write(s)


edit('crates/nested/src/validate.rs', [
("""    /// The block asks for nested paging for its guest, which is not carried
    /// out for a guest's guest.
    NestedPaging,""", """    /// The block asks for nested paging for its guest, and the guest was not
    /// told of it: nothing composes tables for its guests.
    NestedPaging,"""),
("""/// What a control block that keeps every rule may still ask for that is not
/// carried out for a guest's guest, refused rather than run differently from
/// what the guest asked.
///
/// # Errors
///
/// The [`Refusal`] naming what is not carried out.
pub fn supported(control: &ControlArea) -> Result<(), Refusal> {
    if control.nested_paging.enabled() {
        return Err(Refusal::NestedPaging);
    }""", """/// What a control block that keeps every rule may still ask for that is not
/// carried out for a guest's guest, refused rather than run differently from
/// what the guest asked — nested paging among it where `features`, what the
/// guest was told of, does not include it.
///
/// # Errors
///
/// The [`Refusal`] naming what is not carried out.
pub fn supported(control: &ControlArea, features: SvmFeatures) -> Result<(), Refusal> {
    if control.nested_paging.enabled() && !features.contains(SvmFeatures::NESTED_PAGING) {
        return Err(Refusal::NestedPaging);
    }"""),
("""        assert_eq!(supported(&vmcb.control), Ok(()));

        let mut paged = vmcb;
        paged.control.nested_paging = NestedPagingControl::new().with_enabled(true);
        assert_eq!(supported(&paged.control), Err(Refusal::NestedPaging));
""", """        let told = SvmFeatures::NESTED_PAGING;
        assert_eq!(supported(&vmcb.control, told), Ok(()));

        let mut paged = vmcb;
        paged.control.nested_paging = NestedPagingControl::new().with_enabled(true);
        assert_eq!(
            supported(&paged.control, told),
            Ok(()),
            "nested paging, where the guest was told of it"
        );
        assert_eq!(
            supported(&paged.control, SvmFeatures::empty()),
            Err(Refusal::NestedPaging),
            "and where it was not"
        );
"""),
])

s = open('crates/nested/src/validate.rs', encoding='utf-8').read()
s = s.replace("assert_eq!(supported(&unmasked.control),", "assert_eq!(supported(&unmasked.control, told),")
s = s.replace("            supported(&unmasked.control),\n", "            supported(&unmasked.control, told),\n")
s = s.replace("assert_eq!(supported(&unintercepted.control), Err(refusal));", "assert_eq!(supported(&unintercepted.control, told), Err(refusal));")
open('crates/nested/src/validate.rs', 'w', encoding='utf-8', newline='').write(s)

edit('crates/nested/src/vmrun.rs', [
("""            .and_then(|()| validate::supported(&control));""", """            .and_then(|()| validate::supported(&control, self.view.features()));"""),
("""//! A block that breaks one gets `VMEXIT_INVALID`, which no guest's guest is
//! entered for — and so does one that asks for what is not carried out for a
//! guest's guest: nested paging of its own, its guest's interrupt flag masking
//! the guest's interrupts, or the guest's own interrupts and non-maskable
//! interrupts delivered into its guest rather than ending its run.""", """//! A block that breaks one gets `VMEXIT_INVALID`, which no guest's guest is
//! entered for — and so does one that asks for what is not carried out for a
//! guest's guest: its guest's interrupt flag masking the guest's interrupts,
//! the guest's own interrupts and non-maskable interrupts delivered into its
//! guest rather than ending its run, or nested paging of the guest's where the
//! guest was not told of it.
//!
//! Nested paging of the guest's for its guest runs the guest's guest on the
//! tables composed for it ([`crate::tree`]), and its nested page faults are
//! answered on them ([`crate::npf`])."""),
])

edit('crates/nested/src/advertise.rs', [
("""/// The address of the instruction after an intercepted one, the control block's
/// clean field, flushing one address space at a time, and the decode assists:
/// each describes fields of a control block the processor fills in for the
/// guest's guests exactly as it would for the guest, and that this hypervisor
/// carries across in both directions.
pub const ADVERTISABLE: SvmFeatures = SvmFeatures::NEXT_RIP
    .union(SvmFeatures::VMCB_CLEAN)
    .union(SvmFeatures::FLUSH_BY_ASID)
    .union(SvmFeatures::DECODE_ASSISTS);""", """/// The address of the instruction after an intercepted one, the control block's
/// clean field, flushing one address space at a time, and the decode assists:
/// each describes fields of a control block the processor fills in for the
/// guest's guests exactly as it would for the guest, and that this hypervisor
/// carries across in both directions. And nested paging, which the guest's
/// guests run with on tables composed for them — where anything composes
/// them, which [`Advertised::new`] is told.
pub const ADVERTISABLE: SvmFeatures = SvmFeatures::NEXT_RIP
    .union(SvmFeatures::VMCB_CLEAN)
    .union(SvmFeatures::FLUSH_BY_ASID)
    .union(SvmFeatures::DECODE_ASSISTS)
    .union(SvmFeatures::NESTED_PAGING);"""),
("""    /// The view of a machine whose extension is `host`, with `asids` address
    /// space identifiers for the guest's guests — the guest's own counted
    /// among them, as the processor counts the host's.
    #[must_use]
    pub const fn new(host: &Svm, asids: u32) -> Self {
        Self {
            revision: host.revision,
            asids,
            features: host.features.intersection(ADVERTISABLE),
        }
    }""", """    /// The view of a machine whose extension is `host`, with `asids` address
    /// space identifiers for the guest's guests — the guest's own counted
    /// among them, as the processor counts the host's — and nested paging for
    /// them where `composed` says tables are composed for them.
    #[must_use]
    pub const fn new(host: &Svm, asids: u32, composed: bool) -> Self {
        let features = host.features.intersection(ADVERTISABLE);
        Self {
            revision: host.revision,
            asids,
            features: if composed {
                features
            } else {
                features.difference(SvmFeatures::NESTED_PAGING)
            },
        }
    }"""),
("""        assert_eq!(
            Advertised::new(&machine(SvmFeatures::all()), 16).features(),
            ADVERTISABLE
        );
        assert_eq!(
            Advertised::new(&machine(SvmFeatures::empty()), 16).features(),
            SvmFeatures::empty()
        );
        let some = SvmFeatures::NEXT_RIP | SvmFeatures::AVIC | SvmFeatures::NESTED_PAGING;
        assert_eq!(
            Advertised::new(&machine(some), 16).features(),
            SvmFeatures::NEXT_RIP
        );""", """        assert_eq!(
            Advertised::new(&machine(SvmFeatures::all()), 16, true).features(),
            ADVERTISABLE
        );
        assert_eq!(
            Advertised::new(&machine(SvmFeatures::empty()), 16, true).features(),
            SvmFeatures::empty()
        );
        let some = SvmFeatures::NEXT_RIP | SvmFeatures::AVIC | SvmFeatures::NESTED_PAGING;
        assert_eq!(
            Advertised::new(&machine(some), 16, true).features(),
            SvmFeatures::NEXT_RIP | SvmFeatures::NESTED_PAGING
        );
        assert_eq!(
            Advertised::new(&machine(some), 16, false).features(),
            SvmFeatures::NEXT_RIP,
            "nested paging only where tables are composed for the guest's guests"
        );"""),
])

s = open('crates/nested/src/advertise.rs', encoding='utf-8').read()
s = s.replace("Advertised::new(&machine(SvmFeatures::all()), 16);", "Advertised::new(&machine(SvmFeatures::all()), 16, true);")
s = s.replace("edx: (1 << 3) | (1 << 5) | (1 << 6) | (1 << 7),", "edx: 1 | (1 << 3) | (1 << 5) | (1 << 6) | (1 << 7),")
open('crates/nested/src/advertise.rs', 'w', encoding='utf-8', newline='').write(s)

edit('crates/nested/src/lib.rs', [
("""            view: Advertised::new(&machine, asids.advertised()),""",
 """            view: Advertised::new(&machine, asids.advertised(), partition.composing().is_some()),"""),
])
print('ok')
