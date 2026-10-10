Observed checks on the audited revision:

| Check | Observed result |
|---|---|
| `cargo build -p hv-loader -p hv-core` | Passed, no warnings reported |
| Same build with `--features hv-core/nested,hv-loader/nested` | Passed, no warnings reported |
| Targeted image Clippy, default and nested | Passed, no warnings reported |
| `cargo fmt --all -- --check` | Passed, no diff |
| Release host tests: emulate, inject, memory, nested, svm, vcpu, vlapic | 743 passed, 0 failed |
| Release host tests: ethernet, exits, hypercall, npt, nvme, paging, portal, processor, spoof | 242 passed, 0 failed |
| Harmless native user-mode register/string probes and exact-library decoder probe | Completed; details in the emulation chapter |
| MAC transform counterexample linked against the current compiled spoof crate | Two distinct suffixes produced the same replacement; details in DEV-20 |
| Pulzar guest boot / privileged guest conformance tests | Not run |
| vTPM tests/builds and workspace-wide Clippy that would include it | Excluded by audit scope |

The two host-test runs total **985 passing tests across 16 crates**. They exercise
existing coverage, not the new proposed conformance tests. The local processor
reports AMD Ryzen 7 7800X3D. Absence of an outer hypervisor was not independently
established for the native user-mode reference checks. QEMU was not found on PATH;
WSL reports that it is not installed. No driver was loaded and no privileged
live-host MSR/PMU/INIT experiment was attempted.

Logs and supporting files are in the same directory:

- [Host tests](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/host-tests.log)
  and [additional host tests](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/host-tests-additional.log).
- [Default build](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/build-default.log)
  and [nested build](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/build-nested.log).
- [Default Clippy](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/clippy-default.log)
  and [nested Clippy](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/clippy-nested.log).
- [Native probe source](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/native-emulation-probes.rs)
  and [decoder probe source](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/decoder-probes.rs).
- [MAC collision probe](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/mac-collision.rs)
  and its [observed output](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/mac-collision-output.txt).
- Domain reports `01` through `08` retain the specialist coverage notes;
  `findings.json` is the machine-readable detailed index.
- Focused independent reviews of [architecture/reachability](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/review-architecture.md)
  and [platform/devices](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/review-platform.md)
  challenged major premises and mitigations. Accepted refinements are incorporated.
  These are focused checks, not independent certification of every entry.

AMD reference: *AMD64 Architecture Programmer's Manual*, Volume 2, publication
24593, revision 3.45, July 2026. The vendor-authored edition is also available
from the [x86docs mirror](https://kib.kiev.ua/x86docs/AMD/AMD64/24593_APM_v2-r3.45.pdf).
Printed section/page numbers in individual findings refer to that edition.
Device findings identify the additional model/specification evidence they use.

All audit outputs are local ignored working files. The tracked working tree was
clean at the start; the final check is recorded separately. No production fixes,
dependency changes, lint exceptions, commits, or deployment changes were made.

The final [assembly check](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/assembly-validation.json)
records 96/96 numbered entries, no duplicate IDs, no unclassified priorities,
no missing domain reports and no out-of-bounds source links. The
[final artifact check](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/final-validation.json)
records local-link validation, observed host-test totals, the audited revision
and final tracked-tree status. These document checks establish packaging and
traceability, not that every proposed hardware test has passed.
