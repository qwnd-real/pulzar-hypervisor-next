# Phase 0 task 0.4 — world-switch disassembly diff

Release `hv-core.efi` (fat LTO), baseline = HEAD `8e86281`, current = phase 0 (2026-10-01).
Region: the entry publication (`Entries::take` → clean/tlb stores) through the switch to `stgi`, produced with `disasm.py` and a unified diff of mnemonics.

Result: the switch gains exactly the four instructions of `hot-path.md` §2 (`push rax`, `push qword ptr [rcx + 0x78]`, `pop rax` before `vmrun`, `pop rax` before `vmsave`); `Block.vmrun_target` is at offset 0x78, in the block's second cache line. The entry publication is instruction-for-instruction the baseline's (only the `Vcpu` field offsets moved): the selected block's `Entry` is held in one field and swapped only by `Vcpu::select`, so no lookup or bounds check reaches the entry path.

```diff
--- baseline
+++ current
@@ -1,54 +1,58 @@
-movzx r8d, byte ptr [rip + 0xc0d8e]
+movzx r8d, byte ptr [rip + 0xc0ace]
 movzx r11d, byte ptr [rax + rcx + 0x197]
 or r11b, r9b
-je 0x49e6b
-nop
-mov eax, dword ptr [r15 + 0xa8]
-movzx ecx, byte ptr [r15 + 0xac]
-mov dword ptr [r15 + 0xa8], 0x1fff
-mov byte ptr [r15 + 0xac], 0
-mov rdx, qword ptr [r15 + 0x98]
+je 0x4a141
+nop word ptr cs:[rax + rax]
+mov eax, dword ptr [r15 + 0x110]
+movzx ecx, byte ptr [r15 + 0x114]
+mov dword ptr [r15 + 0x110], 0x1fff
+mov byte ptr [r15 + 0x114], 0
+mov rdx, qword ptr [r15 + 0xc8]
 mov dword ptr [rdx + 0xc0], eax
 mov byte ptr [rdx + 0x5c], cl
-mov rax, qword ptr [r15 + 0x80]
+mov rax, qword ptr [r15 + 0xd8]
 mov rcx, r15
 push rbp
 push rbx
 push rcx
+push rax
+push qword ptr [rcx + 0x78]
 mov rdx, qword ptr [rcx + 8]
 mov rbx, qword ptr [rcx + 0x10]
 mov rbp, qword ptr [rcx + 0x18]
 mov rsi, qword ptr [rcx + 0x20]
 mov rdi, qword ptr [rcx + 0x28]
 mov r8, qword ptr [rcx + 0x30]
 mov r9, qword ptr [rcx + 0x38]
 mov r10, qword ptr [rcx + 0x40]
 mov r11, qword ptr [rcx + 0x48]
 mov r12, qword ptr [rcx + 0x50]
 mov r13, qword ptr [rcx + 0x58]
 mov r14, qword ptr [rcx + 0x60]
 mov r15, qword ptr [rcx + 0x68]
 mov rcx, qword ptr [rcx]
 vmload rax
+pop rax
 vmrun rax
+pop rax
 vmsave rax
 pop rax
 mov qword ptr [rax], rcx
 mov qword ptr [rax + 8], rdx
 mov qword ptr [rax + 0x10], rbx
 mov qword ptr [rax + 0x18], rbp
 mov qword ptr [rax + 0x20], rsi
 mov qword ptr [rax + 0x28], rdi
 mov qword ptr [rax + 0x30], r8
 mov qword ptr [rax + 0x38], r9
 mov qword ptr [rax + 0x40], r10
 mov qword ptr [rax + 0x48], r11
 mov qword ptr [rax + 0x50], r12
 mov qword ptr [rax + 0x58], r13
 mov qword ptr [rax + 0x60], r14
 mov qword ptr [rax + 0x68], r15
 mov rax, qword ptr [rax + 0x70]
 vmload rax
 stgi
 pop rbx
 pop rbp
```
