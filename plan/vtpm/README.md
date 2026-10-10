# vTPM for pulzar — design and phased plan

Pulzar gains a TPM 2.0 of its own: ms-tpm-20-ref with a custom Intel IPP
Cryptography (cryptography-primitives) backend, executed in an isolated
**service guest** that the hypervisor schedules into the guest's idle time
first and, failing that, into bounded forced slices spread round-robin over
the processors. The guest reaches it through the PTP CRB interface firmware
already described in its TPM2 table: those pages are remapped through NPT
onto pulzar-owned frames and serviced by a 1 ms polling tick — no MMIO is
intercepted. At `ExitBootServices` pulzar reads the physical TPM's PCRs over
its own CRB driver (ACPI start method through uACPI), imports them into the
vTPM and takes the pages over, so the PCRs the OS sees agree with firmware's
event log.

Terminology: **guest** = the firmware/OS pulzar runs (L1); **service guest**
(or *enclave*) = the TPM's own tiny VM; **slice** = one stretch of enclave
execution on one processor; **duty CPU** = the processor carrying the 1 ms
CRB tick; **host deadline** = a timer appointment pulzar multiplexes onto the
guest's APIC timer.

## Goals

1. **Performance first.** With no TPM work pending the only cost is the
   1 ms tick on one CPU (~1–2 µs each, ≈0.15 % of one CPU). TPM work runs in
   guest idle windows (HLT, MWAIT) before it ever steals guest time; forced
   slices are bounded (default 2 ms), rotate across CPUs, and end early for
   guest IPIs/NMIs. Nothing on the ordinary exit path grows beyond one
   predictable branch per safe point.
2. **Isolation.** TPM + IPP never execute in the hypervisor's address
   space. The service guest has its own VMCB, ASID and nested page tables that
   map only its own frames and the CRB pages; every fault, stray exit or
   triple fault ends in TPM failure mode, never in a hypervisor stop.
3. **Exact CPU state.** All FP/vector state belongs to the guest. Every
   switch into the enclave saves the guest's XCR0 and every component the
   enclave can touch, and restores them bit-exactly before the guest runs.
4. **Fidelity.** The CRB is presented exactly as firmware described the
   physical one (same addresses, same geometry); registers are canonicalized
   every tick; PCRs start equal to the physical TPM's at takeover.
5. **No regression.** Built without the `vtpm` feature, nothing changes.
   Built with it, a machine without a supported TPM2 table keeps its physical
   TPM (fail open, like `nvme`/`ethernet`).

## Decisions taken with the user (2026-10-08)

| # | Decision | Choice |
|---|---|---|
| U1 | Where TPM code executes | Service guest (own VMCB/ASID/NPT); keep its footprint small |
| U2 | NV persistence | Fully volatile: fresh seeds every boot (EK/SRK change every boot) |
| U3 | Discovery | In place, as firmware's TPM2 table describes it; no ACPI edits |
| U4 | Boot measurements | pulzar's own CRB driver reads the physical TPM's PCRs (`TPM2_PCR_Read`), ACPI start method via uACPI `_DSM`; values imported into the vTPM |
| U5 | Takeover moment | At `ExitBootServices`, in `Firmware::handed`, before the APs start |
| U6 | CPU baseline | Runtime dispatch: IPP `k1` (AVX-512 Ice Lake class) and `l9` (AVX2) |
| U7 | Build | `cc` + NASM in `build.rs`, sources as pinned submodules; NASM at `C:\NASM` |
| U8 | What ends a forced slice early | Guest IPIs and NMIs; device/timer interrupts are queued |

## Decisions taken in this plan (for review)

| # | Decision | Why | Ref |
|---|---|---|---|
| P1 | One global enclave VMCB that migrates between CPUs (clean bits zeroed on CPU change), one reserved ASID, static NPT | One TPM state machine; migration is cheaper than copying state between per-CPU blocks | arch §2 |
| P2 | Enclave address space: one 1 GiB identity page in its own paging; permissions enforced by its NPT (code RX, data RW+NX, nothing else mapped) | 2 pages of paging structures, protection where the guest-controlled input cannot reach | arch §2.3 |
| P3 | Enclave image is PE/COFF, MS ABI (`x86_64-unknown-windows-coff`, `lld-link /FIXED`), the same objects build the host-test library | Mirrors `uacpi-sys`; host tests run the real TPM + IPP on the Windows host without QEMU | arch §8 |
| P4 | One image, two IPP variants compiled with IPP's merged-build arch prefixing; the TPM backend dispatches its ~40 IPP calls through a table chosen once from CPUID | No unused second image in the chunk; no generated dispatcher | arch §8.3 |
| P5 | Host CR4.OSXSAVE/OSFXSR set on every CPU when `vtpm` is built; switch uses `XGETBV`/`XSETBV` + `XSAVEC`/`XRSTOR` of exactly the enclave-touchable components | The guest's XCR0 is live in the host (XSETBV is not intercepted) | arch §3 |
| P6 | Poller runs in host context on the duty CPU; the enclave only ever reads a host-made snapshot of the command, and writes the response + clears START itself | Double-fetch immunity; no poll needs an enclave switch; response visible the moment it exists | arch §6 |
| P7 | Timer multiplexing lives in `vlapic` as a per-CPU host deadline; pass-through is untouched while no host deadline is armed | Zero cost outside TPM activity and the duty tick | arch §5 |
| P8 | MWAIT/MWAITX intercepted only while TPM work is pending; served as a bounded quantum, then completed as a spurious wake | Idle windows without permanent intercept cost | arch §4.2 |
| P9 | Cargo feature `vtpm` on `hv-core` (and `config::VTPM`); `hv-loader` only if the chunk has to grow | Keeps default builds fast (IPP is a large C/asm build) | phase 0 |
| P10 | Physical-TPM support limited to CRB start methods 2, 7, 8; FIFO (6), ARM SMC (11), Pluton (13), TPM 1.2: no vTPM, physical TPM left in place | What U3/U4 ask for; fail open elsewhere | arch §7 |

## Shape

```
              guest (L1/L2)                          service guest (enclave)
   writes CRB regs/buffers (UC→CD, coherent)      ms-tpm-20-ref + IPP (k1|l9)
                 │                                   ▲ mailbox page (snapshot in,
                 ▼                                   │  status/cancel)    │ response +
   CRB frames (pulzar-owned, NPT-mapped at the       │                    │ START=0 into
   firmware's addresses)  ◄──────────────────────────┼────────────────────┘ CRB frame
                 ▲                                   │
   duty CPU, 1 ms host deadline: poll + canonicalize, snapshot command ─► work pending
                                                     │
   scheduler: idle windows (HLT park, MWAIT quantum) ─┤ run_slice(): XSAVE guest,
              forced slices (starved ≥ T, round-robin │ XCR0, XRSTOR enclave,
              victim via IPI, S ms, guest IPI/NMI end)┘ VMRUN enclave block, …back
```

## Phases

| Phase | Name | Result |
|---|---|---|
| 0 | Groundwork | Submodules, NASM prerequisite, `vtpm` feature, crate skeletons; behaviour unchanged |
| 1 | TPM core on the host | ms-tpm-20-ref + IPP backend + platform layer build for the host and pass host tests (self-test, vectors, keygen, sign, PCRs) for both IPP variants |
| 2 | Enclave image | Freestanding image (entry, mailbox loop) built and embedded with its segment table |
| 3 | Extended state | Host CR4 bits, XCR0/XSAVE switching primitives, sizing from CPUID 0xD |
| 4 | Service guest runtime | Enclave loaded, VMCB/NPT/paging/ASID, `run_slice` with exit classification and failure mode; init runs at bring-up |
| 5 | Timer multiplexing | `vlapic` host deadlines: min(guest, host) with software guest timer while host-owned |
| 6 | Scheduler | Idle windows, forced slices, round-robin, urgent preemption, safe points incl. nested |
| 7 | Physical TPM driver | TPM2 table, CRB protocol, `_DSM` start via uACPI, GetCapability, PCR_Read |
| 8 | Takeover and CRB device | Backed NPT pages, register model, duty tick, command flow, PCR import, lockdown mirror — at `ExitBootServices` |
| 9 | Observability and tuning | Counters, dump, measured costs, tuned defaults, optional fast paths |
| 10 | Validation | QEMU `tpm-crb` (Windows 11, Linux + tpm2-tools), real AMD fTPM machine |

Phases 1–2 (TPM core), 3, 5 and 7 are independent of each other; 4 needs
2–3, 6 needs 4–5, 8 needs 6–7.

## Index

| File | Content |
|---|---|
| `architecture.md` | The design: components, service guest, FP switching, scheduler, timer multiplexing, CRB device, physical driver and PCR import, TPM core and IPP backend, budgets |
| `phases.md` | One section per phase: tasks, files, verification, exit criteria |
| `risks-and-open-questions.md` | Risks with mitigations; open questions with recommended defaults |
| `ref/` | The user's reference files (OpenSSL backend of the TPM reference) |
