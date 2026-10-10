# Phase 6 — disassembly checklist of the nested hot functions

Image: `hv-core` release, `nested` feature, fat LTO, one codegen unit, built
with `CARGO_PROFILE_RELEASE_DEBUG=1` into `target/asm` (debug info only; the
`.efi` is byte-for-byte the size of the plain release build). Functions found
through the PDB (`llvm-pdbutil dump -symbols`), disassembled by address range
with `llvm-objdump`. Tools: `.tmp/phase6/asm/{dis.sh,annotate.py,panics.py}`.
State: after commit 304032a (2026-10-07).

Checklist per function: no `__chkstk`; no unexpected calls; no locked
operations beyond the designed handshake; no large copies; no panics.

| Function | Size | Pushes | `__chkstk` | Calls on the steady path | Locked | Copies | Panic paths |
|---|---|---|---|---|---|---|---|
| `exits::run::closure$0` (router, L2 exit/entry, L1 entry) | 29 KB | 8 | none | per-class handlers only (`reflect`, `decide`, `harvest`, `nominate` under the hint, …) | `away` xchg, the entry fence, AVIC running-bit publish (L1 path); `take_nmi` cmpxchg only when an NMI is owed; a warn-once counter and a hypercall counter, both cold | memset 0x678 only after a census summary (every 2 000 exits) | x86_64 `PhysAddr` add / `new` (cold handler arms), bitfield-struct range assert (`InterruptControl`), bounds checks `permissions.rs:51` (MSR position into the 8 KiB map) and `census.rs:158` |
| `Nested::reflect` | 3.2 KB | 5 | none | none (all inlined) | none | none | none |
| `Nested::vmrun` | 2.6 KB | 8 | none | `judged`, `run` | none | memset 1 KiB (read buffer), memcpy 0x3A3 + 0x5C (`ControlArea::from_bytes`) | bounds check `slot.rs:294` (slot index, range lost through `copy_within`) |
| `Nested::judged` (register load + judge) | 2.9 KB | 8 | none | `vcpu::check` or `vcpu::controls` | none | none | none |
| `Nested::run` (maps, paging, merge) | 7.8 KB | 8 | none | steady state: none beyond the composer lookups; rebuild path: `hold`/`unhold`/`settle_pending` | rebuild path only (tracker lock) | memsets 8 KiB / 4 KiB only on a map rebuild for an unintercepted map or a non-RAM page | `PhysAddr` add in `Pool::frame` and the rebuild path, bounds check `pool.rs:322` (per-CPU reserve) |
| `Nested::decide` | 1.3 KB | 8 | none | `nominate` / `highest_deliverable` only when the news count moved | none | none | none |
| `merge::merge`, `merge::registers` | 1.1 KB each | 8 / 0 | none | `memcmp` for the intercept bitmap compare | none | none | none |
| `tree::flush_point` | 1.7 KB | 8 | none | steady state: none (one load each for unsynced and pending) | settling lock only when pages are pending | none | bounds check `tracker.rs:404` (prune, only when pages are unsynced) |

## What changed in phase 6 because of this review

| Finding (before) | Fix | Commit |
|---|---|---|
| `vmrun` copied the 1 KiB control area ~6× (moves through `Accepted`/`Result`, `validate::masked`) | lent, masked in place | 59e115e |
| `reflect` resolved the VMCB12 page 13× through `DirectMap::write`/`read` with bounds checks and length dispatch | `svm::VmcbPlace`, one resolution, one volatile store per field | dfbc935, f7a4bce |
| `settle_pending` took its lock at every flush point | pending checked first | cabfba3 |
| `DirectMap::virt` carried `VirtAddr` add panics on every window access | arithmetic without checks the window's construction already made | c4fd6e1 |
| `Vmcb12::at` carried `PhysAddr` add panics on every VMCB12 read | same | 477b3b8 |
| register-map composition byte-wise (2 048 iterations × 4 `orb`) | quadword-wise (`orq`) | 304032a |

## Accepted as is

- Bounds checks where the index range is not provable to LLVM (slot index
  after `copy_within`, MSR permission position, per-CPU reserve, census
  fault index): one compare and an untaken branch each.
- bitfield-struct's `with_*` range assertions on values that come from the
  same field's getter.
- x86_64 `PhysAddr` arithmetic on cold or rebuild-only paths.
- `ControlArea::from_bytes`'s own copy: avoiding it needs a sanitized
  in-place read in `svm`, for ~40 cycles.
- `take_nmi` was already load-first (`try_update` does not compare-exchange
  when the closure declines).

## Not done (needs the probe harness)

Cycle measurements B0–B8 and the non-nested regression B7: no benchmark could
be run in this environment.
