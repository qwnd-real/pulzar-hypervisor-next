# Phase 7 — Real-L1 validation and rollout

**Goal.** Establish that real L1 hypervisors work across their normal and
stressful workloads, then decide the default of `config::NESTED`.

**Prerequisites.** Phase 6.

## Matrix

| L1 | L2 workload | Duration / pass condition |
|---|---|---|
| Windows 11 with Hyper-V (VBS, HVCI, Credential Guard) | the Windows root partition itself: boot, desktop, browser, compile, games' anti-cheat drivers, suspend/resume if pulzar supports it | 24 h soak, no bugcheck, no L0 error |
| Windows 11 + WSL2 | Linux kernel build in WSL2, Docker | 8 h |
| Windows 11 + Windows Sandbox / Hyper-V Manager | Windows and Linux child VMs (L2 alongside the root partition), 4 vCPUs each | 8 h, concurrent |
| Windows Server + Hyper-V role | 4 child VMs, live-migration-free | 8 h |
| Linux + KVM (two kernel generations: current LTS and latest) | Linux L2 (4 vCPU, virtio), Windows L2 | kernel build, `fio`, `iperf3`, 8 h |
| Linux + KVM running a nested L3 (KVM inside L2) | smoke | boots |
| VirtualBox (native SVM on Linux; Hyper-V backend on Windows) | Linux guest | smoke |
| VMware Workstation (Windows, with and without Hyper-V) | Linux guest | smoke |

Each run records `NestedCensus` totals, composed-pool high-water mark,
tracking budget use, flush-point counts, and any flush-on-flush roots.

## Tasks

| # | Task |
|---|---|
| 7.1 | Run the matrix on the reference machine and one second AMD generation (Zen 3 and Zen 4/5 if available — VGIF/vNMI/VMSAVE-virt/INVLPGB availability differs) |
| 7.2 | Fix-and-rerun loop; every bug gets a probe regression test |
| 7.3 | Final benchmark report (`testing-and-benchmarks.md` §4) and non-nested regression report |
| 7.4 | Decide the `NESTED` default with the user, and confirm the chunk size chosen before phase 3 (OQ-1) against the measured pool high-water marks |

## Exit criteria

Matrix green; the user decides the default.
