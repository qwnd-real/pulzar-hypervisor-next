
target/asm/x86_64-unknown-uefi/release/hv-core.efi:	file format coff-x86-64

Disassembly of section .text:

0000000140001000 <.text>:
1400888a0:     	pushq	%r15
1400888a2:     	pushq	%r14
1400888a4:     	pushq	%r13
1400888a6:     	pushq	%r12
1400888a8:     	pushq	%rsi
1400888a9:     	pushq	%rdi
1400888aa:     	pushq	%rbp
1400888ab:     	pushq	%rbx
1400888ac:     	subq	$0xb8, %rsp
1400888b3:     	movq	%rcx, %rbx
1400888b6:     	cmpq	$0x0, 0x900(%rdx)
1400888be:     	je	0x140088922 <.text+0x87922>
1400888c0:     	movq	%rdx, %rdi
1400888c3:     	movw	%r8w, 0x26(%rsp)
1400888c9:     	leaq	0x900(%rdx), %r13
1400888d0:     	movl	0xa44(%rdx), %eax
1400888d6:     	testl	%eax, %eax
1400888d8:     	je	0x140088cb6 <.text+0x87cb6>
1400888de:     	movb	$0x1, %cl
1400888e0:     	xorl	%eax, %eax
1400888e2:     	lock
1400888e3:     	cmpxchgb	%cl, 0x9a0(%rdi)
1400888ea:     	jne	0x1400888f2 <.text+0x878f2>
1400888ec:     	jmp	0x1400888ff <.text+0x878ff>
1400888ee:     	nop
1400888f0:     	pause
1400888f2:     	movzbl	0x9a0(%rdi), %eax
1400888f9:     	testb	%al, %al
1400888fb:     	jne	0x1400888f0 <.text+0x878f0>
1400888fd:     	jmp	0x1400888e0 <.text+0x878e0>
1400888ff:     	movq	%rbx, 0x70(%rsp)
140088904:     	movq	0x9f8(%rdi), %r11
14008890b:     	testq	%r11, %r11
14008890e:     	je	0x140088c78 <.text+0x87c78>
140088914:     	movabsq	$-0x61c8864680b583eb, %rbp # imm = 0x9E3779B97F4A7C15
14008891e:     	xorl	%ebx, %ebx
140088920:     	jmp	0x14008894c <.text+0x8794c>
140088922:     	movl	$0xa, (%rbx)
140088928:     	jmp	0x140088e1f <.text+0x87e1f>
14008892d:     	movq	0x970(%rdi), %rax
140088934:     	movl	$0x0, 0x40(%rax,%rcx)
14008893c:     	nopl	(%rax)
140088940:     	incq	%rbx
140088943:     	cmpq	%r11, %rbx
140088946:     	je	0x140088c56 <.text+0x87c56>
14008894c:     	cmpq	0x9e0(%rdi), %rbx
140088953:     	jae	0x140088940 <.text+0x87940>
140088955:     	movq	0x9c0(%rdi), %rax
14008895c:     	movq	%rax, %rcx
14008895f:     	subq	$0x1, %rcx
140088963:     	jb	0x140088940 <.text+0x87940>
140088965:     	movq	0x9d8(%rdi), %rdx
14008896c:     	movq	(%rdx,%rbx,8), %r14
140088970:     	shlq	$0xc, %r14
140088974:     	movabsq	$0xffffffffff000, %rdx  # imm = 0xFFFFFFFFFF000
14008897e:     	addq	%rdx, %r14
140088981:     	andq	%rdx, %r14
140088984:     	movq	0x9b8(%rdi), %r12
14008898b:     	movq	%r14, %r15
14008898e:     	shrq	$0xc, %r15
140088992:     	incq	%r15
140088995:     	movq	%r15, %rsi
140088998:     	imulq	%rbp, %rsi
14008899c:     	shrq	$0x20, %rsi
1400889a0:     	movq	%rax, %rdx
1400889a3:     	movq	%rsi, %r8
1400889a6:     	nopw	%cs:(%rax,%rax)
1400889b0:     	andq	%rcx, %r8
1400889b3:     	movq	%r8, %r9
1400889b6:     	shlq	$0x4, %r9
1400889ba:     	movq	(%r12,%r9), %r10
1400889be:     	testq	%r10, %r10
1400889c1:     	je	0x140088940 <.text+0x87940>
1400889c7:     	cmpq	%r15, %r10
1400889ca:     	je	0x1400889d9 <.text+0x879d9>
1400889cc:     	incq	%r8
1400889cf:     	decq	%rdx
1400889d2:     	jne	0x1400889b0 <.text+0x879b0>
1400889d4:     	jmp	0x140088940 <.text+0x87940>
1400889d9:     	addq	%r12, %r9
1400889dc:     	movzwl	0xc(%r9), %edx
1400889e1:     	cmpw	$0x5, %dx
1400889e5:     	setae	%r8b
1400889e9:     	cmpb	$0x4, %dl
1400889ec:     	setne	%dl
1400889ef:     	orb	%r8b, %dl
1400889f2:     	jne	0x140088940 <.text+0x87940>
1400889f8:     	movq	%rax, %rdx
1400889fb:     	movq	%rsi, %r8
1400889fe:     	nop
140088a00:     	andq	%rcx, %r8
140088a03:     	movq	%r8, %r9
140088a06:     	shlq	$0x4, %r9
140088a0a:     	movq	(%r12,%r9), %r10
140088a0e:     	testq	%r10, %r10
140088a11:     	je	0x140088af9 <.text+0x87af9>
140088a17:     	cmpq	%r15, %r10
140088a1a:     	je	0x140088a29 <.text+0x87a29>
140088a1c:     	incq	%r8
140088a1f:     	decq	%rdx
140088a22:     	jne	0x140088a00 <.text+0x87a00>
140088a24:     	jmp	0x140088b02 <.text+0x87b02>
140088a29:     	addq	%r12, %r9
140088a2c:     	movl	0x8(%r9), %r8d
140088a30:     	movl	$0xffffffff, %edx       # imm = 0xFFFFFFFF
140088a35:     	cmpq	%rdx, %r8
140088a38:     	je	0x140088af9 <.text+0x87af9>
140088a3e:     	movl	%r8d, %r12d
140088a41:     	shrl	%r12d
140088a44:     	andl	$0x1, %r8d
140088a48:     	movb	$0x1, %bpl
140088a4b:     	cmpq	%r12, 0x978(%rdi)
140088a52:     	movq	%r11, 0x28(%rsp)
140088a57:     	jbe	0x140088aa3 <.text+0x87aa3>
140088a59:     	movl	%r12d, %r9d
140088a5c:     	nopl	(%rax)
140088a60:     	shlq	$0x7, %r12
140088a64:     	addq	0x970(%rdi), %r12
140088a6b:     	movl	0x38(%r12,%r8,4), %r13d
140088a70:     	cmpl	$-0x1, %r13d
140088a74:     	je	0x140088aa8 <.text+0x87aa8>
140088a76:     	movl	%r13d, %r12d
140088a79:     	shrl	%r12d
140088a7c:     	andl	$0x1, %r13d
140088a80:     	leaq	0x900(%rdi), %rcx
140088a87:     	movq	%r14, %rdx
140088a8a:     	callq	0x140081a20 <.text+0x80a20>
140088a8f:     	andb	%al, %bpl
140088a92:     	movl	%r12d, %r9d
140088a95:     	movq	%r13, %r8
140088a98:     	cmpq	%r12, 0x978(%rdi)
140088a9f:     	ja	0x140088a60 <.text+0x87a60>
140088aa1:     	jmp	0x140088aae <.text+0x87aae>
140088aa3:     	movq	%r8, %r13
140088aa6:     	jmp	0x140088aae <.text+0x87aae>
140088aa8:     	movq	%r8, %r13
140088aab:     	movl	%r9d, %r12d
140088aae:     	leaq	0x900(%rdi), %rcx
140088ab5:     	movq	%r14, %rdx
140088ab8:     	movq	%r13, %r8
140088abb:     	movq	%rcx, %r13
140088abe:     	movl	%r12d, %r9d
140088ac1:     	callq	0x140081a20 <.text+0x80a20>
140088ac6:     	testb	$0x1, %bpl
140088aca:     	movabsq	$-0x61c8864680b583eb, %rbp # imm = 0x9E3779B97F4A7C15
140088ad4:     	movq	0x28(%rsp), %r11
140088ad9:     	je	0x140088940 <.text+0x87940>
140088adf:     	testb	%al, %al
140088ae1:     	je	0x140088940 <.text+0x87940>
140088ae7:     	movq	0x9b8(%rdi), %r12
140088aee:     	movq	0x9c0(%rdi), %rax
140088af5:     	leaq	-0x1(%rax), %rcx
140088af9:     	testq	%rax, %rax
140088afc:     	je	0x140088940 <.text+0x87940>
140088b02:     	movq	%rsi, %rdx
140088b05:     	nopw	%cs:(%rax,%rax)
140088b10:     	andq	%rcx, %rdx
140088b13:     	movq	%rdx, %r8
140088b16:     	shlq	$0x4, %r8
140088b1a:     	movq	(%r12,%r8), %r9
140088b1e:     	testq	%r9, %r9
140088b21:     	je	0x140088940 <.text+0x87940>
140088b27:     	cmpq	%r15, %r9
140088b2a:     	je	0x140088b39 <.text+0x87b39>
140088b2c:     	incq	%rdx
140088b2f:     	decq	%rax
140088b32:     	jne	0x140088b10 <.text+0x87b10>
140088b34:     	jmp	0x140088940 <.text+0x87940>
140088b39:     	addq	%r8, %r12
140088b3c:     	cmpw	$0x4, 0xc(%r12)
140088b43:     	jne	0x140088940 <.text+0x87940>
140088b49:     	leaq	0x30(%rsp), %rcx
140088b4e:     	movq	%rdi, %rdx
140088b51:     	movq	%r14, %r8
140088b54:     	movq	%r11, %r14
140088b57:     	callq	0x14008fc30 <.text+0x8ec30>
140088b5c:     	movq	%r14, %r11
140088b5f:     	cmpl	$-0x1, 0x30(%rsp)
140088b64:     	jne	0x140088940 <.text+0x87940>
140088b6a:     	movw	$0x0, 0xc(%r12)
140088b72:     	incl	0xa00(%rdi)
140088b78:     	movq	0x9f0(%rdi), %rax
140088b7f:     	cmpq	0x9d0(%rdi), %rax
140088b86:     	jae	0x140088b9f <.text+0x87b9f>
140088b88:     	movq	0x9c8(%rdi), %rcx
140088b8f:     	movq	%r15, (%rcx,%rax,8)
140088b93:     	incq	%rax
140088b96:     	movq	%rax, 0x9f0(%rdi)
140088b9d:     	jmp	0x140088ba6 <.text+0x87ba6>
140088b9f:     	movb	$0x1, 0xa04(%rdi)
140088ba6:     	movq	0x9c0(%rdi), %rax
140088bad:     	movq	%rax, %rcx
140088bb0:     	subq	$0x1, %rcx
140088bb4:     	jb	0x140088940 <.text+0x87940>
140088bba:     	movq	0x9b8(%rdi), %rdx
140088bc1:     	andq	%rcx, %rsi
140088bc4:     	movq	%rsi, %r8
140088bc7:     	shlq	$0x4, %r8
140088bcb:     	movq	(%rdx,%r8), %r9
140088bcf:     	testq	%r9, %r9
140088bd2:     	je	0x140088940 <.text+0x87940>
140088bd8:     	cmpq	%r15, %r9
140088bdb:     	je	0x140088bea <.text+0x87bea>
140088bdd:     	incq	%rsi
140088be0:     	decq	%rax
140088be3:     	jne	0x140088bc1 <.text+0x87bc1>
140088be5:     	jmp	0x140088940 <.text+0x87940>
140088bea:     	addq	%r8, %rdx
140088bed:     	movl	0x8(%rdx), %eax
140088bf0:     	movl	$0xffffffff, %ecx       # imm = 0xFFFFFFFF
140088bf5:     	cmpq	%rcx, %rax
140088bf8:     	je	0x140088940 <.text+0x87940>
140088bfe:     	movl	%eax, %edx
140088c00:     	shrl	%edx
140088c02:     	andl	$0x1, %eax
140088c05:     	movl	%edx, %ecx
140088c07:     	cmpq	%rcx, 0x978(%rdi)
140088c0e:     	jbe	0x140088940 <.text+0x87940>
140088c14:     	shlq	$0x7, %rcx
140088c18:     	movq	0x970(%rdi), %rdx
140088c1f:     	addq	%rcx, %rdx
140088c22:     	movl	0x38(%rdx,%rax,4), %eax
140088c26:     	cmpl	$-0x1, %eax
140088c29:     	je	0x14008892d <.text+0x8792d>
140088c2f:     	movl	%eax, %edx
140088c31:     	shrl	%edx
140088c33:     	andl	$0x1, %eax
140088c36:     	movq	0x970(%rdi), %r8
140088c3d:     	movl	$0x0, 0x40(%r8,%rcx)
140088c46:     	movl	%edx, %ecx
140088c48:     	cmpq	%rcx, 0x978(%rdi)
140088c4f:     	ja	0x140088c14 <.text+0x87c14>
140088c51:     	jmp	0x140088940 <.text+0x87940>
140088c56:     	movq	0x9f8(%rdi), %rax
140088c5d:     	testq	%rax, %rax
140088c60:     	je	0x140088c78 <.text+0x87c78>
140088c62:     	movq	0x9c0(%rdi), %r9
140088c69:     	movq	%r9, 0x78(%rsp)
140088c6e:     	subq	$0x1, %r9
140088c72:     	jae	0x140088e33 <.text+0x87e33>
140088c78:     	xorl	%ecx, %ecx
140088c7a:     	movq	%rcx, 0x9f8(%rdi)
140088c81:     	movl	0xa00(%rdi), %eax
140088c87:     	movl	%eax, 0xa40(%rdi)
140088c8d:     	movl	$0xffffffff, %eax       # imm = 0xFFFFFFFF
140088c92:     	cmpq	%rax, %rcx
140088c95:     	cmovbq	%rcx, %rax
140088c99:     	movl	%eax, 0xa44(%rdi)
140088c9f:     	movb	$0x0, 0x9a0(%rdi)
140088ca6:     	movq	%r13, %rcx
140088ca9:     	movq	%rdi, %rdx
140088cac:     	callq	0x140092ab0 <.text+0x91ab0>
140088cb1:     	movq	0x70(%rsp), %rbx
140088cb6:     	leaq	0x30(%rsp), %rcx
140088cbb:     	movq	%rdi, %rdx
140088cbe:     	movq	%r13, %r8
140088cc1:     	callq	0x140080f50 <.text+0x7ff50>
140088cc6:     	cmpb	$-0x1, 0x30(%rsp)
140088ccb:     	je	0x140088da0 <.text+0x87da0>
140088cd1:     	movq	0x60(%rsp), %rax
140088cd6:     	movq	%rax, 0xb0(%rsp)
140088cde:     	movq	0x58(%rsp), %rcx
140088ce3:     	movq	%rcx, 0xa8(%rsp)
140088ceb:     	movq	0x50(%rsp), %rdx
140088cf0:     	movq	%rdx, 0xa0(%rsp)
140088cf8:     	movq	0x48(%rsp), %r8
140088cfd:     	movq	%r8, 0x98(%rsp)
140088d05:     	movq	0x40(%rsp), %r9
140088d0a:     	movq	%r9, 0x90(%rsp)
140088d12:     	movq	0x30(%rsp), %r10
140088d17:     	movq	0x38(%rsp), %r11
140088d1c:     	movq	%r11, 0x88(%rsp)
140088d24:     	movq	%r10, 0x80(%rsp)
140088d2c:     	movq	%rax, 0x64(%rsp)
140088d31:     	movq	%rcx, 0x5c(%rsp)
140088d36:     	movq	%rdx, 0x54(%rsp)
140088d3b:     	movq	%r8, 0x4c(%rsp)
140088d40:     	movq	%r9, 0x44(%rsp)
140088d45:     	movq	%r11, 0x3c(%rsp)
140088d4a:     	movq	%r10, 0x34(%rsp)
140088d4f:     	movl	$0x5, (%rbx)
140088d55:     	movq	0x30(%rsp), %rax
140088d5a:     	movq	0x38(%rsp), %rcx
140088d5f:     	movq	%rax, 0x4(%rbx)
140088d63:     	movq	%rcx, 0xc(%rbx)
140088d67:     	movq	0x40(%rsp), %rax
140088d6c:     	movq	%rax, 0x14(%rbx)
140088d70:     	movq	0x48(%rsp), %rax
140088d75:     	movq	%rax, 0x1c(%rbx)
140088d79:     	movq	0x50(%rsp), %rax
140088d7e:     	movq	%rax, 0x24(%rbx)
140088d82:     	movq	0x58(%rsp), %rax
140088d87:     	movq	%rax, 0x2c(%rbx)
140088d8b:     	movq	0x60(%rsp), %rax
140088d90:     	movq	%rax, 0x34(%rbx)
140088d94:     	movl	0x68(%rsp), %eax
140088d98:     	movl	%eax, 0x3c(%rbx)
140088d9b:     	jmp	0x140088e1f <.text+0x87e1f>
140088da0:     	movzwl	0x26(%rsp), %eax
140088da5:     	cmpq	%rax, 0x988(%rdi)
140088dac:     	jbe	0x140088e19 <.text+0x87e19>
140088dae:     	movq	0x980(%rdi), %r14
140088db5:     	shll	$0x6, %eax
140088db8:     	movzbl	0x38(%r14,%rax), %ecx
140088dbe:     	testb	%cl, %cl
140088dc0:     	je	0x140088e19 <.text+0x87e19>
140088dc2:     	addq	%rax, %r14
140088dc5:     	movq	%r13, %rcx
140088dc8:     	movq	%rdi, %rdx
140088dcb:     	movq	%r14, %r8
140088dce:     	callq	0x140092660 <.text+0x91660>
140088dd3:     	testb	%al, %al
140088dd5:     	je	0x140088ddc <.text+0x87ddc>
140088dd7:     	movb	$0x0, 0x38(%r14)
140088ddc:     	lock
140088ddd:     	incq	0x28(%r14)
140088de1:     	movl	(%r14), %ebp
140088de4:     	xorl	%r8d, %r8d
140088de7:     	nopw	(%rax,%rax)
140088df0:     	leal	0x1(%r8), %esi
140088df4:     	movq	%r13, %rcx
140088df7:     	movl	%ebp, %edx
140088df9:     	movb	$0x4, %r9b
140088dfc:     	callq	0x14008f680 <.text+0x8e680>
140088e01:     	movzwl	%si, %eax
140088e04:     	movl	%esi, %r8d
140088e07:     	cmpl	$0x200, %eax            # imm = 0x200
140088e0c:     	jne	0x140088df0 <.text+0x87df0>
140088e0e:     	movq	%r13, %rcx
140088e11:     	movq	%rdi, %rdx
140088e14:     	callq	0x140092ab0 <.text+0x91ab0>
140088e19:     	movl	$0xffffffff, (%rbx)     # imm = 0xFFFFFFFF
140088e1f:     	addq	$0xb8, %rsp
140088e26:     	popq	%rbx
140088e27:     	popq	%rbp
140088e28:     	popq	%rdi
140088e29:     	popq	%rsi
140088e2a:     	popq	%r12
140088e2c:     	popq	%r13
140088e2e:     	popq	%r14
140088e30:     	popq	%r15
140088e32:     	retq
140088e33:     	movq	0x9e0(%rdi), %rdx
140088e3a:     	movq	0x9d8(%rdi), %rcx
140088e41:     	movq	%rcx, 0x28(%rsp)
140088e46:     	movq	0x9b8(%rdi), %r11
140088e4d:     	xorl	%ecx, %ecx
140088e4f:     	xorl	%ebx, %ebx
140088e51:     	jmp	0x140088e72 <.text+0x87e72>
140088e53:     	nopw	%cs:(%rax,%rax)
140088e60:     	movq	%r8, %r13
140088e63:     	movq	%r10, %rbp
140088e66:     	incq	%rbx
140088e69:     	cmpq	%rax, %rbx
140088e6c:     	je	0x140088c7a <.text+0x87c7a>
140088e72:     	cmpq	%rdx, %rbx
140088e75:     	jae	0x140088e66 <.text+0x87e66>
140088e77:     	movq	%r13, %r8
140088e7a:     	movq	0x28(%rsp), %r10
140088e7f:     	movq	(%r10,%rbx,8), %r14
140088e83:     	movabsq	$0xffffffffff, %r10     # imm = 0xFFFFFFFFFF
140088e8d:     	leaq	(%r14,%r10), %r15
140088e91:     	andq	%r10, %r15
140088e94:     	incq	%r15
140088e97:     	movq	%r15, %r12
140088e9a:     	movq	%rbp, %r10
140088e9d:     	imulq	%rbp, %r12
140088ea1:     	shrq	$0x20, %r12
140088ea5:     	movq	0x78(%rsp), %r13
140088eaa:     	nopw	(%rax,%rax)
140088eb0:     	andq	%r9, %r12
140088eb3:     	movq	%r12, %rbp
140088eb6:     	shlq	$0x4, %rbp
140088eba:     	movq	(%r11,%rbp), %rsi
140088ebe:     	testq	%rsi, %rsi
140088ec1:     	je	0x140088e60 <.text+0x87e60>
140088ec3:     	cmpq	%r15, %rsi
140088ec6:     	je	0x140088ed2 <.text+0x87ed2>
140088ec8:     	incq	%r12
140088ecb:     	decq	%r13
140088ece:     	jne	0x140088eb0 <.text+0x87eb0>
140088ed0:     	jmp	0x140088e60 <.text+0x87e60>
140088ed2:     	addq	%r11, %rbp
140088ed5:     	movzwl	0xc(%rbp), %esi
140088ed9:     	cmpw	$0x5, %si
140088edd:     	setae	%bpl
140088ee1:     	cmpb	$0x4, %sil
140088ee5:     	setne	%sil
140088ee9:     	orb	%bpl, %sil
140088eec:     	movq	%r8, %r13
140088eef:     	jne	0x140088e63 <.text+0x87e63>
140088ef5:     	cmpq	%rdx, %rcx
140088ef8:     	jae	0x140088f0b <.text+0x87f0b>
140088efa:     	movq	0x28(%rsp), %r8
140088eff:     	movq	%r14, (%r8,%rcx,8)
140088f03:     	incq	%rcx
140088f06:     	jmp	0x140088e63 <.text+0x87e63>
140088f0b:     	leaq	0x8ed46(%rip), %r8      # 0x140117c58
140088f12:     	callq	0x1400fc029 <.text+0xfb029>
140088f17:     	ud2
