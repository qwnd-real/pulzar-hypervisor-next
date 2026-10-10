
target/asm/x86_64-unknown-uefi/release/hv-core.efi:	file format coff-x86-64

Disassembly of section .text:

0000000140001000 <.text>:
140047840:     	pushq	%r15
140047842:     	pushq	%r14
140047844:     	pushq	%r13
140047846:     	pushq	%r12
140047848:     	pushq	%rsi
140047849:     	pushq	%rdi
14004784a:     	pushq	%rbp
14004784b:     	pushq	%rbx
14004784c:     	subq	$0x318, %rsp            # imm = 0x318
140047853:     	movq	%rdx, %r13
140047856:     	movq	%rcx, %rbx
140047859:     	testb	%r8b, %r8b
14004785c:     	je	0x1400478f9 <.text+0x468f9>
140047862:     	cmpl	$0x2, 0x138(%rbx)
140047869:     	je	0x1400479e6 <.text+0x469e6>
14004786f:     	movzbl	0x140f(%rbx), %r14d
140047877:     	cmpq	$0xff, %r14
14004787e:     	je	0x1400479e6 <.text+0x469e6>
140047884:     	movq	0x2a88(%rbx), %rbp
14004788b:     	movq	%gs:0x0, %rax
140047894:     	movq	0x8(%rax), %rax
140047898:     	cmpq	0x808(%rbp), %rax
14004789f:     	jae	0x1400478b1 <.text+0x468b1>
1400478a1:     	movq	0x800(%rbp), %rcx
1400478a8:     	shlq	$0x6, %rax
1400478ac:     	movb	$0x0, 0x18(%rcx,%rax)
1400478b1:     	movq	0xc8(%r13), %rdx
1400478b8:     	movq	0x578(%rdx), %rax
1400478bf:     	leaq	(%r14,%r14,2), %rcx
1400478c3:     	shll	$0x7, %ecx
1400478c6:     	leaq	(%rbx,%rcx), %r9
1400478ca:     	movq	0xb0(%rbx,%rcx), %rcx
1400478d2:     	cmpq	$0x2, %rcx
1400478d6:     	jne	0x140047a04 <.text+0x46a04>
1400478dc:     	cmpq	%rax, 0xb8(%r9)
1400478e3:     	je	0x140047a4a <.text+0x46a4a>
1400478e9:     	movq	$0x0, 0xb0(%r9)
1400478f4:     	jmp	0x140047a4a <.text+0x46a4a>
1400478f9:     	cmpb	$0x0, 0x2b11(%rbx)
140047900:     	jne	0x14004ca09 <.text+0x4ba09>
140047906:     	movzbl	0xf040b(%rip), %eax     # 0x140137d18
14004790d:     	cmpb	$0x2, %al
14004790f:     	jne	0x14004793e <.text+0x4693e>
140047911:     	movq	0xf03f8(%rip), %rax     # 0x140137d10
140047918:     	movq	%gs:0x0, %rcx
140047921:     	movq	0x8(%rcx), %rcx
140047925:     	cmpq	0x8(%rax), %rcx
140047929:     	jae	0x14004793e <.text+0x4693e>
14004792b:     	movq	(%rax), %rax
14004792e:     	imulq	$0x1c0, %rcx, %rcx      # imm = 0x1C0
140047935:     	movb	$0x1, %dl
140047937:     	xchgb	%dl, 0x198(%rax,%rcx)
14004793e:     	leaq	0x2ae8(%rbx), %rbp
140047945:     	cmpl	$0x2, 0x138(%rbx)
14004794c:     	je	0x1400496f9 <.text+0x486f9>
140047952:     	movzbl	0x140f(%rbx), %r15d
14004795a:     	cmpq	$0xff, %r15
140047961:     	je	0x1400496f9 <.text+0x486f9>
140047967:     	movq	0x2a88(%rbx), %rdi
14004796e:     	movzbl	0x2b13(%rbx), %ecx
140047975:     	movzbl	0xf039c(%rip), %eax     # 0x140137d18
14004797c:     	cmpb	$0x2, %al
14004797e:     	jne	0x140047b19 <.text+0x46b19>
140047984:     	movq	0xf0385(%rip), %rax     # 0x140137d10
14004798b:     	movq	%gs:0x0, %rdx
140047994:     	movq	0x8(%rdx), %rdx
140047998:     	cmpq	0x8(%rax), %rdx
14004799c:     	jae	0x140047b19 <.text+0x46b19>
1400479a2:     	movq	(%rax), %rax
1400479a5:     	imulq	$0x1c0, %rdx, %r8       # imm = 0x1C0
1400479ac:     	leaq	(%rax,%r8), %rdx
1400479b0:     	movzbl	0x199(%rax,%r8), %eax
1400479b9:     	nopl	(%rax)
1400479c0:     	testb	%al, %al
1400479c2:     	je	0x140047b19 <.text+0x46b19>
1400479c8:     	leal	-0x1(%rax), %r8d
1400479cc:     	lock
1400479cd:     	cmpxchgb	%r8b, 0x199(%rdx)
1400479d5:     	jne	0x1400479c0 <.text+0x469c0>
1400479d7:     	cmpb	$0x1, %cl
1400479da:     	ja	0x140047975 <.text+0x46975>
1400479dc:     	incb	%cl
1400479de:     	movb	%cl, 0x2b13(%rbx)
1400479e4:     	jmp	0x140047975 <.text+0x46975>
1400479e6:     	movq	%rbx, %rcx
1400479e9:     	movq	%r13, %rdx
1400479ec:     	addq	$0x318, %rsp            # imm = 0x318
1400479f3:     	popq	%rbx
1400479f4:     	popq	%rbp
1400479f5:     	popq	%rdi
1400479f6:     	popq	%rsi
1400479f7:     	popq	%r12
1400479f9:     	popq	%r13
1400479fb:     	popq	%r14
1400479fd:     	popq	%r15
1400479ff:     	jmp	0x14004f640 <.text+0x4e640>
140047a04:     	cmpq	$0x74, 0x70(%rdx)
140047a09:     	jne	0x140047a4a <.text+0x46a4a>
140047a0b:     	cmpl	$0x1, %ecx
140047a0e:     	jne	0x140047a4a <.text+0x46a4a>
140047a10:     	movq	$0x2, 0xb0(%r9)
140047a1b:     	movq	%rax, 0xb8(%r9)
140047a22:     	movl	$0xffefffff, %eax       # imm = 0xFFEFFFFF
140047a27:     	andl	0xc(%rdx), %eax
140047a2a:     	movl	$0x100000, %ecx         # imm = 0x100000
140047a2f:     	andl	0xc(%r9), %ecx
140047a33:     	orl	%eax, %ecx
140047a35:     	movl	%ecx, 0xc(%rdx)
140047a38:     	andl	$0x1ffe, 0x110(%r13)    # imm = 0x1FFE
140047a43:     	movq	0xc8(%r13), %rdx
140047a4a:     	movq	0x70(%rdx), %r15
140047a4e:     	movq	%r15, 0x310(%rsp)
140047a56:     	cmpq	$0xbf, %r15
140047a5d:     	movq	%r9, 0x1d8(%rsp)
140047a65:     	movq	%r14, 0x278(%rsp)
140047a6d:     	ja	0x140047a8b <.text+0x46a8b>
140047a6f:     	movq	%r15, %rax
140047a72:     	shrq	$0x6, %rax
140047a76:     	movl	%r15d, %ecx
140047a79:     	andl	$0x3f, %ecx
140047a7c:     	movq	0x18(%r9,%rax,8), %r8
140047a81:     	btq	%rcx, %r8
140047a85:     	jae	0x140047df7 <.text+0x46df7>
140047a8b:     	movb	%r14b, 0xef(%rsp)
140047a93:     	movq	%r15, 0x2f0(%rsp)
140047a9b:     	movq	$0x2, 0x2f8(%rsp)
140047aa7:     	movq	%r15, 0x300(%rsp)
140047aaf:     	cmpq	$0x80, %r15
140047ab6:     	jg	0x140047da6 <.text+0x46da6>
140047abc:     	cmpq	$0x64, %r15
140047ac0:     	je	0x140047e57 <.text+0x46e57>
140047ac6:     	cmpq	$0x7c, %r15
140047aca:     	jne	0x140047dc3 <.text+0x46dc3>
140047ad0:     	movb	$0x4, %r12b
140047ad3:     	movq	0x1d8(%rsp), %rax
140047adb:     	testb	$0x10, 0xf(%rax)
140047adf:     	je	0x140047eeb <.text+0x46eeb>
140047ae5:     	movq	(%r13), %rdi
140047ae9:     	movabsq	$0x1fffffffffffffff, %rax # imm = 0x1FFFFFFFFFFFFFFF
140047af3:     	movq	0x78(%rdx), %rdx
140047af7:     	movq	0x13f0(%rbx), %r9
140047afe:     	cmpl	$0x2000, %edi           # imm = 0x2000
140047b04:     	jae	0x14004951a <.text+0x4851a>
140047b0a:     	leaq	0xd6a77(%rip), %r10     # 0x14011e588
140047b11:     	movl	%edi, %r8d
140047b14:     	jmp	0x14004b122 <.text+0x4a122>
140047b19:     	movq	0xc8(%r13), %rax
140047b20:     	testb	$-0x80, 0xab(%rax)
140047b27:     	jne	0x140047b6f <.text+0x46b6f>
140047b29:     	leaq	(%r15,%r15,2), %r9
140047b2d:     	shll	$0x7, %r9d
140047b31:     	movq	0xe0(%rbx,%r9), %rdx
140047b39:     	movq	0xe8(%rbx,%r9), %rcx
140047b41:     	movq	0xf0(%rbx,%r9), %r8
140047b49:     	movq	$0x2, 0xe0(%rbx,%r9)
140047b55:     	cmpq	$0x2, %rdx
140047b59:     	je	0x140047b6f <.text+0x46b6f>
140047b5b:     	movq	%r8, 0xa8(%rax)
140047b62:     	cmpq	$0x1, %rdx
140047b66:     	jne	0x140047b6f <.text+0x46b6f>
140047b68:     	movq	%rcx, 0xc8(%rax)
140047b6f:     	movzbl	0xf01a2(%rip), %eax     # 0x140137d18
140047b76:     	cmpb	$0x2, %al
140047b78:     	jne	0x140047bb1 <.text+0x46bb1>
140047b7a:     	movq	0xf018f(%rip), %rax     # 0x140137d10
140047b81:     	movq	%gs:0x0, %rcx
140047b8a:     	movq	0x8(%rcx), %rcx
140047b8e:     	cmpq	0x8(%rax), %rcx
140047b92:     	jae	0x140047bb1 <.text+0x46bb1>
140047b94:     	movq	(%rax), %rax
140047b97:     	imulq	$0x1c0, %rcx, %rcx      # imm = 0x1C0
140047b9e:     	movl	0x100(%rax,%rcx), %eax
140047ba5:     	andb	$0x7f, %al
140047ba7:     	addb	$-0x3, %al
140047ba9:     	cmpb	$-0x2, %al
140047bab:     	jae	0x14004935f <.text+0x4835f>
140047bb1:     	movq	%r13, %rax
140047bb4:     	movq	0xc0(%r13), %r13
140047bbb:     	movq	%rax, %r14
140047bbe:     	movq	0xc8(%rax), %r12
140047bc5:     	movb	%r15b, 0x28(%rsp)
140047bca:     	movq	%rbp, 0x20(%rsp)
140047bcf:     	movb	$0x0, 0x30(%rsp)
140047bd4:     	leaq	0x290(%rsp), %rcx
140047bdc:     	movq	%rbx, %rdx
140047bdf:     	movq	%r13, %r8
140047be2:     	movq	%r12, %r9
140047be5:     	callq	0x140086750 <.text+0x85750>
140047bea:     	movzbl	0x290(%rsp), %esi
140047bf2:     	movzbl	%sil, %eax
140047bf6:     	leaq	0xdbfc3(%rip), %rcx     # 0x140123bc0
140047bfd:     	movslq	(%rcx,%rax,4), %rax
140047c01:     	addq	%rcx, %rax
140047c04:     	jmpq	*%rax
140047c06:     	movq	0x298(%rsp), %rax
140047c0e:     	leaq	(%r15,%r15,2), %rdx
140047c12:     	shll	$0x7, %edx
140047c15:     	movq	0xe0(%rbx,%rdx), %r8
140047c1d:     	movq	0xf0(%rbx,%rdx), %rcx
140047c25:     	movq	$0x2, 0xe0(%rbx,%rdx)
140047c31:     	cmpq	$0x2, %r8
140047c35:     	movq	%r14, %r13
140047c38:     	jne	0x140047c53 <.text+0x46c53>
140047c3a:     	movq	0xc8(%r13), %rdx
140047c41:     	movq	0xa8(%rdx), %rcx
140047c48:     	movq	$0x0, 0xa8(%rdx)
140047c53:     	movq	$0x0, 0x170(%rsp)
140047c5f:     	movq	$0x0, 0x169(%rsp)
140047c6b:     	movq	%rax, 0x178(%rsp)
140047c73:     	movq	$0x0, 0x180(%rsp)
140047c7f:     	movq	$0x0, 0x188(%rsp)
140047c8b:     	movq	%rcx, 0x190(%rsp)
140047c93:     	movq	$0x0, 0x198(%rsp)
140047c9f:     	movb	$0x0, 0x168(%rsp)
140047ca7:     	movq	0xcb0(%rbx), %rax
140047cae:     	incq	%rax
140047cb1:     	movq	$-0x1, %rcx
140047cb8:     	cmoveq	%rcx, %rax
140047cbc:     	movq	%rax, 0xcb0(%rbx)
140047cc3:     	movq	0x1328(%rbx), %rax
140047cca:     	incq	%rax
140047ccd:     	cmoveq	%rcx, %rax
140047cd1:     	movq	%rax, 0x1328(%rbx)
140047cd8:     	leaq	0x168(%rsp), %rax
140047ce0:     	movq	%rax, 0x28(%rsp)
140047ce5:     	movb	%r15b, 0x20(%rsp)
140047cea:     	leaq	0x58(%rsp), %rcx
140047cef:     	movq	%rbx, %rdx
140047cf2:     	movq	%r13, %r8
140047cf5:     	movq	%rdi, %r9
140047cf8:     	callq	0x140085d40 <.text+0x84d40>
140047cfd:     	movl	0x58(%rsp), %r10d
140047d02:     	cmpl	$-0x1, %r10d
140047d06:     	je	0x1400496f9 <.text+0x486f9>
140047d0c:     	movzbl	0x5c(%rsp), %r11d
140047d12:     	movzwl	0x5d(%rsp), %eax
140047d17:     	movw	%ax, 0x150(%rsp)
140047d1f:     	movzbl	0x5f(%rsp), %eax
140047d24:     	movb	%al, 0x152(%rsp)
140047d2b:     	movzbl	0x60(%rsp), %eax
140047d30:     	movzbl	0x61(%rsp), %edx
140047d35:     	movzbl	0x62(%rsp), %ecx
140047d3a:     	movzbl	0x63(%rsp), %r8d
140047d40:     	movzbl	0x64(%rsp), %r9d
140047d46:     	movq	0x65(%rsp), %rsi
140047d4b:     	movq	%rsi, 0x240(%rsp)
140047d53:     	movq	0x6d(%rsp), %rsi
140047d58:     	movq	%rsi, 0x248(%rsp)
140047d60:     	movq	0x75(%rsp), %rsi
140047d65:     	movq	%rsi, 0x250(%rsp)
140047d6d:     	movq	0x7d(%rsp), %rsi
140047d72:     	movq	%rsi, 0x258(%rsp)
140047d7a:     	movq	0x85(%rsp), %rsi
140047d82:     	movq	%rsi, 0x260(%rsp)
140047d8a:     	movq	0x8d(%rsp), %rsi
140047d92:     	movq	%rsi, 0x268(%rsp)
140047d9a:     	movl	0x94(%rsp), %esi
140047da1:     	jmp	0x14004c84c <.text+0x4b84c>
140047da6:     	cmpq	$0x81, %r15
140047dad:     	je	0x140047e6a <.text+0x46e6a>
140047db3:     	movb	$0x8, %r12b
140047db6:     	cmpq	$0x400, %r15            # imm = 0x400
140047dbd:     	je	0x140047eeb <.text+0x46eeb>
140047dc3:     	movq	0x1d8(%rsp), %rcx
140047dcb:     	movq	0x10(%rcx), %rax
140047dcf:     	movq	%rax, 0x68(%rsp)
140047dd4:     	movq	(%rcx), %rax
140047dd7:     	movq	0x8(%rcx), %rcx
140047ddb:     	movq	%rcx, 0x60(%rsp)
140047de0:     	movq	%rax, 0x58(%rsp)
140047de5:     	cmpq	$0xbf, %r15
140047dec:     	jbe	0x140047e9b <.text+0x46e9b>
140047df2:     	jmp	0x140047ec5 <.text+0x46ec5>
140047df7:     	movq	(%r9,%rax,8), %rax
140047dfb:     	notq	%rax
140047dfe:     	shrq	%cl, %rax
140047e01:     	movb	%r14b, 0xef(%rsp)
140047e09:     	movq	%r15, 0x2f0(%rsp)
140047e11:     	andq	$0x1, %rax
140047e15:     	movq	%rax, 0x2f8(%rsp)
140047e1d:     	movq	%r15, 0x300(%rsp)
140047e25:     	je	0x140047ead <.text+0x46ead>
140047e2b:     	movb	$0x2, %r12b
140047e2e:     	leal	-0x60(%r15), %eax
140047e32:     	cmpl	$0x2, %eax
140047e35:     	jb	0x140047eeb <.text+0x46eeb>
140047e3b:     	cmpl	$0x7f, %r15d
140047e3f:     	je	0x14004b23a <.text+0x4a23a>
140047e45:     	cmpl	$0x72, %r15d
140047e49:     	jne	0x14004b35b <.text+0x4a35b>
140047e4f:     	movb	$0x3, %r12b
140047e52:     	jmp	0x140047eeb <.text+0x46eeb>
140047e57:     	movb	$0xb, %r12b
140047e5a:     	cmpb	$0x0, 0x156(%r9)
140047e62:     	jne	0x140047eeb <.text+0x46eeb>
140047e68:     	jmp	0x140047e79 <.text+0x46e79>
140047e6a:     	movb	$0x5, %r12b
140047e6d:     	cmpl	$0x50554c5a, 0x5fc(%rdx) # imm = 0x50554C5A
140047e77:     	je	0x140047eeb <.text+0x46eeb>
140047e79:     	movq	0x1d8(%rsp), %rcx
140047e81:     	movq	0x10(%rcx), %rax
140047e85:     	movq	%rax, 0x68(%rsp)
140047e8a:     	movq	(%rcx), %rax
140047e8d:     	movq	0x8(%rcx), %rcx
140047e91:     	movq	%rcx, 0x60(%rsp)
140047e96:     	movq	%rax, 0x58(%rsp)
140047e9b:     	movq	%r15, %rax
140047e9e:     	shrq	$0x6, %rax
140047ea2:     	movq	0x58(%rsp,%rax,8), %rax
140047ea7:     	btq	%r15, %rax
140047eab:     	jae	0x140047ec5 <.text+0x46ec5>
140047ead:     	leaq	0x680(%rbx), %rdi
140047eb4:     	cmpq	$0xc0, %r15
140047ebb:     	setb	%cl
140047ebe:     	movb	$0xc, %r12b
140047ec1:     	xorl	%eax, %eax
140047ec3:     	jmp	0x140047eff <.text+0x46eff>
140047ec5:     	movb	$0x2, %al
140047ec7:     	movb	$0xe, %r12b
140047eca:     	leaq	-0x74(%r15), %rcx
140047ece:     	cmpq	$0x12, %rcx
140047ed2:     	ja	0x140049544 <.text+0x48544>
140047ed8:     	leaq	0xdbcf1(%rip), %rdx     # 0x140123bd0
140047edf:     	movslq	(%rdx,%rcx,4), %rcx
140047ee3:     	addq	%rdx, %rcx
140047ee6:     	jmpq	*%rcx
140047ee8:     	movb	$0x7, %r12b
140047eeb:     	movb	$0x1, %al
140047eed:     	leaq	0x680(%rbx), %rdi
140047ef4:     	movb	$0x1, %cl
140047ef6:     	cmpq	$0xc0, %r15
140047efd:     	jae	0x140047f1f <.text+0x46f1f>
140047eff:     	movq	0x680(%rbx,%r15,8), %rdx
140047f07:     	incq	%rdx
140047f0a:     	movq	$-0x1, %r8
140047f11:     	cmovneq	%rdx, %r8
140047f15:     	movq	%r8, 0x680(%rbx,%r15,8)
140047f1d:     	jmp	0x140047f64 <.text+0x46f64>
140047f1f:     	cmpq	$0x400, %r15            # imm = 0x400
140047f26:     	jne	0x140047f46 <.text+0x46f46>
140047f28:     	movq	0xc88(%rbx), %rcx
140047f2f:     	incq	%rcx
140047f32:     	movq	$-0x1, %rdx
140047f39:     	cmovneq	%rcx, %rdx
140047f3d:     	movq	%rdx, 0xc88(%rbx)
140047f44:     	jmp	0x140047f62 <.text+0x46f62>
140047f46:     	movq	0xc90(%rbx), %rcx
140047f4d:     	incq	%rcx
140047f50:     	movq	$-0x1, %rdx
140047f57:     	cmovneq	%rcx, %rdx
140047f5b:     	movq	%rdx, 0xc90(%rbx)
140047f62:     	xorl	%ecx, %ecx
140047f64:     	movzbl	%al, %r14d
140047f68:     	movq	0xc98(%rbx,%r14,8), %rax
140047f70:     	incq	%rax
140047f73:     	movq	$-0x1, %rdx
140047f7a:     	cmoveq	%rdx, %rax
140047f7e:     	movq	%rax, 0xc98(%rbx,%r14,8)
140047f86:     	movq	0xc80(%rbx), %rax
140047f8d:     	incq	%rax
140047f90:     	cmoveq	%rdx, %rax
140047f94:     	movq	%rax, 0xc80(%rbx)
140047f9b:     	testb	%cl, %cl
140047f9d:     	je	0x140047fb8 <.text+0x46fb8>
140047f9f:     	movq	0xcf8(%rbx,%r15,8), %rcx
140047fa7:     	incq	%rcx
140047faa:     	cmoveq	%rdx, %rcx
140047fae:     	movq	%rcx, 0xcf8(%rbx,%r15,8)
140047fb6:     	jmp	0x140047fed <.text+0x46fed>
140047fb8:     	cmpq	$0x400, %r15            # imm = 0x400
140047fbf:     	jne	0x140047fd8 <.text+0x46fd8>
140047fc1:     	movq	0x1300(%rbx), %rcx
140047fc8:     	incq	%rcx
140047fcb:     	cmovneq	%rcx, %rdx
140047fcf:     	movq	%rdx, 0x1300(%rbx)
140047fd6:     	jmp	0x140047fed <.text+0x46fed>
140047fd8:     	movq	0x1308(%rbx), %rcx
140047fdf:     	incq	%rcx
140047fe2:     	cmovneq	%rcx, %rdx
140047fe6:     	movq	%rdx, 0x1308(%rbx)
140047fed:     	movq	0x1310(%rbx,%r14,8), %rcx
140047ff5:     	incq	%rcx
140047ff8:     	movq	$-0x1, %rdx
140047fff:     	cmoveq	%rdx, %rcx
140048003:     	movq	%rcx, 0x1310(%rbx,%r14,8)
14004800b:     	movq	0x12f8(%rbx), %rcx
140048012:     	incq	%rcx
140048015:     	cmoveq	%rdx, %rcx
140048019:     	movq	%rcx, 0x12f8(%rbx)
140048020:     	cmpq	$0x7d0, %rax            # imm = 0x7D0
140048026:     	jb	0x140048b85 <.text+0x47b85>
14004802c:     	movl	%r12d, 0x1e4(%rsp)
140048034:     	movq	%rbp, 0x228(%rsp)
14004803c:     	movq	%r13, 0x50(%rsp)
140048041:     	movq	0xc98(%rbx), %rax
140048048:     	movq	%rax, 0x2d8(%rsp)
140048050:     	movq	0xca0(%rbx), %rax
140048057:     	movq	%rax, 0x150(%rsp)
14004805f:     	movq	0xca8(%rbx), %rax
140048066:     	movq	%rax, 0x2b8(%rsp)
14004806e:     	movq	0xefc7b(%rip), %rax     # 0x140137cf0
140048075:     	cmpq	$0x3, %rax
140048079:     	jb	0x140048202 <.text+0x47202>
14004807f:     	leaq	0xc80(%rbx), %rax
140048086:     	leaq	0x12f8(%rbx), %rcx
14004808d:     	leaq	0xcb0(%rbx), %rdx
140048094:     	leaq	0xcb8(%rbx), %r8
14004809b:     	leaq	0xcc0(%rbx), %r9
1400480a2:     	movq	%rax, 0x58(%rsp)
1400480a7:     	leaq	-0x2483e(%rip), %rax    # 0x140023870 <.text+0x22870>
1400480ae:     	movq	%rax, 0x60(%rsp)
1400480b3:     	movq	%rcx, 0x68(%rsp)
1400480b8:     	movq	%rax, 0x70(%rsp)
1400480bd:     	leaq	0x2d8(%rsp), %rcx
1400480c5:     	movq	%rcx, 0x78(%rsp)
1400480ca:     	movq	%rax, 0x80(%rsp)
1400480d2:     	leaq	0x150(%rsp), %rcx
1400480da:     	movq	%rcx, 0x88(%rsp)
1400480e2:     	movq	%rax, 0x90(%rsp)
1400480ea:     	leaq	0x2b8(%rsp), %rcx
1400480f2:     	movq	%rcx, 0x98(%rsp)
1400480fa:     	movq	%rax, 0xa0(%rsp)
140048102:     	movq	%rdx, 0xa8(%rsp)
14004810a:     	movq	%rax, 0xb0(%rsp)
140048112:     	movq	%r8, 0xb8(%rsp)
14004811a:     	movq	%rax, 0xc0(%rsp)
140048122:     	movq	%r9, 0xc8(%rsp)
14004812a:     	movq	%rax, 0xd0(%rsp)
140048132:     	movq	$0x3, 0x198(%rsp)
14004813e:     	leaq	0xcea13(%rip), %rax     # 0x140116b58
140048145:     	movq	%rax, 0x1a0(%rsp)
14004814d:     	movq	$0xe, 0x1a8(%rsp)
140048159:     	leaq	0xce964(%rip), %rcx     # 0x140116ac4
140048160:     	movq	%rcx, 0x1b8(%rsp)
140048168:     	leaq	0x58(%rsp), %rcx
14004816d:     	movq	%rcx, 0x1c0(%rsp)
140048175:     	movq	$0x0, 0x168(%rsp)
140048181:     	movq	%rax, 0x170(%rsp)
140048189:     	movq	$0xe, 0x178(%rsp)
140048195:     	movq	$0x0, 0x180(%rsp)
1400481a1:     	leaq	0xce858(%rip), %rax     # 0x140116a00
1400481a8:     	movq	%rax, 0x188(%rsp)
1400481b0:     	movq	$0x1b, 0x190(%rsp)
1400481bc:     	movabsq	$0xd100000001, %rax     # imm = 0xD100000001
1400481c6:     	movq	%rax, 0x1b0(%rsp)
1400481ce:     	movq	0xef8eb(%rip), %rax     # 0x140137ac0
1400481d5:     	cmpq	$0x2, %rax
1400481d9:     	leaq	0xce360(%rip), %rax     # 0x140116540
1400481e0:     	cmoveq	0xe8e60(%rip), %rax     # 0x140131048
1400481e8:     	leaq	0xce381(%rip), %rcx     # 0x140116570
1400481ef:     	cmoveq	0xe8e49(%rip), %rcx     # 0x140131040
1400481f7:     	leaq	0x168(%rsp), %rdx
1400481ff:     	callq	*0x20(%rax)
140048202:     	movabsq	$0x1fffffffffffffff, %r13 # imm = 0x1FFFFFFFFFFFFFFF
14004820c:     	xorl	%r12d, %r12d
14004820f:     	decq	%r13
140048212:     	jmp	0x14004825d <.text+0x4725d>
140048214:     	movq	%rax, 0xa0(%rsp)
14004821c:     	movq	0xef89d(%rip), %rax     # 0x140137ac0
140048223:     	cmpq	$0x2, %rax
140048227:     	movq	0xe8e1a(%rip), %rax     # 0x140131048
14004822e:     	leaq	0xce30b(%rip), %rcx     # 0x140116540
140048235:     	cmovneq	%rcx, %rax
140048239:     	movq	0xe8e00(%rip), %rcx     # 0x140131040
140048240:     	leaq	0xce329(%rip), %rdx     # 0x140116570
140048247:     	cmovneq	%rdx, %rcx
14004824b:     	leaq	0x58(%rsp), %rdx
140048250:     	callq	*0x20(%rax)
140048253:     	cmpq	$0x6, %r12
140048257:     	je	0x1400485b2 <.text+0x475b2>
14004825d:     	incq	%r12
140048260:     	xorl	%r8d, %r8d
140048263:     	xorl	%edx, %edx
140048265:     	nopw	%cs:(%rax,%rax)
140048270:     	cmpq	$0x600, %r8             # imm = 0x600
140048277:     	je	0x1400485b2 <.text+0x475b2>
14004827d:     	movq	%rdx, %rbp
140048280:     	movq	%r8, %r9
140048283:     	leaq	0x8(%r8), %r10
140048287:     	movq	(%rdi,%r8), %rax
14004828b:     	testq	%rax, %rax
14004828e:     	jne	0x1400482d4 <.text+0x472d4>
140048290:     	leaq	0x10(%r9), %r8
140048294:     	movq	0x8(%rdi,%r9), %rax
140048299:     	testq	%rax, %rax
14004829c:     	jne	0x1400482e1 <.text+0x472e1>
14004829e:     	movq	0x10(%rdi,%r9), %rax
1400482a3:     	testq	%rax, %rax
1400482a6:     	jne	0x1400482f5 <.text+0x472f5>
1400482a8:     	leaq	0x4(%rbp), %rdx
1400482ac:     	leaq	0x20(%r9), %r8
1400482b0:     	movq	0x18(%rdi,%r9), %rax
1400482b5:     	testq	%rax, %rax
1400482b8:     	je	0x140048270 <.text+0x47270>
1400482ba:     	addq	$0x18, %r9
1400482be:     	orq	$0x3, %rbp
1400482c2:     	leaq	(%rdi,%r9), %rcx
1400482c6:     	cmpq	$0x600, %r8             # imm = 0x600
1400482cd:     	jne	0x140048311 <.text+0x47311>
1400482cf:     	jmp	0x1400483c5 <.text+0x473c5>
1400482d4:     	leaq	(%rdi,%r9), %rcx
1400482d8:     	movq	%rbp, %rdx
1400482db:     	orq	$0x1, %rdx
1400482df:     	jmp	0x14004830e <.text+0x4730e>
1400482e1:     	movq	%rbp, %rdx
1400482e4:     	orq	$0x1, %rbp
1400482e8:     	leaq	(%rdi,%r10), %rcx
1400482ec:     	orq	$0x2, %rdx
1400482f0:     	movq	%r10, %r9
1400482f3:     	jmp	0x140048311 <.text+0x47311>
1400482f5:     	movq	%r9, %r10
1400482f8:     	addq	$0x18, %r10
1400482fc:     	movq	%rbp, %rdx
1400482ff:     	orq	$0x2, %rbp
140048303:     	leaq	(%rdi,%r8), %rcx
140048307:     	orq	$0x3, %rdx
14004830b:     	movq	%r8, %r9
14004830e:     	movq	%r10, %r8
140048311:     	movl	$0x5f8, %r10d           # imm = 0x5F8
140048317:     	subq	%r9, %r10
14004831a:     	movq	%r10, %rsi
14004831d:     	shrq	$0x3, %rsi
140048321:     	cmpq	$0x1, %rsi
140048325:     	adcq	$0x0, %rsi
140048329:     	cmpq	$0x10, %r10
14004832d:     	jae	0x140048334 <.text+0x47334>
14004832f:     	movq	%rdx, %r9
140048332:     	jmp	0x1400483a2 <.text+0x473a2>
140048334:     	movq	%rsi, %r10
140048337:     	andq	%r13, %r10
14004833a:     	leaq	(%rdx,%r10), %r9
14004833e:     	jmp	0x140048352 <.text+0x47352>
140048340:     	leaq	0x8(%r11), %r8
140048344:     	addq	$0x2, %rdx
140048348:     	addq	$0x8, %r8
14004834c:     	addq	$-0x2, %r10
140048350:     	je	0x140048395 <.text+0x47395>
140048352:     	movq	%r8, %r11
140048355:     	movq	(%rdi,%r8), %r8
140048359:     	testq	%r8, %r8
14004835c:     	je	0x140048371 <.text+0x47371>
14004835e:     	cmpq	%r8, %rax
140048361:     	cmovbeq	%r8, %rax
140048365:     	cmovbeq	%rdx, %rbp
140048369:     	leaq	(%rdi,%r11), %r8
14004836d:     	cmovbeq	%r8, %rcx
140048371:     	movq	0x8(%r11,%rdi), %r8
140048376:     	testq	%r8, %r8
140048379:     	je	0x140048340 <.text+0x47340>
14004837b:     	cmpq	%r8, %rax
14004837e:     	cmovbeq	%r8, %rax
140048382:     	leaq	0x1(%rdx), %r8
140048386:     	cmovbeq	%r8, %rbp
14004838a:     	leaq	0x8(%r11,%rdi), %r8
14004838f:     	cmovbeq	%r8, %rcx
140048393:     	jmp	0x140048340 <.text+0x47340>
140048395:     	testb	$0x1, %sil
140048399:     	je	0x1400483c2 <.text+0x473c2>
14004839b:     	addq	$0x10, %r11
14004839f:     	movq	%r11, %r8
1400483a2:     	leaq	(%rdi,%r8), %rdx
1400483a6:     	movq	(%rdi,%r8), %r8
1400483aa:     	testq	%r8, %r8
1400483ad:     	sete	%r10b
1400483b1:     	cmpq	%r8, %rax
1400483b4:     	seta	%al
1400483b7:     	orb	%r10b, %al
1400483ba:     	cmoveq	%r9, %rbp
1400483be:     	cmoveq	%rdx, %rcx
1400483c2:     	movq	(%rcx), %rax
1400483c5:     	movq	$0x0, (%rcx)
1400483cc:     	movq	%rax, 0x1e8(%rsp)
1400483d4:     	movq	%rbp, %rcx
1400483d7:     	callq	0x1400c4c40 <.text+0xc3c40>
1400483dc:     	cmpb	$-0x1, %al
1400483de:     	je	0x1400484ce <.text+0x474ce>
1400483e4:     	movb	%al, 0xf0(%rsp)
1400483eb:     	movb	%dl, 0xf1(%rsp)
1400483f2:     	movq	0xef8f7(%rip), %rax     # 0x140137cf0
1400483f9:     	cmpq	$0x2, %rax
1400483fd:     	jbe	0x140048253 <.text+0x47253>
140048403:     	leaq	0x1e8(%rsp), %rax
14004840b:     	movq	%rax, 0x168(%rsp)
140048413:     	leaq	-0x24baa(%rip), %rax    # 0x140023870 <.text+0x22870>
14004841a:     	movq	%rax, 0x170(%rsp)
140048422:     	leaq	0xf0(%rsp), %rax
14004842a:     	movq	%rax, 0x178(%rsp)
140048432:     	leaq	0x1b5a7(%rip), %rax     # 0x1400639e0 <.text+0x629e0>
140048439:     	movq	%rax, 0x180(%rsp)
140048441:     	movq	$0x3, 0x88(%rsp)
14004844d:     	leaq	0xce704(%rip), %rax     # 0x140116b58
140048454:     	movq	%rax, 0x90(%rsp)
14004845c:     	movq	$0xe, 0x98(%rsp)
140048468:     	leaq	0xce849(%rip), %rcx     # 0x140116cb8
14004846f:     	movq	%rcx, 0xa8(%rsp)
140048477:     	leaq	0x168(%rsp), %rcx
14004847f:     	movq	%rcx, 0xb0(%rsp)
140048487:     	movq	$0x0, 0x58(%rsp)
140048490:     	movq	%rax, 0x60(%rsp)
140048495:     	movq	$0xe, 0x68(%rsp)
14004849e:     	movq	$0x0, 0x70(%rsp)
1400484a7:     	leaq	0xce552(%rip), %rax     # 0x140116a00
1400484ae:     	movq	%rax, 0x78(%rsp)
1400484b3:     	movq	$0x1b, 0x80(%rsp)
1400484bf:     	movabsq	$0xe100000001, %rax     # imm = 0xE100000001
1400484c9:     	jmp	0x140048214 <.text+0x47214>
1400484ce:     	movq	0xef81b(%rip), %rax     # 0x140137cf0
1400484d5:     	cmpq	$0x3, %rax
1400484d9:     	jb	0x140048253 <.text+0x47253>
1400484df:     	movq	%rbp, 0xf0(%rsp)
1400484e7:     	leaq	0x1e8(%rsp), %rax
1400484ef:     	movq	%rax, 0x168(%rsp)
1400484f7:     	leaq	-0x24c8e(%rip), %rax    # 0x140023870 <.text+0x22870>
1400484fe:     	movq	%rax, 0x170(%rsp)
140048506:     	leaq	0xf0(%rsp), %rax
14004850e:     	movq	%rax, 0x178(%rsp)
140048516:     	leaq	-0x259cd(%rip), %rax    # 0x140022b50 <.text+0x21b50>
14004851d:     	movq	%rax, 0x180(%rsp)
140048525:     	movq	$0x3, 0x88(%rsp)
140048531:     	leaq	0xce620(%rip), %rax     # 0x140116b58
140048538:     	movq	%rax, 0x90(%rsp)
140048540:     	movq	$0xe, 0x98(%rsp)
14004854c:     	leaq	0xce73c(%rip), %rcx     # 0x140116c8f
140048553:     	movq	%rcx, 0xa8(%rsp)
14004855b:     	leaq	0x168(%rsp), %rcx
140048563:     	movq	%rcx, 0xb0(%rsp)
14004856b:     	movq	$0x0, 0x58(%rsp)
140048574:     	movq	%rax, 0x60(%rsp)
140048579:     	movq	$0xe, 0x68(%rsp)
140048582:     	movq	$0x0, 0x70(%rsp)
14004858b:     	leaq	0xce46e(%rip), %rax     # 0x140116a00
140048592:     	movq	%rax, 0x78(%rsp)
140048597:     	movq	$0x1b, 0x80(%rsp)
1400485a3:     	movabsq	$0xe200000001, %rax     # imm = 0xE200000001
1400485ad:     	jmp	0x140048214 <.text+0x47214>
1400485b2:     	cmpq	$0x0, 0xc88(%rbx)
1400485ba:     	je	0x1400486b6 <.text+0x476b6>
1400485c0:     	movq	0xef729(%rip), %rax     # 0x140137cf0
1400485c7:     	cmpq	$0x2, %rax
1400485cb:     	jbe	0x1400486b6 <.text+0x476b6>
1400485d1:     	leaq	0xc88(%rbx), %rax
1400485d8:     	movq	%rax, 0x168(%rsp)
1400485e0:     	leaq	-0x24d77(%rip), %rax    # 0x140023870 <.text+0x22870>
1400485e7:     	movq	%rax, 0x170(%rsp)
1400485ef:     	movq	$0x3, 0x88(%rsp)
1400485fb:     	leaq	0xce556(%rip), %rcx     # 0x140116b58
140048602:     	movq	%rcx, 0x90(%rsp)
14004860a:     	movq	$0xe, 0x98(%rsp)
140048616:     	leaq	0xce549(%rip), %rax     # 0x140116b66
14004861d:     	movq	%rax, 0xa8(%rsp)
140048625:     	leaq	0x168(%rsp), %rax
14004862d:     	movq	%rax, 0xb0(%rsp)
140048635:     	movq	$0x0, 0x58(%rsp)
14004863e:     	movq	%rcx, 0x60(%rsp)
140048643:     	movq	$0xe, 0x68(%rsp)
14004864c:     	movq	$0x0, 0x70(%rsp)
140048655:     	leaq	0xce3a4(%rip), %rax     # 0x140116a00
14004865c:     	movq	%rax, 0x78(%rsp)
140048661:     	movq	$0x1b, 0x80(%rsp)
14004866d:     	movabsq	$0xe600000001, %rax     # imm = 0xE600000001
140048677:     	movq	%rax, 0xa0(%rsp)
14004867f:     	movq	0xef43a(%rip), %rax     # 0x140137ac0
140048686:     	cmpq	$0x2, %rax
14004868a:     	movq	0xe89b7(%rip), %rax     # 0x140131048
140048691:     	leaq	0xcdea8(%rip), %rcx     # 0x140116540
140048698:     	cmovneq	%rcx, %rax
14004869c:     	movq	0xe899d(%rip), %rcx     # 0x140131040
1400486a3:     	leaq	0xcdec6(%rip), %rdx     # 0x140116570
1400486aa:     	cmovneq	%rdx, %rcx
1400486ae:     	leaq	0x58(%rsp), %rdx
1400486b3:     	callq	*0x20(%rax)
1400486b6:     	cmpq	$0x0, 0xc90(%rbx)
1400486be:     	movq	0x50(%rsp), %r13
1400486c3:     	movl	0x1e4(%rsp), %r12d
1400486cb:     	je	0x1400487c7 <.text+0x477c7>
1400486d1:     	movq	0xef618(%rip), %rax     # 0x140137cf0
1400486d8:     	cmpq	$0x2, %rax
1400486dc:     	jbe	0x1400487c7 <.text+0x477c7>
1400486e2:     	leaq	0xc90(%rbx), %rax
1400486e9:     	movq	%rax, 0x168(%rsp)
1400486f1:     	leaq	-0x24e88(%rip), %rax    # 0x140023870 <.text+0x22870>
1400486f8:     	movq	%rax, 0x170(%rsp)
140048700:     	movq	$0x3, 0x88(%rsp)
14004870c:     	leaq	0xce445(%rip), %rcx     # 0x140116b58
140048713:     	movq	%rcx, 0x90(%rsp)
14004871b:     	movq	$0xe, 0x98(%rsp)
140048727:     	leaq	0xce459(%rip), %rax     # 0x140116b87
14004872e:     	movq	%rax, 0xa8(%rsp)
140048736:     	leaq	0x168(%rsp), %rax
14004873e:     	movq	%rax, 0xb0(%rsp)
140048746:     	movq	$0x0, 0x58(%rsp)
14004874f:     	movq	%rcx, 0x60(%rsp)
140048754:     	movq	$0xe, 0x68(%rsp)
14004875d:     	movq	$0x0, 0x70(%rsp)
140048766:     	leaq	0xce293(%rip), %rax     # 0x140116a00
14004876d:     	movq	%rax, 0x78(%rsp)
140048772:     	movq	$0x1b, 0x80(%rsp)
14004877e:     	movabsq	$0xe900000001, %rax     # imm = 0xE900000001
140048788:     	movq	%rax, 0xa0(%rsp)
140048790:     	movq	0xef329(%rip), %rax     # 0x140137ac0
140048797:     	cmpq	$0x2, %rax
14004879b:     	movq	0xe88a6(%rip), %rax     # 0x140131048
1400487a2:     	leaq	0xcdd97(%rip), %rcx     # 0x140116540
1400487a9:     	cmovneq	%rcx, %rax
1400487ad:     	movq	0xe888c(%rip), %rcx     # 0x140131040
1400487b4:     	leaq	0xcddb5(%rip), %rdx     # 0x140116570
1400487bb:     	cmovneq	%rdx, %rcx
1400487bf:     	leaq	0x58(%rsp), %rdx
1400487c4:     	callq	*0x20(%rax)
1400487c7:     	cmpq	$0x0, 0xce8(%rbx)
1400487cf:     	movq	0x228(%rsp), %rbp
1400487d7:     	je	0x1400488d3 <.text+0x478d3>
1400487dd:     	movq	0xef50c(%rip), %rax     # 0x140137cf0
1400487e4:     	cmpq	$0x2, %rax
1400487e8:     	jbe	0x1400488d3 <.text+0x478d3>
1400487ee:     	leaq	0xce8(%rbx), %rax
1400487f5:     	movq	%rax, 0x168(%rsp)
1400487fd:     	leaq	-0x24f94(%rip), %rax    # 0x140023870 <.text+0x22870>
140048804:     	movq	%rax, 0x170(%rsp)
14004880c:     	movq	$0x3, 0x88(%rsp)
140048818:     	leaq	0xce339(%rip), %rcx     # 0x140116b58
14004881f:     	movq	%rcx, 0x90(%rsp)
140048827:     	movq	$0xe, 0x98(%rsp)
140048833:     	leaq	0xce36a(%rip), %rax     # 0x140116ba4
14004883a:     	movq	%rax, 0xa8(%rsp)
140048842:     	leaq	0x168(%rsp), %rax
14004884a:     	movq	%rax, 0xb0(%rsp)
140048852:     	movq	$0x0, 0x58(%rsp)
14004885b:     	movq	%rcx, 0x60(%rsp)
140048860:     	movq	$0xe, 0x68(%rsp)
140048869:     	movq	$0x0, 0x70(%rsp)
140048872:     	leaq	0xce187(%rip), %rax     # 0x140116a00
140048879:     	movq	%rax, 0x78(%rsp)
14004887e:     	movq	$0x1b, 0x80(%rsp)
14004888a:     	movabsq	$0xec00000001, %rax     # imm = 0xEC00000001
140048894:     	movq	%rax, 0xa0(%rsp)
14004889c:     	movq	0xef21d(%rip), %rax     # 0x140137ac0
1400488a3:     	cmpq	$0x2, %rax
1400488a7:     	movq	0xe879a(%rip), %rax     # 0x140131048
1400488ae:     	leaq	0xcdc8b(%rip), %rcx     # 0x140116540
1400488b5:     	cmovneq	%rcx, %rax
1400488b9:     	movq	0xe8780(%rip), %rcx     # 0x140131040
1400488c0:     	leaq	0xcdca9(%rip), %rdx     # 0x140116570
1400488c7:     	cmovneq	%rdx, %rcx
1400488cb:     	leaq	0x58(%rsp), %rdx
1400488d0:     	callq	*0x20(%rax)
1400488d3:     	cmpq	$0x0, 0xcf0(%rbx)
1400488db:     	je	0x1400489d7 <.text+0x479d7>
1400488e1:     	movq	0xef408(%rip), %rax     # 0x140137cf0
1400488e8:     	cmpq	$0x2, %rax
1400488ec:     	jbe	0x1400489d7 <.text+0x479d7>
1400488f2:     	leaq	0xcf0(%rbx), %rax
1400488f9:     	movq	%rax, 0x168(%rsp)
140048901:     	leaq	-0x25098(%rip), %rax    # 0x140023870 <.text+0x22870>
140048908:     	movq	%rax, 0x170(%rsp)
140048910:     	movq	$0x3, 0x88(%rsp)
14004891c:     	leaq	0xce235(%rip), %rcx     # 0x140116b58
140048923:     	movq	%rcx, 0x90(%rsp)
14004892b:     	movq	$0xe, 0x98(%rsp)
140048937:     	leaq	0xce2a5(%rip), %rax     # 0x140116be3
14004893e:     	movq	%rax, 0xa8(%rsp)
140048946:     	leaq	0x168(%rsp), %rax
14004894e:     	movq	%rax, 0xb0(%rsp)
140048956:     	movq	$0x0, 0x58(%rsp)
14004895f:     	movq	%rcx, 0x60(%rsp)
140048964:     	movq	$0xe, 0x68(%rsp)
14004896d:     	movq	$0x0, 0x70(%rsp)
140048976:     	leaq	0xce083(%rip), %rax     # 0x140116a00
14004897d:     	movq	%rax, 0x78(%rsp)
140048982:     	movq	$0x1b, 0x80(%rsp)
14004898e:     	movabsq	$0xf200000001, %rax     # imm = 0xF200000001
140048998:     	movq	%rax, 0xa0(%rsp)
1400489a0:     	movq	0xef119(%rip), %rax     # 0x140137ac0
1400489a7:     	cmpq	$0x2, %rax
1400489ab:     	movq	0xe8696(%rip), %rax     # 0x140131048
1400489b2:     	leaq	0xcdb87(%rip), %rcx     # 0x140116540
1400489b9:     	cmovneq	%rcx, %rax
1400489bd:     	movq	0xe867c(%rip), %rcx     # 0x140131040
1400489c4:     	leaq	0xcdba5(%rip), %rdx     # 0x140116570
1400489cb:     	cmovneq	%rdx, %rcx
1400489cf:     	leaq	0x58(%rsp), %rdx
1400489d4:     	callq	*0x20(%rax)
1400489d7:     	movq	0xcc8(%rbx), %rax
1400489de:     	movq	%rax, 0x240(%rsp)
1400489e6:     	movq	0xcd0(%rbx), %rcx
1400489ed:     	movq	%rcx, 0x1e8(%rsp)
1400489f5:     	movq	0xcd8(%rbx), %rdx
1400489fc:     	movq	%rdx, 0xf0(%rsp)
140048a04:     	addq	%rax, %rcx
140048a07:     	addq	%rdx, %rcx
140048a0a:     	addq	0xce0(%rbx), %rcx
140048a11:     	je	0x140048b4f <.text+0x47b4f>
140048a17:     	movq	0xef2d2(%rip), %rax     # 0x140137cf0
140048a1e:     	cmpq	$0x3, %rax
140048a22:     	jb	0x140048b4f <.text+0x47b4f>
140048a28:     	leaq	0xce0(%rbx), %rax
140048a2f:     	leaq	0x240(%rsp), %rcx
140048a37:     	movq	%rcx, 0x168(%rsp)
140048a3f:     	leaq	-0x251d6(%rip), %rcx    # 0x140023870 <.text+0x22870>
140048a46:     	movq	%rcx, 0x170(%rsp)
140048a4e:     	leaq	0x1e8(%rsp), %rdx
140048a56:     	movq	%rdx, 0x178(%rsp)
140048a5e:     	movq	%rcx, 0x180(%rsp)
140048a66:     	leaq	0xf0(%rsp), %rdx
140048a6e:     	movq	%rdx, 0x188(%rsp)
140048a76:     	movq	%rcx, 0x190(%rsp)
140048a7e:     	movq	%rax, 0x198(%rsp)
140048a86:     	movq	%rcx, 0x1a0(%rsp)
140048a8e:     	movq	$0x3, 0x88(%rsp)
140048a9a:     	leaq	0xce0b7(%rip), %rcx     # 0x140116b58
140048aa1:     	movq	%rcx, 0x90(%rsp)
140048aa9:     	movq	$0xe, 0x98(%rsp)
140048ab5:     	leaq	0xce167(%rip), %rax     # 0x140116c23
140048abc:     	movq	%rax, 0xa8(%rsp)
140048ac4:     	leaq	0x168(%rsp), %rax
140048acc:     	movq	%rax, 0xb0(%rsp)
140048ad4:     	movq	$0x0, 0x58(%rsp)
140048add:     	movq	%rcx, 0x60(%rsp)
140048ae2:     	movq	$0xe, 0x68(%rsp)
140048aeb:     	movq	$0x0, 0x70(%rsp)
140048af4:     	leaq	0xcdf05(%rip), %rax     # 0x140116a00
140048afb:     	movq	%rax, 0x78(%rsp)
140048b00:     	movq	$0x1b, 0x80(%rsp)
140048b0c:     	movabsq	$0xf900000001, %rax     # imm = 0xF900000001
140048b16:     	movq	%rax, 0xa0(%rsp)
140048b1e:     	movq	0xeef9b(%rip), %rax     # 0x140137ac0
140048b25:     	cmpq	$0x2, %rax
140048b29:     	leaq	0xcda10(%rip), %rax     # 0x140116540
140048b30:     	cmoveq	0xe8510(%rip), %rax     # 0x140131048
140048b38:     	leaq	0xcda31(%rip), %rcx     # 0x140116570
140048b3f:     	cmoveq	0xe84f9(%rip), %rcx     # 0x140131040
140048b47:     	leaq	0x58(%rsp), %rdx
140048b4c:     	callq	*0x20(%rax)
140048b4f:     	movl	$0x678, %r8d            # imm = 0x678
140048b55:     	movq	%rdi, %rcx
140048b58:     	xorl	%edx, %edx
140048b5a:     	callq	0x1400e8840 <.text+0xe7840>
140048b5f:     	cmpq	$0x0, 0x900(%rbp)
140048b67:     	je	0x140048b85 <.text+0x47b85>
140048b69:     	leaq	0x900(%rbp), %rcx
140048b70:     	leaq	0xc0812(%rip), %r8      # 0x140109389
140048b77:     	movl	$0x6, %r9d
140048b7d:     	movq	%rbp, %rdx
140048b80:     	callq	0x140094eb0 <.text+0x93eb0>
140048b85:     	testq	%r14, %r14
140048b88:     	je	0x140048da8 <.text+0x47da8>
140048b8e:     	cmpl	$0x1, %r14d
140048b92:     	jne	0x140049047 <.text+0x48047>
140048b98:     	movq	0xc8(%r13), %rax
140048b9f:     	andb	$-0x3, 0x5d(%rax)
140048ba3:     	movq	0xc0(%r13), %r8
140048baa:     	movq	0xc8(%r13), %r9
140048bb1:     	movq	0x278(%rsp), %rsi
140048bb9:     	movb	%sil, 0x28(%rsp)
140048bbe:     	movq	%rbp, 0x20(%rsp)
140048bc3:     	leaq	0x58(%rsp), %rdi
140048bc8:     	movq	%rdi, %rcx
140048bcb:     	movq	%rbx, %rdx
140048bce:     	callq	0x14008bda0 <.text+0x8ada0>
140048bd3:     	movl	0x58(%rsp), %eax
140048bd7:     	cmpl	$-0x1, %eax
140048bda:     	jne	0x140048e5b <.text+0x47e5b>
140048be0:     	movq	%rsi, %r8
140048be3:     	movq	%r13, 0x50(%rsp)
140048be8:     	movq	$0x2, 0x158(%rsp)
140048bf4:     	movq	0x1d8(%rsp), %rcx
140048bfc:     	movzbl	0x8b(%rcx), %r13d
140048c04:     	cmpb	$0x2, %r13b
140048c08:     	je	0x140048c2d <.text+0x47c2d>
140048c0a:     	movl	0x8c(%rcx), %r14d
140048c11:     	movl	0x87(%rcx), %eax
140048c17:     	movl	%eax, 0x237(%rsp)
140048c1e:     	movq	0x80(%rcx), %rax
140048c25:     	movq	%rax, 0x230(%rsp)
140048c2d:     	movl	%r12d, %eax
140048c30:     	subb	$0x2, %al
140048c32:     	movzbl	%al, %eax
140048c35:     	movl	$0x8, %ecx
140048c3a:     	cmovael	%eax, %ecx
140048c3d:     	movzbl	%cl, %eax
140048c40:     	leaq	0xdafd5(%rip), %rcx     # 0x140123c1c
140048c47:     	movslq	(%rcx,%rax,4), %rax
140048c4b:     	addq	%rcx, %rax
140048c4e:     	jmpq	*%rax
140048c50:     	movl	0x237(%rsp), %eax
140048c57:     	movl	%eax, 0x247(%rsp)
140048c5e:     	movq	0x230(%rsp), %rax
140048c66:     	movq	%rax, 0x240(%rsp)
140048c6e:     	movb	%r13b, 0x24b(%rsp)
140048c76:     	movl	%r14d, 0x24c(%rsp)
140048c7e:     	movq	0x50(%rsp), %r13
140048c83:     	movq	0xc0(%r13), %rdx
140048c8a:     	movq	0xc8(%r13), %r8
140048c91:     	leaq	0x240(%rsp), %rax
140048c99:     	movq	%rax, 0x20(%rsp)
140048c9e:     	leaq	0x58(%rsp), %rcx
140048ca3:     	movq	%rbp, %r9
140048ca6:     	callq	0x140056010 <.text+0x55010>
140048cab:     	cmpb	$0x2, 0xc1(%rsp)
140048cb3:     	je	0x14004b92b <.text+0x4a92b>
140048cb9:     	movq	%rbp, 0x228(%rsp)
140048cc1:     	movq	0x58(%rsp), %r9
140048cc6:     	movq	0x70(%rsp), %rsi
140048ccb:     	movzbl	0xc0(%rsp), %edi
140048cd3:     	movq	0xc8(%r13), %r14
140048cda:     	movl	0x5f8(%r14), %ebp
140048ce1:     	movl	(%r13), %r8d
140048ce5:     	movl	%ebp, %eax
140048ce7:     	movl	%r8d, %ecx
140048cea:     	movq	%rbx, %r15
140048ced:     	cpuid
140048cef:     	xchgq	%rbx, %r15
140048cf2:     	cmpl	$0x1, %ebp
140048cf5:     	movl	%r12d, 0x1e4(%rsp)
140048cfd:     	jne	0x14004cbb1 <.text+0x4bbb1>
140048d03:     	movl	%ecx, %r8d
140048d06:     	andl	$0xf7ffffff, %r8d       # imm = 0xF7FFFFFF
140048d0d:     	movl	0x548(%r14), %r10d
140048d14:     	shrl	$0x12, %r10d
140048d18:     	shrl	$0x1a, %ecx
140048d1b:     	andl	%r10d, %ecx
140048d1e:     	andl	$0x1, %ecx
140048d21:     	shll	$0x1b, %ecx
140048d24:     	orl	%r8d, %ecx
140048d27:     	movzbl	0xeefca(%rip), %r8d     # 0x140137cf9
140048d2f:     	movl	%ecx, %r12d
140048d32:     	andl	$0xffdfffff, %r12d      # imm = 0xFFDFFFFF
140048d39:     	testb	$0x1, 0xeefba(%rip)     # 0x140137cfa
140048d40:     	cmovnel	%ecx, %r12d
140048d44:     	cmpb	$0x2, %r8b
140048d48:     	cmovnel	%ecx, %r12d
140048d4c:     	andl	$0xfffffdff, %edx       # imm = 0xFFFFFDFF
140048d52:     	movzbl	0xeefbe(%rip), %r8d     # 0x140137d18
140048d5a:     	movb	$0xa, %cl
140048d5c:     	cmpb	$0x2, %r8b
140048d60:     	jne	0x14004cd1f <.text+0x4bd1f>
140048d66:     	movq	0xeefa3(%rip), %r8      # 0x140137d10
140048d6d:     	movq	%gs:0x0, %rcx
140048d76:     	movq	0x8(%rcx), %r10
140048d7a:     	movb	$0xd, %cl
140048d7c:     	cmpq	0x8(%r8), %r10
140048d80:     	jae	0x14004cd1f <.text+0x4bd1f>
140048d86:     	movq	(%r8), %rcx
140048d89:     	imulq	$0x1c0, %r10, %r8       # imm = 0x1C0
140048d90:     	movq	0x98(%rcx,%r8), %rcx
140048d98:     	shrl	$0x2, %ecx
140048d9b:     	andl	$0x200, %ecx            # imm = 0x200
140048da1:     	orl	%ecx, %edx
140048da3:     	jmp	0x14004d343 <.text+0x4c343>
140048da8:     	movq	0xc8(%r13), %rax
140048daf:     	movq	0x70(%rax), %rcx
140048db3:     	movq	0x78(%rax), %rdx
140048db7:     	movq	0x80(%rax), %r8
140048dbe:     	movq	0x88(%rax), %r9
140048dc5:     	movq	0xc8(%rax), %r10
140048dcc:     	movzbl	0xd0(%rax), %r11d
140048dd4:     	movq	0xd8(%rax), %rsi
140048ddb:     	movq	%rsi, 0x170(%rsp)
140048de3:     	movq	0xd1(%rax), %rax
140048dea:     	movq	%rax, 0x169(%rsp)
140048df2:     	movq	%rcx, 0x178(%rsp)
140048dfa:     	movq	%rdx, 0x180(%rsp)
140048e02:     	movq	%r8, 0x188(%rsp)
140048e0a:     	movq	%r9, 0x190(%rsp)
140048e12:     	movq	%r10, 0x198(%rsp)
140048e1a:     	movb	%r11b, 0x168(%rsp)
140048e22:     	leaq	0x168(%rsp), %rax
140048e2a:     	movq	%rax, 0x28(%rsp)
140048e2f:     	movq	0x278(%rsp), %rax
140048e37:     	movb	%al, 0x20(%rsp)
140048e3b:     	leaq	0x58(%rsp), %rcx
140048e40:     	movq	%rbx, %rdx
140048e43:     	movq	%r13, %r8
140048e46:     	movq	%rbp, %r9
140048e49:     	callq	0x140085d40 <.text+0x84d40>
140048e4e:     	movl	0x58(%rsp), %eax
140048e52:     	cmpl	$-0x1, %eax
140048e55:     	je	0x14004cb8d <.text+0x4bb8d>
140048e5b:     	movl	0x5c(%rsp), %ecx
140048e5f:     	movl	%ecx, %r9d
140048e62:     	shrl	$0x8, %r9d
140048e66:     	movzwl	0x60(%rsp), %edx
140048e6b:     	movzwl	0x62(%rsp), %r8d
140048e71:     	movq	0x64(%rsp), %r10
140048e76:     	movq	%r10, 0x280(%rsp)
140048e7e:     	movl	0x6c(%rsp), %r10d
140048e83:     	movl	%r10d, 0x288(%rsp)
140048e8b:     	movq	0x70(%rsp), %r10
140048e90:     	movq	%r10, 0x290(%rsp)
140048e98:     	movq	0x78(%rsp), %r10
140048e9d:     	movq	%r10, 0x298(%rsp)
140048ea5:     	movq	0x80(%rsp), %r10
140048ead:     	movq	%r10, 0x2a0(%rsp)
140048eb5:     	movq	0x88(%rsp), %r10
140048ebd:     	movq	%r10, 0x2a8(%rsp)
140048ec5:     	movq	0x90(%rsp), %r10
140048ecd:     	movq	%r10, 0x2b0(%rsp)
140048ed5:     	movl	%eax, 0x168(%rsp)
140048edc:     	shll	$0x8, %r9d
140048ee0:     	movzbl	%cl, %eax
140048ee3:     	orl	%r9d, %eax
140048ee6:     	movl	%eax, 0x16c(%rsp)
140048eed:     	movw	%dx, 0x170(%rsp)
140048ef5:     	movw	%r8w, 0x172(%rsp)
140048efe:     	movq	0x280(%rsp), %rax
140048f06:     	movq	%rax, 0x174(%rsp)
140048f0e:     	movl	0x288(%rsp), %eax
140048f15:     	movl	%eax, 0x17c(%rsp)
140048f1c:     	movq	0x290(%rsp), %rax
140048f24:     	movq	0x298(%rsp), %rcx
140048f2c:     	movq	%rax, 0x180(%rsp)
140048f34:     	movq	%rcx, 0x188(%rsp)
140048f3c:     	movq	0x2a0(%rsp), %rax
140048f44:     	movq	%rax, 0x190(%rsp)
140048f4c:     	movq	0x2a8(%rsp), %rax
140048f54:     	movq	%rax, 0x198(%rsp)
140048f5c:     	movq	0x2b0(%rsp), %rax
140048f64:     	movq	%rax, 0x1a0(%rsp)
140048f6c:     	movq	0xeed7d(%rip), %rax     # 0x140137cf0
140048f73:     	testq	%rax, %rax
140048f76:     	je	0x14004ca09 <.text+0x4ba09>
140048f7c:     	leaq	0x310(%rsp), %rax
140048f84:     	movq	%rax, 0xf0(%rsp)
140048f8c:     	leaq	0x7c58d(%rip), %rax     # 0x1400c5520 <.text+0xc4520>
140048f93:     	movq	%rax, 0xf8(%rsp)
140048f9b:     	leaq	0x168(%rsp), %rax
140048fa3:     	movq	%rax, 0x100(%rsp)
140048fab:     	leaq	0x4651e(%rip), %rax     # 0x14008f4d0 <.text+0x8e4d0>
140048fb2:     	movq	%rax, 0x108(%rsp)
140048fba:     	movq	$0x1, 0x88(%rsp)
140048fc6:     	leaq	0xc0378(%rip), %rax     # 0x140109345
140048fcd:     	movq	%rax, 0x90(%rsp)
140048fd5:     	movq	$0xc, 0x98(%rsp)
140048fe1:     	leaq	0xc0369(%rip), %rcx     # 0x140109351
140048fe8:     	movq	%rcx, 0xa8(%rsp)
140048ff0:     	leaq	0xf0(%rsp), %rcx
140048ff8:     	movq	%rcx, 0xb0(%rsp)
140049000:     	movq	$0x0, 0x58(%rsp)
140049009:     	movq	%rax, 0x60(%rsp)
14004900e:     	movq	$0xc, 0x68(%rsp)
140049017:     	movq	$0x0, 0x70(%rsp)
140049020:     	leaq	0xc0304(%rip), %rax     # 0x14010932b
140049027:     	movq	%rax, 0x78(%rsp)
14004902c:     	movq	$0x19, 0x80(%rsp)
140049038:     	movabsq	$0x4f00000001, %rax     # imm = 0x4F00000001
140049042:     	jmp	0x14004c9d0 <.text+0x4b9d0>
140049047:     	movq	0xeeca2(%rip), %rax     # 0x140137cf0
14004904e:     	testq	%rax, %rax
140049051:     	je	0x14004ca09 <.text+0x4ba09>
140049057:     	leaq	0x2f0(%rsp), %rax
14004905f:     	movq	%rax, 0x168(%rsp)
140049067:     	leaq	0x7c4b2(%rip), %rax     # 0x1400c5520 <.text+0xc4520>
14004906e:     	movq	%rax, 0x170(%rsp)
140049076:     	leaq	0x2f8(%rsp), %rax
14004907e:     	movq	%rax, 0x178(%rsp)
140049086:     	leaq	0x14e33(%rip), %rax     # 0x14005dec0 <.text+0x5cec0>
14004908d:     	movq	%rax, 0x180(%rsp)
140049095:     	movq	$0x1, 0x88(%rsp)
1400490a1:     	leaq	0xc029d(%rip), %rax     # 0x140109345
1400490a8:     	movq	%rax, 0x90(%rsp)
1400490b0:     	movq	$0xc, 0x98(%rsp)
1400490bc:     	leaq	0xc02cc(%rip), %rcx     # 0x14010938f
1400490c3:     	movq	%rcx, 0xa8(%rsp)
1400490cb:     	leaq	0x168(%rsp), %rcx
1400490d3:     	movq	%rcx, 0xb0(%rsp)
1400490db:     	movq	$0x0, 0x58(%rsp)
1400490e4:     	movq	%rax, 0x60(%rsp)
1400490e9:     	movq	$0xc, 0x68(%rsp)
1400490f2:     	movq	$0x0, 0x70(%rsp)
1400490fb:     	leaq	0xc0229(%rip), %rax     # 0x14010932b
140049102:     	movq	%rax, 0x78(%rsp)
140049107:     	movq	$0x19, 0x80(%rsp)
140049113:     	movabsq	$0x7200000001, %rax     # imm = 0x7200000001
14004911d:     	jmp	0x14004c9d0 <.text+0x4b9d0>
140049122:     	leaq	(%r15,%r15,2), %rax
140049126:     	shll	$0x7, %eax
140049129:     	cmpb	$0x0, 0x156(%rbx,%rax)
140049131:     	jne	0x14004ca3f <.text+0x4ba3f>
140049137:     	addq	%rbx, %rax
14004913a:     	movq	%r14, %r11
14004913d:     	movq	0xc8(%r14), %rcx
140049144:     	cmpb	$0x2, 0x14c(%rax)
14004914b:     	movq	0x60(%rcx), %rdx
14004914f:     	jne	0x140049192 <.text+0x48192>
140049151:     	movl	%edx, %r8d
140049154:     	andl	$0xf0000, %r8d          # imm = 0xF0000
14004915b:     	movl	%edx, %r9d
14004915e:     	shrl	$0x8, %r9d
140049162:     	andl	$0x1, %r9d
140049166:     	movq	%rdx, %r10
140049169:     	shrq	$0x8, %r10
14004916d:     	andl	$0xff000000, %r10d      # imm = 0xFF000000
140049174:     	orl	%r8d, %r10d
140049177:     	movl	%edx, %r8d
14004917a:     	shrl	$0xc, %r8d
14004917e:     	andl	$0x100, %r8d            # imm = 0x100
140049185:     	orl	%r10d, %r8d
140049188:     	orl	%r9d, %r8d
14004918b:     	movl	%r8d, 0x14c(%rax)
140049192:     	movb	$0x1, 0x156(%rax)
140049199:     	movabsq	$-0xff001f0101, %rax    # imm = 0xFFFFFF00FFE0FEFF
1400491a3:     	andq	%rax, %rdx
1400491a6:     	orq	$0x100100, %rdx         # imm = 0x100100
1400491ad:     	movq	%rdx, 0x60(%rcx)
1400491b1:     	orb	$0x10, 0xc(%rcx)
1400491b5:     	andl	$0x1ff6, 0x110(%r11)    # imm = 0x1FF6
1400491c0:     	jmp	0x14004ca3f <.text+0x4ba3f>
1400491c5:     	leaq	(%r15,%r15,2), %rcx
1400491c9:     	shll	$0x7, %ecx
1400491cc:     	cmpb	$0x1, 0x156(%rbx,%rcx)
1400491d4:     	jne	0x14004ca3f <.text+0x4ba3f>
1400491da:     	addq	%rbx, %rcx
1400491dd:     	movb	$0x0, 0x156(%rcx)
1400491e4:     	movl	0xc(%rcx), %eax
1400491e7:     	movl	0xc(%r12), %edx
1400491ec:     	andl	$-0x11, %edx
1400491ef:     	andl	$0x10, %eax
1400491f2:     	orl	%edx, %eax
1400491f4:     	movl	%eax, 0xc(%r12)
1400491f9:     	movzbl	0x14c(%rcx), %edx
140049200:     	cmpb	$0x2, %dl
140049203:     	je	0x140049438 <.text+0x48438>
140049209:     	cmpb	$0x2, 0x153(%rcx)
140049210:     	jne	0x140049438 <.text+0x48438>
140049216:     	movzwl	0x14d(%rcx), %r8d
14004921e:     	movzbl	0x14f(%rcx), %eax
140049225:     	shll	$0x10, %eax
140049228:     	orl	%r8d, %eax
14004922b:     	movb	$0x2, 0x14c(%rcx)
140049232:     	testl	$0xf000, %eax           # imm = 0xF000
140049237:     	jne	0x14004e99b <.text+0x4d99b>
14004923d:     	andl	$0xffffff, %eax         # imm = 0xFFFFFF
140049242:     	movzbl	%dl, %ecx
140049245:     	andl	$0x1, %ecx
140049248:     	shll	$0x8, %ecx
14004924b:     	movabsq	$-0xff001f0101, %rdx    # imm = 0xFFFFFF00FFE0FEFF
140049255:     	andq	0x60(%r12), %rdx
14004925a:     	orq	%rcx, %rdx
14004925d:     	movl	%eax, %ecx
14004925f:     	shrl	$0x10, %ecx
140049262:     	movl	%eax, %r8d
140049265:     	shll	$0x8, %r8d
140049269:     	andl	$0xf0000, %r8d          # imm = 0xF0000
140049270:     	orq	%rdx, %r8
140049273:     	andl	$0x1, %eax
140049276:     	shll	$0x14, %eax
140049279:     	orq	%r8, %rax
14004927c:     	shlq	$0x20, %rcx
140049280:     	orq	%rax, %rcx
140049283:     	jmp	0x140049444 <.text+0x48444>
140049288:     	movzbl	0x291(%rsp), %ecx
140049290:     	leaq	(%r15,%r15,2), %rdx
140049294:     	shll	$0x7, %edx
140049297:     	leaq	(%rbx,%rdx), %rax
14004929b:     	cmpb	$0x1, 0x156(%rbx,%rdx)
1400492a3:     	jne	0x140049475 <.text+0x48475>
1400492a9:     	movb	$0x0, 0x156(%rax)
1400492b0:     	movl	0xc(%rax), %edx
1400492b3:     	movl	0xc(%r12), %r8d
1400492b8:     	andl	$-0x11, %r8d
1400492bc:     	andl	$0x10, %edx
1400492bf:     	orl	%r8d, %edx
1400492c2:     	movl	%edx, 0xc(%r12)
1400492c7:     	movzbl	0x14c(%rax), %r8d
1400492cf:     	cmpb	$0x2, %r8b
1400492d3:     	je	0x140049459 <.text+0x48459>
1400492d9:     	cmpb	$0x2, 0x153(%rax)
1400492e0:     	jne	0x140049459 <.text+0x48459>
1400492e6:     	movzwl	0x14d(%rax), %r9d
1400492ee:     	movzbl	0x14f(%rax), %edx
1400492f5:     	shll	$0x10, %edx
1400492f8:     	orl	%r9d, %edx
1400492fb:     	movb	$0x2, 0x14c(%rax)
140049302:     	testl	$0xf000, %edx           # imm = 0xF000
140049308:     	jne	0x14004e99b <.text+0x4d99b>
14004930e:     	andl	$0xffffff, %edx         # imm = 0xFFFFFF
140049314:     	movzbl	%r8b, %r8d
140049318:     	andl	$0x1, %r8d
14004931c:     	shll	$0x8, %r8d
140049320:     	movabsq	$-0xff001f0101, %r9     # imm = 0xFFFFFF00FFE0FEFF
14004932a:     	andq	0x60(%r12), %r9
14004932f:     	orq	%r8, %r9
140049332:     	movl	%edx, %r8d
140049335:     	shrl	$0x10, %r8d
140049339:     	movl	%edx, %r10d
14004933c:     	shll	$0x8, %r10d
140049340:     	andl	$0xf0000, %r10d         # imm = 0xF0000
140049347:     	orq	%r9, %r10
14004934a:     	andl	$0x1, %edx
14004934d:     	shll	$0x14, %edx
140049350:     	orq	%r10, %rdx
140049353:     	shlq	$0x20, %r8
140049357:     	orq	%rdx, %r8
14004935a:     	jmp	0x140049465 <.text+0x48465>
14004935f:     	leaq	(%r15,%r15,2), %rcx
140049363:     	shll	$0x7, %ecx
140049366:     	testb	$0x4, 0x150(%rbx,%rcx)
14004936e:     	jne	0x140049560 <.text+0x48560>
140049374:     	testb	$0x2, 0x13d8(%rbx)
14004937b:     	je	0x140049ecd <.text+0x48ecd>
140049381:     	movzbl	0xee990(%rip), %eax     # 0x140137d18
140049388:     	movl	$0x6, %r10d
14004938e:     	cmpb	$0x2, %al
140049390:     	jne	0x14004bfaf <.text+0x4afaf>
140049396:     	movq	0xee973(%rip), %rax     # 0x140137d10
14004939d:     	movq	%gs:0x0, %rcx
1400493a6:     	movq	0x8(%rcx), %rcx
1400493aa:     	cmpq	0x8(%rax), %rcx
1400493ae:     	jae	0x14004c7c3 <.text+0x4b7c3>
1400493b4:     	movq	(%rax), %rax
1400493b7:     	imulq	$0x1c0, %rcx, %rdx      # imm = 0x1C0
1400493be:     	leaq	(%rax,%rdx), %rcx
1400493c2:     	movl	0x100(%rax,%rdx), %eax
1400493c9:     	xorl	%edx, %edx
1400493cb:     	movl	%eax, %r8d
1400493ce:     	andl	$0x7f, %r8d
1400493d2:     	cmpl	$0x1, %r8d
1400493d6:     	jne	0x140049426 <.text+0x48426>
1400493d8:     	lock
1400493d9:     	cmpxchgl	%edx, 0x100(%rcx)
1400493e0:     	jne	0x1400493cb <.text+0x483cb>
1400493e2:     	movabsq	$0x180000b1e, %rax      # imm = 0x180000B1E
1400493ec:     	movq	%rax, 0x30(%rsp)
1400493f1:     	movb	%r15b, 0x28(%rsp)
1400493f6:     	movq	%rbp, 0x20(%rsp)
1400493fb:     	movq	$0x0, 0x38(%rsp)
140049404:     	leaq	0x58(%rsp), %rcx
140049409:     	movq	%rbx, %rdx
14004940c:     	movq	%r13, %r8
14004940f:     	movq	%rdi, %r9
140049412:     	callq	0x14008b900 <.text+0x8a900>
140049417:     	movl	0x58(%rsp), %r10d
14004941c:     	cmpl	$-0x1, %r10d
140049420:     	jne	0x140049658 <.text+0x48658>
140049426:     	cmpb	$-0x1, 0x140f(%rbx)
14004942d:     	jne	0x140047bb1 <.text+0x46bb1>
140049433:     	jmp	0x1400496f9 <.text+0x486f9>
140049438:     	movq	$-0x101, %rcx           # imm = 0xFEFF
14004943f:     	andq	0x60(%r12), %rcx
140049444:     	movq	%rcx, 0x60(%r12)
140049449:     	andl	$0x1ff6, 0x110(%r14)    # imm = 0x1FF6
140049454:     	jmp	0x14004ca3f <.text+0x4ba3f>
140049459:     	movq	$-0x101, %r8            # imm = 0xFEFF
140049460:     	andq	0x60(%r12), %r8
140049465:     	movq	%r8, 0x60(%r12)
14004946a:     	andl	$0x1ff6, 0x110(%r14)    # imm = 0x1FF6
140049475:     	testb	%cl, %cl
140049477:     	je	0x1400494f2 <.text+0x484f2>
140049479:     	movq	0xc8(%r14), %r12
140049480:     	testb	$-0x80, 0x63(%r13)
140049485:     	jne	0x14004a916 <.text+0x49916>
14004948b:     	movzbl	0xee886(%rip), %eax     # 0x140137d18
140049492:     	cmpb	$0x2, %al
140049494:     	jne	0x14004b333 <.text+0x4a333>
14004949a:     	movq	0xee86f(%rip), %rax     # 0x140137d10
1400494a1:     	movq	%gs:0x0, %rcx
1400494aa:     	movq	0x8(%rcx), %rcx
1400494ae:     	cmpq	0x8(%rax), %rcx
1400494b2:     	jae	0x14004bfb6 <.text+0x4afb6>
1400494b8:     	imulq	$0x1c0, %rcx, %rcx      # imm = 0x1C0
1400494bf:     	addq	(%rax), %rcx
1400494c2:     	callq	0x1400e13f0 <.text+0xe03f0>
1400494c7:     	testb	$0x1, %al
1400494c9:     	je	0x14004ca3f <.text+0x4ba3f>
1400494cf:     	shrl	$0x8, %eax
1400494d2:     	leaq	0x58(%rsp), %rcx
1400494d7:     	movl	%eax, %ebp
1400494d9:     	movl	%eax, %edx
1400494db:     	callq	0x1400e1af0 <.text+0xe0af0>
1400494e0:     	movzbl	0x58(%rsp), %eax
1400494e5:     	cmpb	$-0x1, %al
1400494e7:     	jne	0x14004a92d <.text+0x4992d>
1400494ed:     	jmp	0x14004ca25 <.text+0x4ba25>
1400494f2:     	movzbl	0x2b13(%rbx), %ecx
1400494f9:     	testb	%cl, %cl
1400494fb:     	je	0x14004ca3f <.text+0x4ba3f>
140049501:     	cmpb	$0x1, 0x2b12(%rbx)
140049508:     	jne	0x14004b2d0 <.text+0x4a2d0>
14004950e:     	movzbl	0x2b10(%rbx), %edx
140049515:     	jmp	0x14004b2d7 <.text+0x4a2d7>
14004951a:     	leal	0x40000000(%rdi), %r8d
140049521:     	movl	%edi, %r10d
140049524:     	andl	$0xffffe000, %r10d      # imm = 0xFFFFE000
14004952b:     	cmpl	$0xc0000000, %r10d      # imm = 0xC0000000
140049532:     	jne	0x14004b109 <.text+0x4a109>
140049538:     	leaq	0xd5059(%rip), %r10     # 0x14011e598
14004953f:     	jmp	0x14004b122 <.text+0x4a122>
140049544:     	cmpq	$0x8, %r15
140049548:     	je	0x14004bdea <.text+0x4adea>
14004954e:     	cmpq	$0x18, %r15
140049552:     	jne	0x140047eed <.text+0x46eed>
140049558:     	movb	$0x1, %r12b
14004955b:     	jmp	0x140047eeb <.text+0x46eeb>
140049560:     	addq	%rbx, %rcx
140049563:     	movq	0xe0(%rcx), %rdx
14004956a:     	movq	0xf0(%rcx), %rax
140049571:     	movq	$0x2, 0xe0(%rcx)
14004957c:     	cmpq	$0x2, %rdx
140049580:     	jne	0x14004959b <.text+0x4859b>
140049582:     	movq	0xc8(%r13), %rcx
140049589:     	movq	0xa8(%rcx), %rax
140049590:     	movq	$0x0, 0xa8(%rcx)
14004959b:     	movq	$0x0, 0x170(%rsp)
1400495a7:     	movq	$0x0, 0x169(%rsp)
1400495b3:     	movq	$0x63, 0x178(%rsp)
1400495bf:     	movq	$0x0, 0x180(%rsp)
1400495cb:     	movq	$0x0, 0x188(%rsp)
1400495d7:     	movq	%rax, 0x190(%rsp)
1400495df:     	movq	$0x0, 0x198(%rsp)
1400495eb:     	movb	$0x0, 0x168(%rsp)
1400495f3:     	movq	0xcb0(%rbx), %rax
1400495fa:     	incq	%rax
1400495fd:     	movq	$-0x1, %rcx
140049604:     	cmoveq	%rcx, %rax
140049608:     	movq	%rax, 0xcb0(%rbx)
14004960f:     	movq	0x1328(%rbx), %rax
140049616:     	incq	%rax
140049619:     	cmoveq	%rcx, %rax
14004961d:     	movq	%rax, 0x1328(%rbx)
140049624:     	leaq	0x168(%rsp), %rax
14004962c:     	movq	%rax, 0x28(%rsp)
140049631:     	movb	%r15b, 0x20(%rsp)
140049636:     	leaq	0x58(%rsp), %rcx
14004963b:     	movq	%rbx, %rdx
14004963e:     	movq	%r13, %r8
140049641:     	movq	%rdi, %r9
140049644:     	callq	0x140085d40 <.text+0x84d40>
140049649:     	movl	0x58(%rsp), %r10d
14004964e:     	cmpl	$-0x1, %r10d
140049652:     	je	0x1400496f9 <.text+0x486f9>
140049658:     	movzbl	0x5c(%rsp), %r11d
14004965e:     	movzwl	0x5d(%rsp), %eax
140049663:     	movw	%ax, 0x2b8(%rsp)
14004966b:     	movzbl	0x5f(%rsp), %eax
140049670:     	movb	%al, 0x2ba(%rsp)
140049677:     	movzbl	0x60(%rsp), %eax
14004967c:     	movzbl	0x61(%rsp), %edx
140049681:     	movzbl	0x62(%rsp), %ecx
140049686:     	movzbl	0x63(%rsp), %r8d
14004968c:     	movzbl	0x64(%rsp), %r9d
140049692:     	movq	0x65(%rsp), %rsi
140049697:     	movq	%rsi, 0x1e8(%rsp)
14004969f:     	movq	0x6d(%rsp), %rsi
1400496a4:     	movq	%rsi, 0x1f0(%rsp)
1400496ac:     	movq	0x75(%rsp), %rsi
1400496b1:     	movq	%rsi, 0x1f8(%rsp)
1400496b9:     	movq	0x7d(%rsp), %rsi
1400496be:     	movq	%rsi, 0x200(%rsp)
1400496c6:     	movq	0x85(%rsp), %rsi
1400496ce:     	movq	%rsi, 0x208(%rsp)
1400496d6:     	movq	0x8d(%rsp), %rsi
1400496de:     	movq	%rsi, 0x210(%rsp)
1400496e6:     	movl	0x94(%rsp), %esi
1400496ed:     	movl	%esi, 0x217(%rsp)
1400496f4:     	jmp	0x14004c7c5 <.text+0x4b7c5>
1400496f9:     	movq	0x2a88(%rbx), %rdi
140049700:     	movzbl	0xee601(%rip), %eax     # 0x140137d08
140049707:     	cmpb	$0x2, %al
140049709:     	jne	0x1400499e6 <.text+0x489e6>
14004970f:     	movzbl	0xee602(%rip), %eax     # 0x140137d18
140049716:     	movb	$0xa, %sil
140049719:     	cmpb	$0x2, %al
14004971b:     	jne	0x14004987a <.text+0x4887a>
140049721:     	movq	0xee5e8(%rip), %rax     # 0x140137d10
140049728:     	movq	%gs:0x0, %rcx
140049731:     	movq	0x8(%rcx), %rcx
140049735:     	movb	$0xd, %sil
140049738:     	cmpq	0x8(%rax), %rcx
14004973c:     	jae	0x14004987a <.text+0x4887a>
140049742:     	movq	(%rax), %r11
140049745:     	imulq	$0x1c0, %rcx, %r9       # imm = 0x1C0
14004974c:     	leaq	(%r11,%r9), %r12
140049750:     	movq	0x90(%r11,%r9), %r8
140049758:     	movq	%r13, 0x50(%rsp)
14004975d:     	movq	0xc0(%r13), %rax
140049764:     	movq	0x60(%rax), %r14
140049768:     	movq	%r14, %rsi
14004976b:     	shrq	$0x1e, %rsi
14004976f:     	movl	%esi, %ebp
140049771:     	andb	$0x1, %bpl
140049775:     	testl	%r14d, %r14d
140049778:     	movzbl	%bpl, %eax
14004977c:     	movl	$0x2, %r13d
140049782:     	cmovsl	%eax, %r13d
140049786:     	movq	0xee573(%rip), %rax     # 0x140137d00
14004978d:     	movzbl	0x82(%rax), %r10d
140049795:     	movq	0x98(%r11,%r9), %rdx
14004979d:     	movzbl	0xee555(%rip), %eax     # 0x140137cf9
1400497a4:     	cmpb	$0x2, %al
1400497a6:     	setne	%al
1400497a9:     	movzbl	0xee54a(%rip), %ecx     # 0x140137cfa
1400497b0:     	movzbl	0x19b(%r11,%r9), %r9d
1400497b9:     	movb	$0x2, %r15b
1400497bc:     	orb	%r10b, %r9b
1400497bf:     	je	0x14004a854 <.text+0x49854>
1400497c5:     	movq	0xee534(%rip), %rcx     # 0x140137d00
1400497cc:     	movq	0x98(%r12), %rax
1400497d4:     	cmpb	$0x2, %r15b
1400497d8:     	sete	%dl
1400497db:     	andl	$0xc00, %eax            # imm = 0xC00
1400497e0:     	cmpl	$0x800, %eax            # imm = 0x800
1400497e5:     	sete	%r9b
1400497e9:     	andb	%dl, %r9b
1400497ec:     	movq	%rdi, %rdx
1400497ef:     	movq	%r8, 0x1d8(%rsp)
1400497f7:     	callq	0x14004eac0 <.text+0x4dac0>
1400497fc:     	movzbl	%r13b, %edx
140049800:     	movzbl	%r15b, %ecx
140049804:     	testb	%al, %al
140049806:     	cmovnel	%edx, %ecx
140049809:     	movq	0xee4f0(%rip), %rax     # 0x140137d00
140049810:     	movq	0x90(%r12), %rdx
140049818:     	cmpq	0x68(%rax), %rdx
14004981c:     	jae	0x14004a49b <.text+0x4949b>
140049822:     	movq	0x60(%rax), %rax
140049826:     	movq	(%rax,%rdx,8), %rax
14004982a:     	movq	0xb8(%r12), %r9
140049832:     	movq	0xee4c7(%rip), %rdx     # 0x140137d00
140049839:     	testl	%r14d, %r14d
14004983c:     	movq	0x50(%rsp), %r13
140049841:     	js	0x14004a8a0 <.text+0x498a0>
140049847:     	cmpb	$0x2, %cl
14004984a:     	jne	0x14004b242 <.text+0x4a242>
140049850:     	movq	%r13, %rcx
140049853:     	movq	%r12, %rdx
140049856:     	callq	0x1400dd510 <.text+0xdc510>
14004985b:     	movb	$-0x1, 0x168(%rsp)
140049863:     	movb	$-0x1, %sil
140049866:     	leaq	0x2ae8(%rbx), %rbp
14004986d:     	movq	0x1d8(%rsp), %r8
140049875:     	jmp	0x14004a5f9 <.text+0x495f9>
14004987a:     	movb	%sil, 0x168(%rsp)
140049882:     	movl	0x240(%rsp), %eax
140049889:     	movl	0x243(%rsp), %ecx
140049890:     	movl	%eax, 0x169(%rsp)
140049897:     	movl	%ecx, 0x16c(%rsp)
14004989e:     	movq	%r14, 0x170(%rsp)
1400498a6:     	movq	0xf0(%rsp), %rax
1400498ae:     	movq	0xf8(%rsp), %rcx
1400498b6:     	movq	%rax, 0x178(%rsp)
1400498be:     	movq	%rcx, 0x180(%rsp)
1400498c6:     	movq	0x100(%rsp), %rax
1400498ce:     	movq	%rax, 0x188(%rsp)
1400498d6:     	movq	0x108(%rsp), %rax
1400498de:     	movq	%rax, 0x190(%rsp)
1400498e6:     	movq	0x110(%rsp), %rax
1400498ee:     	movq	%rax, 0x198(%rsp)
1400498f6:     	movq	0xee3f3(%rip), %rax     # 0x140137cf0
1400498fd:     	testq	%rax, %rax
140049900:     	je	0x1400499e6 <.text+0x489e6>
140049906:     	leaq	0x168(%rsp), %rax
14004990e:     	movq	%rax, 0x1e8(%rsp)
140049916:     	leaq	0x7e363(%rip), %rax     # 0x1400c7c80 <.text+0xc6c80>
14004991d:     	movq	%rax, 0x1f0(%rsp)
140049925:     	movq	$0x1, 0x88(%rsp)
140049931:     	leaq	0xbe574(%rip), %rax     # 0x140107eac
140049938:     	movq	%rax, 0x90(%rsp)
140049940:     	movq	$0x5, 0x98(%rsp)
14004994c:     	leaq	0xbec1e(%rip), %rcx     # 0x140108571
140049953:     	movq	%rcx, 0xa8(%rsp)
14004995b:     	leaq	0x1e8(%rsp), %rcx
140049963:     	movq	%rcx, 0xb0(%rsp)
14004996b:     	movq	$0x0, 0x58(%rsp)
140049974:     	movq	%rax, 0x60(%rsp)
140049979:     	movq	$0x5, 0x68(%rsp)
140049982:     	movq	$0x0, 0x70(%rsp)
14004998b:     	leaq	0xbe502(%rip), %rax     # 0x140107e94
140049992:     	movq	%rax, 0x78(%rsp)
140049997:     	movq	$0x17, 0x80(%rsp)
1400499a3:     	movabsq	$0x25100000001, %rax    # imm = 0x25100000001
1400499ad:     	movq	%rax, 0xa0(%rsp)
1400499b5:     	movq	0xee104(%rip), %rax     # 0x140137ac0
1400499bc:     	cmpq	$0x2, %rax
1400499c0:     	leaq	0xccb79(%rip), %rax     # 0x140116540
1400499c7:     	cmoveq	0xe7679(%rip), %rax     # 0x140131048
1400499cf:     	leaq	0xccb9a(%rip), %rcx     # 0x140116570
1400499d6:     	cmoveq	0xe7662(%rip), %rcx     # 0x140131040
1400499de:     	leaq	0x58(%rsp), %rdx
1400499e3:     	callq	*0x20(%rax)
1400499e6:     	movq	0xc0(%r13), %rax
1400499ed:     	movq	0x60(%rax), %rcx
1400499f1:     	movq	%rcx, 0x1d8(%rsp)
1400499f9:     	testl	%ecx, %ecx
1400499fb:     	js	0x140049a83 <.text+0x48a83>
140049a01:     	movzbl	0xee310(%rip), %ecx     # 0x140137d18
140049a08:     	cmpb	$0x2, %cl
140049a0b:     	jne	0x140049bfe <.text+0x48bfe>
140049a11:     	movq	0xee2f8(%rip), %rcx     # 0x140137d10
140049a18:     	movq	%gs:0x0, %rdx
140049a21:     	movq	0x8(%rdx), %rdx
140049a25:     	cmpq	0x8(%rcx), %rdx
140049a29:     	jae	0x140049bfe <.text+0x48bfe>
140049a2f:     	movq	(%rcx), %rcx
140049a32:     	imulq	$0x1c0, %rdx, %rdx      # imm = 0x1C0
140049a39:     	movl	0xcc(%rcx,%rdx), %edx
140049a40:     	shrb	$0x4, %dl
140049a43:     	movq	0x60(%rax), %rcx
140049a47:     	movl	%ecx, %r8d
140049a4a:     	andb	$0xf, %r8b
140049a4e:     	cmpb	%dl, %r8b
140049a51:     	je	0x140049bfe <.text+0x48bfe>
140049a57:     	movzbl	%dl, %edx
140049a5a:     	andq	$-0x10, %rcx
140049a5e:     	orq	%rdx, %rcx
140049a61:     	movq	%rcx, 0x60(%rax)
140049a65:     	xorl	%eax, %eax
140049a67:     	cmpb	$-0x1, 0x121(%r13)
140049a6f:     	setne	%al
140049a72:     	andl	$0x1ff7, 0x110(%r13,%rax,8) # imm = 0x1FF7
140049a7e:     	jmp	0x140049bfe <.text+0x48bfe>
140049a83:     	leaq	0xf0(%rsp), %rcx
140049a8b:     	callq	0x1400da640 <.text+0xd9640>
140049a90:     	cmpb	$-0x1, 0xf0(%rsp)
140049a98:     	je	0x140049bfe <.text+0x48bfe>
140049a9e:     	movq	0x120(%rsp), %rax
140049aa6:     	movq	%rax, 0x198(%rsp)
140049aae:     	movq	0x118(%rsp), %rax
140049ab6:     	movq	%rax, 0x190(%rsp)
140049abe:     	movq	0x110(%rsp), %rax
140049ac6:     	movq	%rax, 0x188(%rsp)
140049ace:     	movq	0x108(%rsp), %rax
140049ad6:     	movq	%rax, 0x180(%rsp)
140049ade:     	movq	0x100(%rsp), %rax
140049ae6:     	movq	%rax, 0x178(%rsp)
140049aee:     	movq	0xf0(%rsp), %rax
140049af6:     	movq	0xf8(%rsp), %rcx
140049afe:     	movq	%rcx, 0x170(%rsp)
140049b06:     	movq	%rax, 0x168(%rsp)
140049b0e:     	movq	0xee1db(%rip), %rax     # 0x140137cf0
140049b15:     	testq	%rax, %rax
140049b18:     	je	0x140049bfe <.text+0x48bfe>
140049b1e:     	leaq	0x168(%rsp), %rax
140049b26:     	movq	%rax, 0x1e8(%rsp)
140049b2e:     	leaq	0x7e14b(%rip), %rax     # 0x1400c7c80 <.text+0xc6c80>
140049b35:     	movq	%rax, 0x1f0(%rsp)
140049b3d:     	movq	$0x1, 0x88(%rsp)
140049b49:     	leaq	0xbe35c(%rip), %rax     # 0x140107eac
140049b50:     	movq	%rax, 0x90(%rsp)
140049b58:     	movq	$0x5, 0x98(%rsp)
140049b64:     	leaq	0xbea44(%rip), %rcx     # 0x1401085af
140049b6b:     	movq	%rcx, 0xa8(%rsp)
140049b73:     	leaq	0x1e8(%rsp), %rcx
140049b7b:     	movq	%rcx, 0xb0(%rsp)
140049b83:     	movq	$0x0, 0x58(%rsp)
140049b8c:     	movq	%rax, 0x60(%rsp)
140049b91:     	movq	$0x5, 0x68(%rsp)
140049b9a:     	movq	$0x0, 0x70(%rsp)
140049ba3:     	leaq	0xbe2ea(%rip), %rax     # 0x140107e94
140049baa:     	movq	%rax, 0x78(%rsp)
140049baf:     	movq	$0x17, 0x80(%rsp)
140049bbb:     	movabsq	$0x26100000001, %rax    # imm = 0x26100000001
140049bc5:     	movq	%rax, 0xa0(%rsp)
140049bcd:     	movq	0xedeec(%rip), %rax     # 0x140137ac0
140049bd4:     	cmpq	$0x2, %rax
140049bd8:     	leaq	0xcc961(%rip), %rax     # 0x140116540
140049bdf:     	cmoveq	0xe7461(%rip), %rax     # 0x140131048
140049be7:     	leaq	0xcc982(%rip), %rcx     # 0x140116570
140049bee:     	cmoveq	0xe744a(%rip), %rcx     # 0x140131040
140049bf6:     	leaq	0x58(%rsp), %rdx
140049bfb:     	callq	*0x20(%rax)
140049bfe:     	leaq	0xbe2a7(%rip), %r12     # 0x140107eac
140049c05:     	leaq	0xbe9eb(%rip), %rsi     # 0x1401085f7
140049c0c:     	leaq	0xbe281(%rip), %rdi     # 0x140107e94
140049c13:     	movabsq	$0x27100000001, %r14    # imm = 0x27100000001
140049c1d:     	leaq	0x58(%rsp), %r15
140049c22:     	movzbl	0xee0ef(%rip), %eax     # 0x140137d18
140049c29:     	cmpb	$0x2, %al
140049c2b:     	jne	0x140049d63 <.text+0x48d63>
140049c31:     	movq	0xee0d8(%rip), %rax     # 0x140137d10
140049c38:     	movq	%gs:0x0, %rcx
140049c41:     	movq	0x8(%rcx), %rcx
140049c45:     	cmpq	0x8(%rax), %rcx
140049c49:     	jae	0x140049d63 <.text+0x48d63>
140049c4f:     	movq	(%rax), %rax
140049c52:     	imulq	$0x1c0, %rcx, %rdx      # imm = 0x1C0
140049c59:     	leaq	(%rax,%rdx), %rcx
140049c5d:     	movzbl	0x199(%rax,%rdx), %eax
140049c65:     	nopw	%cs:(%rax,%rax)
140049c70:     	testb	%al, %al
140049c72:     	je	0x140049d63 <.text+0x48d63>
140049c78:     	leal	-0x1(%rax), %edx
140049c7b:     	lock
140049c7c:     	cmpxchgb	%dl, 0x199(%rcx)
140049c83:     	jne	0x140049c70 <.text+0x48c70>
140049c85:     	movzbl	0x2b13(%rbx), %eax
140049c8c:     	cmpb	$0x1, %al
140049c8e:     	ja	0x140049cab <.text+0x48cab>
140049c90:     	incb	%al
140049c92:     	movb	%al, 0x2b13(%rbx)
140049c98:     	movq	0xee051(%rip), %rax     # 0x140137cf0
140049c9f:     	cmpq	$0x5, %rax
140049ca3:     	jb	0x140049c22 <.text+0x48c22>
140049ca9:     	jmp	0x140049cbc <.text+0x48cbc>
140049cab:     	movq	0xee03e(%rip), %rax     # 0x140137cf0
140049cb2:     	cmpq	$0x5, %rax
140049cb6:     	jb	0x140049c22 <.text+0x48c22>
140049cbc:     	movq	$0x5, 0x88(%rsp)
140049cc8:     	movq	%r12, 0x90(%rsp)
140049cd0:     	movq	$0x5, 0x98(%rsp)
140049cdc:     	movq	%rsi, 0xa8(%rsp)
140049ce4:     	movq	$0x6f, 0xb0(%rsp)
140049cf0:     	movq	$0x0, 0x58(%rsp)
140049cf9:     	movq	%r12, 0x60(%rsp)
140049cfe:     	movq	$0x5, 0x68(%rsp)
140049d07:     	movq	$0x0, 0x70(%rsp)
140049d10:     	movq	%rdi, 0x78(%rsp)
140049d15:     	movq	$0x17, 0x80(%rsp)
140049d21:     	movq	%r14, 0xa0(%rsp)
140049d29:     	movq	0xedd90(%rip), %rax     # 0x140137ac0
140049d30:     	cmpq	$0x2, %rax
140049d34:     	movq	0xe730d(%rip), %rax     # 0x140131048
140049d3b:     	leaq	0xcc7fe(%rip), %rcx     # 0x140116540
140049d42:     	cmovneq	%rcx, %rax
140049d46:     	movq	0xe72f3(%rip), %rcx     # 0x140131040
140049d4d:     	leaq	0xcc81c(%rip), %rdx     # 0x140116570
140049d54:     	cmovneq	%rdx, %rcx
140049d58:     	movq	%r15, %rdx
140049d5b:     	callq	*0x20(%rax)
140049d5e:     	jmp	0x140049c22 <.text+0x48c22>
140049d63:     	movl	$0x80000301, %r14d      # imm = 0x80000301
140049d69:     	cmpl	$0x2, 0x138(%rbx)
140049d70:     	je	0x140049e1f <.text+0x48e1f>
140049d76:     	cmpb	$0x0, 0x13d0(%rbx)
140049d7d:     	movb	$0x0, 0x13d0(%rbx)
140049d84:     	je	0x140049e1f <.text+0x48e1f>
140049d8a:     	movq	0x2af8(%rbx), %rcx
140049d91:     	movq	0x2b08(%rbx), %rax
140049d98:     	movq	$0x2, 0x2af8(%rbx)
140049da3:     	cmpq	$0x2, %rcx
140049da7:     	jne	0x140049dc4 <.text+0x48dc4>
140049da9:     	movq	0xc0(%r13), %rcx
140049db0:     	movq	0xa8(%rcx), %rax
140049db7:     	testl	%eax, %eax
140049db9:     	js	0x140049dc4 <.text+0x48dc4>
140049dbb:     	movq	%r14, 0xa8(%rcx)
140049dc2:     	jmp	0x140049e06 <.text+0x48e06>
140049dc4:     	movl	%eax, %ecx
140049dc6:     	andl	$0x700, %ecx            # imm = 0x700
140049dcc:     	cmpl	$0x300, %ecx            # imm = 0x300
140049dd2:     	jne	0x140049df8 <.text+0x48df8>
140049dd4:     	cmpb	$0x8, %al
140049dd6:     	movl	$0x80000301, %eax       # imm = 0x80000301
140049ddb:     	jne	0x140049df8 <.text+0x48df8>
140049ddd:     	movb	$0x1, 0x2b11(%rbx)
140049de4:     	movq	0xc0(%r13), %rax
140049deb:     	movq	$0x0, 0xa8(%rax)
140049df6:     	jmp	0x140049e06 <.text+0x48e06>
140049df8:     	movq	0xc0(%r13), %rcx
140049dff:     	movq	%rax, 0xa8(%rcx)
140049e06:     	xorl	%eax, %eax
140049e08:     	cmpb	$-0x1, 0x121(%r13)
140049e10:     	setne	%al
140049e13:     	andl	$0x1ff7, 0x110(%r13,%rax,8) # imm = 0x1FF7
140049e1f:     	movzbl	0xedef2(%rip), %eax     # 0x140137d18
140049e26:     	cmpb	$0x2, %al
140049e28:     	jne	0x140049eb0 <.text+0x48eb0>
140049e2e:     	movq	0xededb(%rip), %rax     # 0x140137d10
140049e35:     	movq	%gs:0x0, %rcx
140049e3e:     	movq	0x8(%rcx), %rcx
140049e42:     	cmpq	0x8(%rax), %rcx
140049e46:     	jae	0x140049eb0 <.text+0x48eb0>
140049e48:     	movq	(%rax), %rax
140049e4b:     	imulq	$0x1c0, %rcx, %rcx      # imm = 0x1C0
140049e52:     	movl	0x100(%rax,%rcx), %ecx
140049e59:     	andb	$0x7f, %cl
140049e5c:     	addb	$-0x3, %cl
140049e5f:     	movq	0x138(%rbx), %rax
140049e66:     	cmpb	$-0x2, %cl
140049e69:     	jae	0x140049ec3 <.text+0x48ec3>
140049e6b:     	cmpq	$0x2, %rax
140049e6f:     	je	0x140049eba <.text+0x48eba>
140049e71:     	cmpb	$0x1, 0x140e(%rbx)
140049e78:     	jne	0x140049f29 <.text+0x48f29>
140049e7e:     	movb	$0x0, 0x140e(%rbx)
140049e85:     	movzbl	0x13e8(%rbx), %ecx
140049e8c:     	movq	0xc0(%r13), %rax
140049e93:     	testb	$0x2, 0xb8(%rax)
140049e9a:     	movq	0x60(%rax), %r8
140049e9e:     	jne	0x140049edb <.text+0x48edb>
140049ea0:     	movl	$0x30, %edx
140049ea5:     	testl	$0x2000000, %r8d        # imm = 0x2000000
140049eac:     	jne	0x140049ef1 <.text+0x48ef1>
140049eae:     	jmp	0x140049f29 <.text+0x48f29>
140049eb0:     	cmpq	$0x2, 0x138(%rbx)
140049eb8:     	jne	0x140049e71 <.text+0x48e71>
140049eba:     	movb	$0x2, %al
140049ebc:     	movb	$0x1, %cl
140049ebe:     	jmp	0x140049f43 <.text+0x48f43>
140049ec3:     	cmpq	$0x2, %rax
140049ec7:     	jne	0x14004a6b6 <.text+0x496b6>
140049ecd:     	movb	$0x1, 0x2b18(%rbx)
140049ed4:     	movb	$0x1, %al
140049ed6:     	jmp	0x14004cb8f <.text+0x4bb8f>
140049edb:     	testl	$0x2000000, %r8d        # imm = 0x2000000
140049ee2:     	movl	$0xc, %r8d
140049ee8:     	movl	$0x3c, %edx
140049eed:     	cmovel	%r8d, %edx
140049ef1:     	movl	0x10(%rax), %r8d
140049ef5:     	movl	%edx, %r9d
140049ef8:     	notl	%r9d
140049efb:     	andl	%r8d, %r9d
140049efe:     	orl	%r8d, %edx
140049f01:     	testb	$0x1, %cl
140049f04:     	cmovnel	%r9d, %edx
140049f08:     	cmpl	%r8d, %edx
140049f0b:     	je	0x140049f29 <.text+0x48f29>
140049f0d:     	movl	%edx, 0x10(%rax)
140049f10:     	xorl	%eax, %eax
140049f12:     	cmpb	$-0x1, 0x121(%r13)
140049f1a:     	setne	%al
140049f1d:     	andl	$0x1ffe, 0x110(%r13,%rax,8) # imm = 0x1FFE
140049f29:     	cmpq	$0x2, 0x138(%rbx)
140049f31:     	sete	%cl
140049f34:     	movzbl	0x13e9(%rbx), %edx
140049f3b:     	movl	$0x2, %eax
140049f40:     	cmovnel	%edx, %eax
140049f43:     	movq	0xc0(%r13), %rsi
140049f4a:     	movl	$0x800007ff, %edx       # imm = 0x800007FF
140049f4f:     	andl	0xa8(%rsi), %edx
140049f55:     	cmpl	%r14d, %edx
140049f58:     	jne	0x14004a0ee <.text+0x490ee>
140049f5e:     	movq	0x60(%rsi), %rdx
140049f62:     	testl	$0x2000000, %edx        # imm = 0x2000000
140049f68:     	jne	0x140049f73 <.text+0x48f73>
140049f6a:     	testb	%cl, %cl
140049f6c:     	je	0x140049f78 <.text+0x48f78>
140049f6e:     	jmp	0x14004a0ee <.text+0x490ee>
140049f73:     	shrl	$0x9, %edx
140049f76:     	movl	%edx, %eax
140049f78:     	testb	$0x1, %al
140049f7a:     	jne	0x14004a0ee <.text+0x490ee>
140049f80:     	movq	0x568(%rsi), %rax
140049f87:     	testb	$0xf, %al
140049f89:     	sete	%cl
140049f8c:     	testl	$0xe000, %eax           # imm = 0xE000
140049f91:     	setne	%dl
140049f94:     	orb	%cl, %dl
140049f96:     	jne	0x14004a0ee <.text+0x490ee>
140049f9c:     	movq	0x560(%rsi), %rcx
140049fa3:     	testl	$0x30000, %ecx          # imm = 0x30000
140049fa9:     	sete	%dl
140049fac:     	movb	$0x1, %bpl
140049faf:     	testb	%dl, %al
140049fb1:     	jne	0x140049fea <.text+0x48fea>
140049fb3:     	movl	%eax, %edx
140049fb5:     	shrb	%dl
140049fb7:     	testl	$0x300000, %ecx         # imm = 0x300000
140049fbd:     	sete	%r8b
140049fc1:     	testb	%r8b, %dl
140049fc4:     	jne	0x140049fea <.text+0x48fea>
140049fc6:     	movl	%eax, %edx
140049fc8:     	shrb	$0x2, %dl
140049fcb:     	testl	$0x3000000, %ecx        # imm = 0x3000000
140049fd1:     	sete	%r8b
140049fd5:     	testb	%r8b, %dl
140049fd8:     	jne	0x140049fea <.text+0x48fea>
140049fda:     	shrb	$0x3, %al
140049fdd:     	testl	$0x30000000, %ecx       # imm = 0x30000000
140049fe3:     	sete	%bpl
140049fe7:     	andb	%al, %bpl
140049fea:     	movq	0xedcff(%rip), %rax     # 0x140137cf0
140049ff1:     	cmpq	$0x5, %rax
140049ff5:     	jb	0x14004a0be <.text+0x490be>
140049ffb:     	movq	$0x5, 0x88(%rsp)
14004a007:     	leaq	0xcbebe(%rip), %rax     # 0x140115ecc
14004a00e:     	movq	%rax, 0x90(%rsp)
14004a016:     	movq	$0x6, 0x98(%rsp)
14004a022:     	leaq	0xcbe38(%rip), %rcx     # 0x140115e61
14004a029:     	movq	%rcx, 0xa8(%rsp)
14004a031:     	movq	$0xa5, 0xb0(%rsp)
14004a03d:     	movq	$0x0, 0x58(%rsp)
14004a046:     	movq	%rax, 0x60(%rsp)
14004a04b:     	movq	$0x6, 0x68(%rsp)
14004a054:     	movq	$0x0, 0x70(%rsp)
14004a05d:     	leaq	0xcbe4f(%rip), %rax     # 0x140115eb3
14004a064:     	movq	%rax, 0x78(%rsp)
14004a069:     	movq	$0x18, 0x80(%rsp)
14004a075:     	movabsq	$0x30300000001, %rax    # imm = 0x30300000001
14004a07f:     	movq	%rax, 0xa0(%rsp)
14004a087:     	movq	0xeda32(%rip), %rax     # 0x140137ac0
14004a08e:     	cmpq	$0x2, %rax
14004a092:     	movq	0xe6faf(%rip), %rax     # 0x140131048
14004a099:     	leaq	0xcc4a0(%rip), %rcx     # 0x140116540
14004a0a0:     	cmovneq	%rcx, %rax
14004a0a4:     	movq	0xe6f95(%rip), %rcx     # 0x140131040
14004a0ab:     	leaq	0xcc4be(%rip), %rdx     # 0x140116570
14004a0b2:     	cmovneq	%rdx, %rcx
14004a0b6:     	leaq	0x58(%rsp), %rdx
14004a0bb:     	callq	*0x20(%rax)
14004a0be:     	movq	$0x0, 0xa8(%rsi)
14004a0c9:     	testb	%bpl, %bpl
14004a0cc:     	je	0x14004a0d5 <.text+0x490d5>
14004a0ce:     	orb	$0x1, 0x572(%rsi)
14004a0d5:     	xorl	%eax, %eax
14004a0d7:     	cmpb	$-0x1, 0x121(%r13)
14004a0df:     	setne	%al
14004a0e2:     	andl	$0x1ff7, 0x110(%r13,%rax,8) # imm = 0x1FF7
14004a0ee:     	movzbl	0xedc23(%rip), %eax     # 0x140137d18
14004a0f5:     	xorl	%esi, %esi
14004a0f7:     	cmpb	$0x2, %al
14004a0f9:     	jne	0x14004a13b <.text+0x4913b>
14004a0fb:     	movq	0xedc0e(%rip), %rax     # 0x140137d10
14004a102:     	movq	%gs:0x0, %rcx
14004a10b:     	movq	0x8(%rcx), %rcx
14004a10f:     	cmpq	0x8(%rax), %rcx
14004a113:     	jae	0x14004a13b <.text+0x4913b>
14004a115:     	movq	%r13, %rdi
14004a118:     	imulq	$0x1c0, %rcx, %rcx      # imm = 0x1C0
14004a11f:     	addq	(%rax), %rcx
14004a122:     	callq	0x1400e13f0 <.text+0xe03f0>
14004a127:     	movl	%eax, %r15d
14004a12a:     	movl	%eax, %ebp
14004a12c:     	shrl	$0x8, %ebp
14004a12f:     	shrl	$0x10, %eax
14004a132:     	movl	%r15d, %r12d
14004a135:     	shrl	$0x18, %r12d
14004a139:     	jmp	0x14004a143 <.text+0x49143>
14004a13b:     	movq	%r13, %rdi
14004a13e:     	xorl	%r15d, %r15d
14004a141:     	xorl	%eax, %eax
14004a143:     	cmpl	$0x0, 0x1d8(%rsp)
14004a14b:     	movzbl	%al, %eax
14004a14e:     	cmovnsl	%eax, %esi
14004a151:     	movl	%r15d, %eax
14004a154:     	andb	$0x1, %al
14004a156:     	movb	%al, 0x240(%rsp)
14004a15d:     	movb	%bpl, 0x241(%rsp)
14004a165:     	movb	%sil, 0x1e8(%rsp)
14004a16d:     	movb	%r12b, 0x1e9(%rsp)
14004a175:     	movq	0x138(%rbx), %rcx
14004a17c:     	cmpq	$0x2, %rcx
14004a180:     	movzbl	0x13e9(%rbx), %eax
14004a187:     	movl	$0x2, %r13d
14004a18d:     	cmovnel	%eax, %r13d
14004a191:     	movq	0xc0(%rdi), %rax
14004a198:     	testb	$-0x80, 0xab(%rax)
14004a19f:     	jne	0x14004a1ee <.text+0x491ee>
14004a1a1:     	movq	0x2af8(%rbx), %rdx
14004a1a8:     	movq	$0x2, 0x2af8(%rbx)
14004a1b3:     	cmpq	$0x2, %rdx
14004a1b7:     	jne	0x14004a2c7 <.text+0x492c7>
14004a1bd:     	movzbl	0x2b13(%rbx), %edx
14004a1c4:     	testb	%dl, %dl
14004a1c6:     	je	0x14004a9cc <.text+0x499cc>
14004a1cc:     	movq	0x60(%rax), %r8
14004a1d0:     	testl	$0x2000000, %r8d        # imm = 0x2000000
14004a1d7:     	jne	0x14004a41f <.text+0x4941f>
14004a1dd:     	movl	%r13d, %r9d
14004a1e0:     	cmpl	$0x2, %ecx
14004a1e3:     	jne	0x14004a426 <.text+0x49426>
14004a1e9:     	jmp	0x14004a430 <.text+0x49430>
14004a1ee:     	movq	0xedafb(%rip), %rax     # 0x140137cf0
14004a1f5:     	cmpq	$0x4, %rax
14004a1f9:     	jbe	0x14004aacc <.text+0x49acc>
14004a1ff:     	movq	$0x5, 0x88(%rsp)
14004a20b:     	leaq	0xcbcba(%rip), %rax     # 0x140115ecc
14004a212:     	movq	%rax, 0x90(%rsp)
14004a21a:     	movq	$0x6, 0x98(%rsp)
14004a226:     	leaq	0xcbe34(%rip), %rcx     # 0x140116061
14004a22d:     	movq	%rcx, 0xa8(%rsp)
14004a235:     	movq	$0x95, 0xb0(%rsp)
14004a241:     	movq	$0x0, 0x58(%rsp)
14004a24a:     	movq	%rax, 0x60(%rsp)
14004a24f:     	movq	$0x6, 0x68(%rsp)
14004a258:     	movq	$0x0, 0x70(%rsp)
14004a261:     	leaq	0xcbc4b(%rip), %rax     # 0x140115eb3
14004a268:     	movq	%rax, 0x78(%rsp)
14004a26d:     	movq	$0x18, 0x80(%rsp)
14004a279:     	movabsq	$0x19400000001, %rax    # imm = 0x19400000001
14004a283:     	movq	%rax, 0xa0(%rsp)
14004a28b:     	movq	0xed82e(%rip), %rax     # 0x140137ac0
14004a292:     	cmpq	$0x2, %rax
14004a296:     	movq	0xe6dab(%rip), %rax     # 0x140131048
14004a29d:     	leaq	0xcc29c(%rip), %rcx     # 0x140116540
14004a2a4:     	cmovneq	%rcx, %rax
14004a2a8:     	movq	0xe6d91(%rip), %rcx     # 0x140131040
14004a2af:     	leaq	0xcc2ba(%rip), %rdx     # 0x140116570
14004a2b6:     	cmovneq	%rdx, %rcx
14004a2ba:     	leaq	0x58(%rsp), %rdx
14004a2bf:     	callq	*0x20(%rax)
14004a2c2:     	jmp	0x14004aacc <.text+0x49acc>
14004a2c7:     	movq	%rdx, 0x168(%rsp)
14004a2cf:     	movq	0x2b00(%rbx), %r8
14004a2d6:     	movq	0x2b08(%rbx), %rcx
14004a2dd:     	movq	%r8, 0x170(%rsp)
14004a2e5:     	movq	%rcx, 0x178(%rsp)
14004a2ed:     	cmpq	$0x1, %rdx
14004a2f1:     	jne	0x14004a302 <.text+0x49302>
14004a2f3:     	movq	0x170(%rsp), %rdx
14004a2fb:     	movq	%rdx, 0xc8(%rax)
14004a302:     	movq	%rcx, 0xa8(%rax)
14004a309:     	xorl	%eax, %eax
14004a30b:     	cmpb	$-0x1, 0x121(%rdi)
14004a312:     	setne	%al
14004a315:     	andl	$0x1ff7, 0x110(%rdi,%rax,8) # imm = 0x1FF7
14004a320:     	movq	0xed9c9(%rip), %rax     # 0x140137cf0
14004a327:     	cmpq	$0x4, %rax
14004a32b:     	jbe	0x14004a417 <.text+0x49417>
14004a331:     	leaq	0x178(%rsp), %rax
14004a339:     	movq	%rax, 0xf0(%rsp)
14004a341:     	leaq	0x7aaf8(%rip), %rax     # 0x1400c4e40 <.text+0xc3e40>
14004a348:     	movq	%rax, 0xf8(%rsp)
14004a350:     	movq	$0x5, 0x88(%rsp)
14004a35c:     	leaq	0xcbb69(%rip), %rax     # 0x140115ecc
14004a363:     	movq	%rax, 0x90(%rsp)
14004a36b:     	movq	$0x6, 0x98(%rsp)
14004a377:     	leaq	0xcbc29(%rip), %rcx     # 0x140115fa7
14004a37e:     	movq	%rcx, 0xa8(%rsp)
14004a386:     	leaq	0xf0(%rsp), %rcx
14004a38e:     	movq	%rcx, 0xb0(%rsp)
14004a396:     	movq	$0x0, 0x58(%rsp)
14004a39f:     	movq	%rax, 0x60(%rsp)
14004a3a4:     	movq	$0x6, 0x68(%rsp)
14004a3ad:     	movq	$0x0, 0x70(%rsp)
14004a3b6:     	leaq	0xcbaf6(%rip), %rax     # 0x140115eb3
14004a3bd:     	movq	%rax, 0x78(%rsp)
14004a3c2:     	movq	$0x18, 0x80(%rsp)
14004a3ce:     	movabsq	$0x19b00000001, %rax    # imm = 0x19B00000001
14004a3d8:     	movq	%rax, 0xa0(%rsp)
14004a3e0:     	movq	0xed6d9(%rip), %rax     # 0x140137ac0
14004a3e7:     	cmpq	$0x2, %rax
14004a3eb:     	movq	0xe6c56(%rip), %rax     # 0x140131048
14004a3f2:     	leaq	0xcc147(%rip), %rcx     # 0x140116540
14004a3f9:     	cmovneq	%rcx, %rax
14004a3fd:     	movq	0xe6c3c(%rip), %rcx     # 0x140131040
14004a404:     	leaq	0xcc165(%rip), %rdx     # 0x140116570
14004a40b:     	cmovneq	%rdx, %rcx
14004a40f:     	leaq	0x58(%rsp), %rdx
14004a414:     	callq	*0x20(%rax)
14004a417:     	movb	$0x3, %r14b
14004a41a:     	jmp	0x14004aacf <.text+0x49acf>
14004a41f:     	movl	%r8d, %r9d
14004a422:     	shrl	$0x9, %r9d
14004a426:     	testb	$0x1, %r9b
14004a42a:     	je	0x14004a729 <.text+0x49729>
14004a430:     	testb	$0x1, 0x68(%rax)
14004a434:     	jne	0x14004a9cc <.text+0x499cc>
14004a43a:     	cmpb	$0x1, 0x2b12(%rbx)
14004a441:     	jne	0x14004a937 <.text+0x49937>
14004a447:     	cmpb	$0x0, 0x2b10(%rbx)
14004a44e:     	jne	0x14004a9cc <.text+0x499cc>
14004a454:     	decb	%dl
14004a456:     	movb	%dl, 0x2b13(%rbx)
14004a45c:     	movb	$0x1, 0x2b10(%rbx)
14004a463:     	movq	$0x0, 0x2ae8(%rbx)
14004a46e:     	orb	$0x10, 0xe(%rax)
14004a472:     	movq	%rdi, %rdx
14004a475:     	movzbl	0x121(%rdi), %ecx
14004a47c:     	xorl	%eax, %eax
14004a47e:     	cmpb	$-0x1, %cl
14004a481:     	setne	%al
14004a484:     	andl	$0x1ffe, 0x110(%rdi,%rax,8) # imm = 0x1FFE
14004a48f:     	movq	0xc0(%rdi), %rax
14004a496:     	jmp	0x14004a956 <.text+0x49956>
14004a49b:     	movb	$0xd, 0x168(%rsp)
14004a4a3:     	movq	0x50(%rsp), %r13
14004a4a8:     	leaq	0x2ae8(%rbx), %rbp
14004a4af:     	movq	0x1d8(%rsp), %r8
14004a4b7:     	leaq	0xd44ce(%rip), %rax     # 0x14011e98c
14004a4be:     	movq	%rax, 0x1e8(%rsp)
14004a4c6:     	movq	$0x39, 0x1f0(%rsp)
14004a4d2:     	movzbl	0xed82f(%rip), %eax     # 0x140137d08
14004a4d9:     	cmpb	$0x2, %al
14004a4db:     	jne	0x14004a5f1 <.text+0x495f1>
14004a4e1:     	movq	0xed818(%rip), %rax     # 0x140137d00
14004a4e8:     	movb	$0x1, %cl
14004a4ea:     	xchgb	%cl, 0x82(%rax)
14004a4f0:     	testb	%cl, %cl
14004a4f2:     	jne	0x14004a5f1 <.text+0x495f1>
14004a4f8:     	movq	0xed7f1(%rip), %rax     # 0x140137cf0
14004a4ff:     	cmpq	$0x2, %rax
14004a503:     	jb	0x14004a5f1 <.text+0x495f1>
14004a509:     	leaq	0x1e8(%rsp), %rax
14004a511:     	movq	%rax, 0xf0(%rsp)
14004a519:     	leaq	-0x29c60(%rip), %rax    # 0x1400208c0 <.text+0x1f8c0>
14004a520:     	movq	%rax, 0xf8(%rsp)
14004a528:     	movq	$0x2, 0x88(%rsp)
14004a534:     	leaq	0xd416e(%rip), %rax     # 0x14011e6a9
14004a53b:     	movq	%rax, 0x90(%rsp)
14004a543:     	movq	$0x18, 0x98(%rsp)
14004a54f:     	leaq	0xd4214(%rip), %rcx     # 0x14011e76a
14004a556:     	movq	%rcx, 0xa8(%rsp)
14004a55e:     	leaq	0xf0(%rsp), %rcx
14004a566:     	movq	%rcx, 0xb0(%rsp)
14004a56e:     	movq	$0x0, 0x58(%rsp)
14004a577:     	movq	%rax, 0x60(%rsp)
14004a57c:     	movq	$0x18, 0x68(%rsp)
14004a585:     	movq	$0x0, 0x70(%rsp)
14004a58e:     	leaq	0xd40ef(%rip), %rax     # 0x14011e684
14004a595:     	movq	%rax, 0x78(%rsp)
14004a59a:     	movq	$0x24, 0x80(%rsp)
14004a5a6:     	movabsq	$0x8e400000001, %rax    # imm = 0x8E400000001
14004a5b0:     	movq	%rax, 0xa0(%rsp)
14004a5b8:     	movq	0xed501(%rip), %rax     # 0x140137ac0
14004a5bf:     	cmpq	$0x2, %rax
14004a5c3:     	leaq	0xcbf76(%rip), %rax     # 0x140116540
14004a5ca:     	cmoveq	0xe6a76(%rip), %rax     # 0x140131048
14004a5d2:     	leaq	0xcbf97(%rip), %rcx     # 0x140116570
14004a5d9:     	cmoveq	0xe6a5f(%rip), %rcx     # 0x140131040
14004a5e1:     	leaq	0x58(%rsp), %rdx
14004a5e6:     	callq	*0x20(%rax)
14004a5e9:     	movq	0x1d8(%rsp), %r8
14004a5f1:     	movzbl	0x168(%rsp), %esi
14004a5f9:     	movl	0x169(%rsp), %eax
14004a600:     	movl	0x16c(%rsp), %ecx
14004a607:     	movl	%ecx, 0x243(%rsp)
14004a60e:     	movl	%eax, 0x240(%rsp)
14004a615:     	movq	0x170(%rsp), %r14
14004a61d:     	movq	0x178(%rsp), %rax
14004a625:     	movq	%rax, 0xf0(%rsp)
14004a62d:     	movq	0x180(%rsp), %rax
14004a635:     	movq	%rax, 0xf8(%rsp)
14004a63d:     	movq	0x188(%rsp), %rax
14004a645:     	movq	%rax, 0x100(%rsp)
14004a64d:     	movq	0x190(%rsp), %rax
14004a655:     	movq	%rax, 0x108(%rsp)
14004a65d:     	movq	0x198(%rsp), %rax
14004a665:     	movq	%rax, 0x110(%rsp)
14004a66d:     	movq	0xed68c(%rip), %rcx     # 0x140137d00
14004a674:     	movq	0x98(%r12), %rax
14004a67c:     	movq	0xc0(%r13), %rdx
14004a683:     	movq	0x60(%rdx), %rdx
14004a687:     	andl	$0x80000000, %edx       # imm = 0x80000000
14004a68d:     	andl	$0xc00, %eax            # imm = 0xC00
14004a692:     	xorq	$0x800, %rax            # imm = 0x800
14004a698:     	orq	%rdx, %rax
14004a69b:     	sete	%r9b
14004a69f:     	movq	%rdi, %rdx
14004a6a2:     	callq	0x14004eac0 <.text+0x4dac0>
14004a6a7:     	cmpb	$-0x1, %sil
14004a6ab:     	jne	0x14004987a <.text+0x4887a>
14004a6b1:     	jmp	0x1400499e6 <.text+0x489e6>
14004a6b6:     	movq	0xc0(%r13), %rax
14004a6bd:     	movq	0x60(%rax), %rdx
14004a6c1:     	movl	%edx, %ecx
14004a6c3:     	shrl	$0x9, %ecx
14004a6c6:     	testl	$0x2000000, %edx        # imm = 0x2000000
14004a6cc:     	movzbl	0x13e9(%rbx), %r8d
14004a6d4:     	cmovnel	%ecx, %r8d
14004a6d8:     	testb	$0x1, %r8b
14004a6dc:     	je	0x14004a8d7 <.text+0x498d7>
14004a6e2:     	movq	0x13d8(%rbx), %rcx
14004a6e9:     	cmpb	$0x1, 0x140e(%rbx)
14004a6f0:     	jne	0x14004bed3 <.text+0x4aed3>
14004a6f6:     	movb	$0x0, 0x140e(%rbx)
14004a6fd:     	movzbl	0x13e8(%rbx), %r8d
14004a705:     	testb	$0x2, 0xb8(%rax)
14004a70c:     	jne	0x14004be85 <.text+0x4ae85>
14004a712:     	movl	$0x30, %r9d
14004a718:     	testl	$0x2000000, %edx        # imm = 0x2000000
14004a71e:     	jne	0x14004be9a <.text+0x4ae9a>
14004a724:     	jmp	0x14004bed3 <.text+0x4aed3>
14004a729:     	movl	%r8d, %ecx
14004a72c:     	andl	$0x2000800, %ecx        # imm = 0x2000800
14004a732:     	xorl	%r14d, %r14d
14004a735:     	cmpl	$0x2000000, %ecx        # imm = 0x2000000
14004a73b:     	jne	0x14004aacf <.text+0x49acf>
14004a741:     	cmpb	$0x0, 0x2b12(%rbx)
14004a748:     	jne	0x14004aacf <.text+0x49acf>
14004a74e:     	decb	%dl
14004a750:     	movb	%dl, 0x2b13(%rbx)
14004a756:     	orq	$0x800, %r8             # imm = 0x800
14004a75d:     	movq	%r8, 0x60(%rax)
14004a761:     	xorl	%eax, %eax
14004a763:     	cmpb	$-0x1, 0x121(%rdi)
14004a76a:     	setne	%al
14004a76d:     	andl	$0x1ff7, 0x110(%rdi,%rax,8) # imm = 0x1FF7
14004a778:     	movq	0xed571(%rip), %rax     # 0x140137cf0
14004a77f:     	movb	$0x2, %r14b
14004a782:     	cmpq	$0x5, %rax
14004a786:     	jb	0x14004aacf <.text+0x49acf>
14004a78c:     	movq	$0x5, 0x88(%rsp)
14004a798:     	leaq	0xcb72d(%rip), %rax     # 0x140115ecc
14004a79f:     	movq	%rax, 0x90(%rsp)
14004a7a7:     	movq	$0x6, 0x98(%rsp)
14004a7b3:     	leaq	0xcb990(%rip), %rcx     # 0x14011614a
14004a7ba:     	movq	%rcx, 0xa8(%rsp)
14004a7c2:     	movq	$0xa1, 0xb0(%rsp)
14004a7ce:     	movq	$0x0, 0x58(%rsp)
14004a7d7:     	movq	%rax, 0x60(%rsp)
14004a7dc:     	movq	$0x6, 0x68(%rsp)
14004a7e5:     	movq	$0x0, 0x70(%rsp)
14004a7ee:     	leaq	0xcb6be(%rip), %rax     # 0x140115eb3
14004a7f5:     	movq	%rax, 0x78(%rsp)
14004a7fa:     	movq	$0x18, 0x80(%rsp)
14004a806:     	movabsq	$0x1cb00000001, %rax    # imm = 0x1CB00000001
14004a810:     	movq	%rax, 0xa0(%rsp)
14004a818:     	movq	0xed2a1(%rip), %rax     # 0x140137ac0
14004a81f:     	cmpq	$0x2, %rax
14004a823:     	movq	0xe681e(%rip), %rax     # 0x140131048
14004a82a:     	leaq	0xcbd0f(%rip), %rcx     # 0x140116540
14004a831:     	cmovneq	%rcx, %rax
14004a835:     	movq	0xe6804(%rip), %rcx     # 0x140131040
14004a83c:     	leaq	0xcbd2d(%rip), %rdx     # 0x140116570
14004a843:     	cmovneq	%rdx, %rcx
14004a847:     	leaq	0x58(%rsp), %rdx
14004a84c:     	callq	*0x20(%rax)
14004a84f:     	jmp	0x14004aacf <.text+0x49acf>
14004a854:     	movl	%edx, %r9d
14004a857:     	andl	$0x400, %r9d            # imm = 0x400
14004a85e:     	cmpq	$0x1, %r9
14004a862:     	movb	$0x2, %r15b
14004a865:     	movb	$0x2, %r10b
14004a868:     	sbbb	$0x0, %r10b
14004a86c:     	xorl	%r9d, %r9d
14004a86f:     	testl	$0x800, %edx            # imm = 0x800
14004a875:     	movzbl	%r10b, %edx
14004a879:     	cmovel	%r9d, %edx
14004a87d:     	testb	%dl, %dl
14004a87f:     	je	0x1400497c5 <.text+0x487c5>
14004a885:     	movzbl	%dl, %edx
14004a888:     	cmpl	$0x2, %edx
14004a88b:     	jne	0x14004b2c8 <.text+0x4a2c8>
14004a891:     	orb	%cl, %al
14004a893:     	andb	$0x1, %al
14004a895:     	movb	$0x2, %r15b
14004a898:     	subb	%al, %r15b
14004a89b:     	jmp	0x1400497c5 <.text+0x487c5>
14004a8a0:     	cmpb	$0x2, %cl
14004a8a3:     	jne	0x14004b26b <.text+0x4a26b>
14004a8a9:     	cmpq	%r9, %rax
14004a8ac:     	setne	0x30(%rsp)
14004a8b1:     	movq	%r9, 0x28(%rsp)
14004a8b6:     	andb	$0x1, %sil
14004a8ba:     	movb	%sil, 0x20(%rsp)
14004a8bf:     	leaq	0x168(%rsp), %rcx
14004a8c7:     	movq	%r13, %r8
14004a8ca:     	movq	%r12, %r9
14004a8cd:     	callq	0x1400dd230 <.text+0xdc230>
14004a8d2:     	jmp	0x14004bf6b <.text+0x4af6b>
14004a8d7:     	cmpb	$0x0, 0x140e(%rbx)
14004a8de:     	jne	0x140049f29 <.text+0x48f29>
14004a8e4:     	movb	$0x1, 0x140e(%rbx)
14004a8eb:     	movzbl	0x13e8(%rbx), %r8d
14004a8f3:     	testb	$0x2, 0xb8(%rax)
14004a8fa:     	jne	0x14004bf16 <.text+0x4af16>
14004a900:     	movl	$0x30, %ecx
14004a905:     	testl	$0x2000000, %edx        # imm = 0x2000000
14004a90b:     	je	0x140049f29 <.text+0x48f29>
14004a911:     	jmp	0x14004bf29 <.text+0x4af29>
14004a916:     	leaq	0x58(%rsp), %rcx
14004a91b:     	callq	0x1400da640 <.text+0xd9640>
14004a920:     	movzbl	0x58(%rsp), %eax
14004a925:     	cmpb	$-0x1, %al
14004a927:     	je	0x14004bdf2 <.text+0x4adf2>
14004a92d:     	movzbl	0x59(%rsp), %edx
14004a932:     	jmp	0x14004be0e <.text+0x4ae0e>
14004a937:     	testl	$0x1000, %r8d           # imm = 0x1000
14004a93e:     	jne	0x14004a9cc <.text+0x499cc>
14004a944:     	decb	%dl
14004a946:     	movb	%dl, 0x2b13(%rbx)
14004a94c:     	movq	%rdi, %rdx
14004a94f:     	movzbl	0x121(%rdi), %ecx
14004a956:     	addq	$-0xff, %r14
14004a95d:     	movq	%r14, 0xa8(%rax)
14004a964:     	xorl	%eax, %eax
14004a966:     	cmpb	$-0x1, %cl
14004a969:     	setne	%al
14004a96c:     	movq	%rdx, %rdi
14004a96f:     	andl	$0x1ff7, 0x110(%rdx,%rax,8) # imm = 0x1FF7
14004a97a:     	movq	0xed36f(%rip), %rax     # 0x140137cf0
14004a981:     	movb	$0x2, %r14b
14004a984:     	cmpq	$0x5, %rax
14004a988:     	jb	0x14004aacf <.text+0x49acf>
14004a98e:     	leaq	0xcb537(%rip), %rax     # 0x140115ecc
14004a995:     	movq	%rax, 0x58(%rsp)
14004a99a:     	movq	$0x6, 0x60(%rsp)
14004a9a3:     	movq	%rax, 0x68(%rsp)
14004a9a8:     	movq	$0x6, 0x70(%rsp)
14004a9b1:     	leaq	0xcb640(%rip), %rax     # 0x140115ff8
14004a9b8:     	movq	%rax, 0x78(%rsp)
14004a9bd:     	leaq	0x58(%rsp), %rcx
14004a9c2:     	callq	0x140078b40 <.text+0x77b40>
14004a9c7:     	jmp	0x14004aacf <.text+0x49acf>
14004a9cc:     	testb	$0x1, %r15b
14004a9d0:     	je	0x14004aacc <.text+0x49acc>
14004a9d6:     	movq	0x60(%rax), %rdx
14004a9da:     	testl	$0x2000000, %edx        # imm = 0x2000000
14004a9e0:     	jne	0x14004a9ec <.text+0x499ec>
14004a9e2:     	movl	%r13d, %edx
14004a9e5:     	cmpl	$0x2, %ecx
14004a9e8:     	jne	0x14004a9ef <.text+0x499ef>
14004a9ea:     	jmp	0x14004a9f4 <.text+0x499f4>
14004a9ec:     	shrl	$0x9, %edx
14004a9ef:     	testb	$0x1, %dl
14004a9f2:     	je	0x14004aa07 <.text+0x49a07>
14004a9f4:     	testb	$0x1, 0x68(%rax)
14004a9f8:     	jne	0x14004aa07 <.text+0x49a07>
14004a9fa:     	testb	$0x2, 0x571(%rax)
14004aa01:     	jne	0x14004b376 <.text+0x4a376>
14004aa07:     	movb	%bpl, 0xf0(%rsp)
14004aa0f:     	movq	0xed2da(%rip), %rax     # 0x140137cf0
14004aa16:     	cmpq	$0x4, %rax
14004aa1a:     	jbe	0x14004aacc <.text+0x49acc>
14004aa20:     	leaq	0xf0(%rsp), %rax
14004aa28:     	movq	%rax, 0x168(%rsp)
14004aa30:     	leaq	-0xca17(%rip), %rax     # 0x14003e020 <.text+0x3d020>
14004aa37:     	movq	%rax, 0x170(%rsp)
14004aa3f:     	movq	$0x5, 0x88(%rsp)
14004aa4b:     	leaq	0xcb47a(%rip), %rax     # 0x140115ecc
14004aa52:     	movq	%rax, 0x90(%rsp)
14004aa5a:     	movq	$0x6, 0x98(%rsp)
14004aa66:     	leaq	0xcb5a3(%rip), %rcx     # 0x140116010
14004aa6d:     	movq	%rcx, 0xa8(%rsp)
14004aa75:     	leaq	0x168(%rsp), %rcx
14004aa7d:     	movq	%rcx, 0xb0(%rsp)
14004aa85:     	movq	$0x0, 0x58(%rsp)
14004aa8e:     	movq	%rax, 0x60(%rsp)
14004aa93:     	movq	$0x6, 0x68(%rsp)
14004aa9c:     	movq	$0x0, 0x70(%rsp)
14004aaa5:     	leaq	0xcb407(%rip), %rax     # 0x140115eb3
14004aaac:     	movq	%rax, 0x78(%rsp)
14004aab1:     	movq	$0x18, 0x80(%rsp)
14004aabd:     	movabsq	$0x1af00000001, %rax    # imm = 0x1AF00000001
14004aac7:     	jmp	0x14004a283 <.text+0x49283>
14004aacc:     	xorl	%r14d, %r14d
14004aacf:     	cmpb	$0x1, %sil
14004aad3:     	jne	0x14004aaf9 <.text+0x49af9>
14004aad5:     	testb	%r13b, %r13b
14004aad8:     	movq	%rdi, %r13
14004aadb:     	jne	0x14004afdb <.text+0x49fdb>
14004aae1:     	movq	0xc0(%r13), %rax
14004aae8:     	movq	0x60(%rax), %rax
14004aaec:     	andl	$0x2000000, %eax        # imm = 0x2000000
14004aaf1:     	jne	0x14004afdb <.text+0x49fdb>
14004aaf7:     	jmp	0x14004aafc <.text+0x49afc>
14004aaf9:     	movq	%rdi, %r13
14004aafc:     	leaq	0xbd391(%rip), %rdi     # 0x140107e94
14004ab03:     	leaq	0xbd3a2(%rip), %r12     # 0x140107eac
14004ab0a:     	leaq	0x2ae8(%rbx), %rcx
14004ab11:     	movq	%r13, %rdx
14004ab14:     	xorl	%r8d, %r8d
14004ab17:     	callq	0x140078c00 <.text+0x77c00>
14004ab1c:     	movb	%r14b, 0xf0(%rsp)
14004ab24:     	movb	%bpl, 0xf1(%rsp)
14004ab2c:     	orb	%sil, %r15b
14004ab2f:     	movq	0xed1ba(%rip), %rax     # 0x140137cf0
14004ab36:     	testb	$0x1, %r15b
14004ab3a:     	jne	0x14004ac28 <.text+0x49c28>
14004ab40:     	testb	%r14b, %r14b
14004ab43:     	jne	0x14004ac28 <.text+0x49c28>
14004ab49:     	cmpq	$0x5, %rax
14004ab4d:     	jb	0x14004ad6e <.text+0x49d6e>
14004ab53:     	leaq	0x240(%rsp), %rax
14004ab5b:     	movq	%rax, 0x168(%rsp)
14004ab63:     	leaq	0x8be66(%rip), %rax     # 0x1400d69d0 <.text+0xd59d0>
14004ab6a:     	movq	%rax, 0x170(%rsp)
14004ab72:     	leaq	0x1e8(%rsp), %rcx
14004ab7a:     	movq	%rcx, 0x178(%rsp)
14004ab82:     	movq	%rax, 0x180(%rsp)
14004ab8a:     	leaq	0xf0(%rsp), %rax
14004ab92:     	movq	%rax, 0x188(%rsp)
14004ab9a:     	leaq	0x48ff(%rip), %rax      # 0x14004f4a0 <.text+0x4e4a0>
14004aba1:     	movq	%rax, 0x190(%rsp)
14004aba9:     	movq	$0x5, 0x88(%rsp)
14004abb5:     	movq	%r12, 0x90(%rsp)
14004abbd:     	movq	$0x5, 0x98(%rsp)
14004abc9:     	leaq	0xbda5e(%rip), %rax     # 0x14010862e
14004abd0:     	movq	%rax, 0xa8(%rsp)
14004abd8:     	leaq	0x168(%rsp), %rax
14004abe0:     	movq	%rax, 0xb0(%rsp)
14004abe8:     	movq	$0x0, 0x58(%rsp)
14004abf1:     	movq	%r12, 0x60(%rsp)
14004abf6:     	movq	$0x5, 0x68(%rsp)
14004abff:     	movq	$0x0, 0x70(%rsp)
14004ac08:     	movq	%rdi, 0x78(%rsp)
14004ac0d:     	movq	$0x17, 0x80(%rsp)
14004ac19:     	movabsq	$0x2c200000001, %rax    # imm = 0x2C200000001
14004ac23:     	jmp	0x14004ad35 <.text+0x49d35>
14004ac28:     	cmpq	$0x4, %rax
14004ac2c:     	jbe	0x14004ad6e <.text+0x49d6e>
14004ac32:     	movq	0xc0(%r13), %rax
14004ac39:     	movzbl	0x60(%rax), %eax
14004ac3d:     	andb	$0xf, %al
14004ac3f:     	movb	%al, 0x290(%rsp)
14004ac46:     	leaq	0x240(%rsp), %rax
14004ac4e:     	movq	%rax, 0x168(%rsp)
14004ac56:     	leaq	0x8bd73(%rip), %rax     # 0x1400d69d0 <.text+0xd59d0>
14004ac5d:     	movq	%rax, 0x170(%rsp)
14004ac65:     	leaq	0x1e8(%rsp), %rcx
14004ac6d:     	movq	%rcx, 0x178(%rsp)
14004ac75:     	movq	%rax, 0x180(%rsp)
14004ac7d:     	leaq	0xf0(%rsp), %rax
14004ac85:     	movq	%rax, 0x188(%rsp)
14004ac8d:     	leaq	0x480c(%rip), %rax      # 0x14004f4a0 <.text+0x4e4a0>
14004ac94:     	movq	%rax, 0x190(%rsp)
14004ac9c:     	leaq	0x290(%rsp), %rax
14004aca4:     	movq	%rax, 0x198(%rsp)
14004acac:     	leaq	-0x27663(%rip), %rax    # 0x140023650 <.text+0x22650>
14004acb3:     	movq	%rax, 0x1a0(%rsp)
14004acbb:     	movq	$0x5, 0x88(%rsp)
14004acc7:     	movq	%r12, 0x90(%rsp)
14004accf:     	movq	$0x5, 0x98(%rsp)
14004acdb:     	leaq	0xbd987(%rip), %rax     # 0x140108669
14004ace2:     	movq	%rax, 0xa8(%rsp)
14004acea:     	leaq	0x168(%rsp), %rax
14004acf2:     	movq	%rax, 0xb0(%rsp)
14004acfa:     	movq	$0x0, 0x58(%rsp)
14004ad03:     	movq	%r12, 0x60(%rsp)
14004ad08:     	movq	$0x5, 0x68(%rsp)
14004ad11:     	movq	$0x0, 0x70(%rsp)
14004ad1a:     	movq	%rdi, 0x78(%rsp)
14004ad1f:     	movq	$0x17, 0x80(%rsp)
14004ad2b:     	movabsq	$0x2bc00000001, %rax    # imm = 0x2BC00000001
14004ad35:     	movq	%rax, 0xa0(%rsp)
14004ad3d:     	movq	0xecd7c(%rip), %rax     # 0x140137ac0
14004ad44:     	cmpq	$0x2, %rax
14004ad48:     	leaq	0xcb7f1(%rip), %rax     # 0x140116540
14004ad4f:     	cmoveq	0xe62f1(%rip), %rax     # 0x140131048
14004ad57:     	leaq	0xcb812(%rip), %rcx     # 0x140116570
14004ad5e:     	cmoveq	0xe62da(%rip), %rcx     # 0x140131040
14004ad66:     	leaq	0x58(%rsp), %rdx
14004ad6b:     	callq	*0x20(%rax)
14004ad6e:     	cmpb	$0x1, 0xf0(%rsp)
14004ad76:     	jne	0x14004ad8a <.text+0x49d8a>
14004ad78:     	movzbl	0xf1(%rsp), %edx
14004ad80:     	leaq	0x58(%rsp), %rcx
14004ad85:     	callq	0x1400e1af0 <.text+0xe0af0>
14004ad8a:     	movq	0x2a88(%rbx), %rcx
14004ad91:     	movq	%gs:0x0, %rax
14004ad9a:     	movq	0x8(%rax), %rdx
14004ad9e:     	cmpq	0x808(%rcx), %rdx
14004ada5:     	jae	0x14004ae0f <.text+0x49e0f>
14004ada7:     	movq	0xc8(%r13), %rax
14004adae:     	movq	0xb0(%rax), %r8
14004adb5:     	movq	0x868(%rcx), %r9
14004adbc:     	cmpq	%r9, %r8
14004adbf:     	sete	%r10b
14004adc3:     	movq	0x800(%rcx), %r11
14004adca:     	shlq	$0x6, %rdx
14004adce:     	leaq	(%r11,%rdx), %rax
14004add2:     	movb	$0x2, %bl
14004add4:     	subb	%r10b, %bl
14004add7:     	movb	%bl, 0x18(%r11,%rdx)
14004addc:     	lock
14004addd:     	orl	$0x0, (%rsp)
14004ade1:     	movq	0x810(%rcx), %r10
14004ade8:     	movq	0x818(%rcx), %rcx
14004adef:     	movq	0x8(%r11,%rdx), %rdx
14004adf4:     	cmpq	%r10, %rdx
14004adf7:     	jne	0x14004ae07 <.text+0x49e07>
14004adf9:     	cmpq	%r9, %r8
14004adfc:     	jne	0x14004ae56 <.text+0x49e56>
14004adfe:     	movq	0x10(%rax), %rdx
14004ae02:     	cmpq	%rcx, %rdx
14004ae05:     	je	0x14004ae56 <.text+0x49e56>
14004ae07:     	movq	%r10, 0x8(%rax)
14004ae0b:     	movq	%rcx, 0x10(%rax)
14004ae0f:     	cmpb	$0x0, 0x122(%r13)
14004ae17:     	movl	$0x1, %eax
14004ae1c:     	jne	0x14004ae25 <.text+0x49e25>
14004ae1e:     	movl	0x120(%r13), %eax
14004ae25:     	leal	(,%rax,8), %ecx
14004ae2c:     	movabsq	$0x100000002000300, %rdx # imm = 0x100000002000300
14004ae36:     	movq	%rdx, %r8
14004ae39:     	shrq	%cl, %r8
14004ae3c:     	movzbl	0x114(%r13), %ecx
14004ae44:     	shlb	$0x3, %cl
14004ae47:     	shrq	%cl, %rdx
14004ae4a:     	cmpb	%dl, %r8b
14004ae4d:     	jbe	0x14004ae56 <.text+0x49e56>
14004ae4f:     	movb	%al, 0x114(%r13)
14004ae56:     	cmpl	$0x0, 0x1d8(%rsp)
14004ae5e:     	jns	0x14004cb8d <.text+0x4bb8d>
14004ae64:     	movzbl	0xece9d(%rip), %eax     # 0x140137d08
14004ae6b:     	cmpb	$0x2, %al
14004ae6d:     	jne	0x14004cb8d <.text+0x4bb8d>
14004ae73:     	movq	0xece86(%rip), %rax     # 0x140137d00
14004ae7a:     	cmpb	$0x1, 0x85(%rax)
14004ae81:     	jne	0x14004cb8d <.text+0x4bb8d>
14004ae87:     	movzbl	0xece8a(%rip), %eax     # 0x140137d18
14004ae8e:     	cmpb	$0x2, %al
14004ae90:     	jne	0x14004cb8d <.text+0x4bb8d>
14004ae96:     	movq	0xece73(%rip), %rax     # 0x140137d10
14004ae9d:     	movq	%gs:0x0, %rcx
14004aea6:     	movq	0x8(%rcx), %rcx
14004aeaa:     	cmpq	0x8(%rax), %rcx
14004aeae:     	jae	0x14004cb8d <.text+0x4bb8d>
14004aeb4:     	movq	(%rax), %rax
14004aeb7:     	imulq	$0x1c0, %rcx, %rcx      # imm = 0x1C0
14004aebe:     	movq	0xece3b(%rip), %rdx     # 0x140137d00
14004aec5:     	movzbl	0x82(%rdx), %r9d
14004aecd:     	movq	0x98(%rax,%rcx), %r10
14004aed5:     	movzbl	0xece1d(%rip), %edx     # 0x140137cf9
14004aedc:     	cmpb	$0x2, %dl
14004aedf:     	setne	%dl
14004aee2:     	movzbl	0xece10(%rip), %r8d     # 0x140137cfa
14004aeea:     	movzbl	0x19b(%rax,%rcx), %r11d
14004aef3:     	orb	%r9b, %r11b
14004aef6:     	jne	0x14004cb8d <.text+0x4bb8d>
14004aefc:     	movl	%r10d, %r9d
14004aeff:     	andl	$0x400, %r9d            # imm = 0x400
14004af06:     	cmpq	$0x1, %r9
14004af0a:     	movb	$0x2, %r11b
14004af0d:     	sbbb	$0x0, %r11b
14004af11:     	xorl	%r9d, %r9d
14004af14:     	testl	$0x800, %r10d           # imm = 0x800
14004af1b:     	movzbl	%r11b, %r10d
14004af1f:     	cmovel	%r9d, %r10d
14004af23:     	testb	%r10b, %r10b
14004af26:     	je	0x14004cb8d <.text+0x4bb8d>
14004af2c:     	movzbl	%r10b, %r10d
14004af30:     	cmpl	$0x1, %r10d
14004af34:     	je	0x14004af45 <.text+0x49f45>
14004af36:     	orb	%r8b, %dl
14004af39:     	movb	$0x1, %r9b
14004af3c:     	testb	$0x1, %dl
14004af3f:     	je	0x14004cb8d <.text+0x4bb8d>
14004af45:     	addq	%rcx, %rax
14004af48:     	movq	0xecdb1(%rip), %rcx     # 0x140137d00
14004af4f:     	movzwl	0x80(%rcx), %edx
14004af56:     	cmpl	$0xff, %edx
14004af5c:     	movl	$0xfe, %r8d
14004af62:     	cmovbl	%edx, %r8d
14004af66:     	testb	%r9b, %r9b
14004af69:     	cmovnel	%edx, %r8d
14004af6d:     	movl	0xc8(%rax), %eax
14004af73:     	cmpl	%r8d, %eax
14004af76:     	seta	%r8b
14004af7a:     	cmpl	%edx, %eax
14004af7c:     	seta	%dl
14004af7f:     	orb	%r8b, %dl
14004af82:     	jne	0x14004cb8d <.text+0x4bb8d>
14004af88:     	movl	%eax, %eax
14004af8a:     	movq	0x70(%rcx), %rdx
14004af8e:     	leaq	(%rdx,%rax,8), %rax
14004af92:     	movq	%rax, %r8
14004af95:     	shrq	$0x34, %r8
14004af99:     	jne	0x14004e7d1 <.text+0x4d7d1>
14004af9f:     	testb	$0x7, %dl
14004afa2:     	jne	0x14004cb8d <.text+0x4bb8d>
14004afa8:     	leaq	0x8(%rax), %rdx
14004afac:     	cmpq	0x28(%rcx), %rdx
14004afb0:     	ja	0x14004cb8d <.text+0x4bb8d>
14004afb6:     	addq	0x20(%rcx), %rax
14004afba:     	shlq	$0x10, %rax
14004afbe:     	je	0x14004cb8d <.text+0x4bb8d>
14004afc4:     	sarq	$0x10, %rax
14004afc8:     	movabsq	$0x4000000000000000, %rcx # imm = 0x4000000000000000
14004afd2:     	lock
14004afd3:     	orq	%rcx, (%rax)
14004afd6:     	jmp	0x14004cb8d <.text+0x4bb8d>
14004afdb:     	leaq	0x2ae8(%rbx), %rcx
14004afe2:     	movq	%r13, %rdx
14004afe5:     	movb	$0x1, %r8b
14004afe8:     	movl	%r12d, %r9d
14004afeb:     	callq	0x140078c00 <.text+0x77c00>
14004aff0:     	movq	0xc0(%r13), %rax
14004aff7:     	testb	$0x1, 0x61(%rax)
14004affb:     	leaq	0xbce92(%rip), %rdi     # 0x140107e94
14004b002:     	jne	0x14004b0fd <.text+0x4a0fd>
14004b008:     	movl	$0x1, %eax
14004b00d:     	lock
14004b00e:     	xaddl	%eax, 0xec963(%rip)     # 0x140137978
14004b015:     	testl	%eax, %eax
14004b017:     	leaq	0xbce8e(%rip), %r12     # 0x140107eac
14004b01e:     	jne	0x14004b0f8 <.text+0x4a0f8>
14004b024:     	movq	0xeccc5(%rip), %rax     # 0x140137cf0
14004b02b:     	cmpq	$0x2, %rax
14004b02f:     	jb	0x14004b0f8 <.text+0x4a0f8>
14004b035:     	movq	$0x2, 0x88(%rsp)
14004b041:     	leaq	0xcae84(%rip), %rax     # 0x140115ecc
14004b048:     	movq	%rax, 0x90(%rsp)
14004b050:     	movq	$0x6, 0x98(%rsp)
14004b05c:     	leaq	0xcae6f(%rip), %rcx     # 0x140115ed2
14004b063:     	movq	%rcx, 0xa8(%rsp)
14004b06b:     	movq	$0xdf, 0xb0(%rsp)
14004b077:     	movq	$0x0, 0x58(%rsp)
14004b080:     	movq	%rax, 0x60(%rsp)
14004b085:     	movq	$0x6, 0x68(%rsp)
14004b08e:     	movq	$0x0, 0x70(%rsp)
14004b097:     	leaq	0xcae15(%rip), %rax     # 0x140115eb3
14004b09e:     	movq	%rax, 0x78(%rsp)
14004b0a3:     	movq	$0x18, 0x80(%rsp)
14004b0af:     	movabsq	$0x35300000001, %rax    # imm = 0x35300000001
14004b0b9:     	movq	%rax, 0xa0(%rsp)
14004b0c1:     	movq	0xec9f8(%rip), %rax     # 0x140137ac0
14004b0c8:     	cmpq	$0x2, %rax
14004b0cc:     	movq	0xe5f75(%rip), %rax     # 0x140131048
14004b0d3:     	leaq	0xcb466(%rip), %rcx     # 0x140116540
14004b0da:     	cmovneq	%rcx, %rax
14004b0de:     	movq	0xe5f5b(%rip), %rcx     # 0x140131040
14004b0e5:     	leaq	0xcb484(%rip), %rdx     # 0x140116570
14004b0ec:     	cmovneq	%rdx, %rcx
14004b0f0:     	leaq	0x58(%rsp), %rdx
14004b0f5:     	callq	*0x20(%rax)
14004b0f8:     	jmp	0x14004ab1c <.text+0x49b1c>
14004b0fd:     	leaq	0xbcda8(%rip), %r12     # 0x140107eac
14004b104:     	jmp	0x14004ab1c <.text+0x49b1c>
14004b109:     	movb	$0x2, %cl
14004b10b:     	cmpl	$0xc0010000, %r10d      # imm = 0xC0010000
14004b112:     	jne	0x14004b17e <.text+0x4a17e>
14004b114:     	leal	0x3fff0000(%rdi), %r8d
14004b11b:     	leaq	0xd3486(%rip), %r10     # 0x14011e5a8
14004b122:     	movl	%r8d, %ecx
14004b125:     	shrl	$0x2, %ecx
14004b128:     	addq	(%r10), %rcx
14004b12b:     	andq	%rax, %rcx
14004b12e:     	cmpq	$0x2000, %rcx           # imm = 0x2000
14004b135:     	jae	0x14004ea8c <.text+0x4da8c>
14004b13b:     	testq	%rdx, %rdx
14004b13e:     	setne	%r10b
14004b142:     	addb	%r8b, %r8b
14004b145:     	andb	$0x6, %r8b
14004b149:     	orb	%r10b, %r8b
14004b14c:     	movzbl	(%r9,%rcx), %ecx
14004b151:     	movzbl	%r8b, %r8d
14004b155:     	btl	%r8d, %ecx
14004b159:     	setb	%cl
14004b15c:     	cmpl	$0x2000, %edi           # imm = 0x2000
14004b162:     	jae	0x14004b16d <.text+0x4a16d>
14004b164:     	leaq	0xd341d(%rip), %r9      # 0x14011e588
14004b16b:     	jmp	0x14004b1ad <.text+0x4a1ad>
14004b16d:     	leal	0x40000000(%rdi), %r8d
14004b174:     	movl	%edi, %r10d
14004b177:     	andl	$0xffffe000, %r10d      # imm = 0xFFFFE000
14004b17e:     	cmpl	$0xc0000000, %r10d      # imm = 0xC0000000
14004b185:     	jne	0x14004b193 <.text+0x4a193>
14004b187:     	leaq	0xd340a(%rip), %r9      # 0x14011e598
14004b18e:     	movl	%r8d, %edi
14004b191:     	jmp	0x14004b1ad <.text+0x4a1ad>
14004b193:     	cmpl	$0xc0010000, %r10d      # imm = 0xC0010000
14004b19a:     	jne	0x140047ead <.text+0x46ead>
14004b1a0:     	addl	$0x3fff0000, %edi       # imm = 0x3FFF0000
14004b1a6:     	leaq	0xd33fb(%rip), %r9      # 0x14011e5a8
14004b1ad:     	cmpb	$0x1, %cl
14004b1b0:     	jne	0x140047ead <.text+0x46ead>
14004b1b6:     	testq	%rdx, %rdx
14004b1b9:     	setne	%sil
14004b1bd:     	movl	%edi, %r8d
14004b1c0:     	shrl	$0x2, %r8d
14004b1c4:     	addq	(%r9), %r8
14004b1c7:     	andq	%rax, %r8
14004b1ca:     	movb	$0x0, 0x168(%rsp)
14004b1d2:     	movq	0x1d8(%rsp), %rax
14004b1da:     	addq	0xd0(%rax), %r8
14004b1e1:     	jb	0x14004e7eb <.text+0x4d7eb>
14004b1e7:     	movq	%r8, %rax
14004b1ea:     	shrq	$0x34, %rax
14004b1ee:     	jne	0x14004e7d1 <.text+0x4d7d1>
14004b1f4:     	movq	$0x1, 0x20(%rsp)
14004b1fd:     	leaq	0x58(%rsp), %rcx
14004b202:     	leaq	0x168(%rsp), %r9
14004b20a:     	movq	%rbp, %rdx
14004b20d:     	callq	0x1400807d0 <.text+0x7f7d0>
14004b212:     	movl	0x58(%rsp), %eax
14004b216:     	cmpl	$-0x1, %eax
14004b219:     	je	0x14004b4b4 <.text+0x4a4b4>
14004b21f:     	movzbl	0x5c(%rsp), %ecx
14004b224:     	movzbl	0x5f(%rsp), %edx
14004b229:     	shll	$0x10, %edx
14004b22c:     	movzwl	0x5d(%rsp), %r9d
14004b232:     	orl	%edx, %r9d
14004b235:     	jmp	0x140048e66 <.text+0x47e66>
14004b23a:     	movb	$0x9, %r12b
14004b23d:     	jmp	0x140047eeb <.text+0x46eeb>
14004b242:     	cmpq	%r9, %rax
14004b245:     	setne	0x30(%rsp)
14004b24a:     	movq	%r9, 0x28(%rsp)
14004b24f:     	movb	%cl, 0x20(%rsp)
14004b253:     	leaq	0x168(%rsp), %rcx
14004b25b:     	movq	%r13, %r8
14004b25e:     	movq	%r12, %r9
14004b261:     	callq	0x1400dc2b0 <.text+0xdb2b0>
14004b266:     	jmp	0x14004bf6b <.text+0x4af6b>
14004b26b:     	cmpb	%cl, %bpl
14004b26e:     	jne	0x14004bf4b <.text+0x4af4b>
14004b274:     	cmpq	%r9, %rax
14004b277:     	je	0x14004985b <.text+0x4885b>
14004b27d:     	movb	$0x1, 0x20(%rsp)
14004b282:     	leaq	0x168(%rsp), %rcx
14004b28a:     	movq	%rdx, %r13
14004b28d:     	movq	%r12, %r8
14004b290:     	callq	0x1400db390 <.text+0xda390>
14004b295:     	movzbl	0x168(%rsp), %eax
14004b29d:     	cmpb	$-0x1, %al
14004b29f:     	movq	0x1d8(%rsp), %r8
14004b2a7:     	jne	0x14004bf7f <.text+0x4af7f>
14004b2ad:     	leaq	0x168(%rsp), %rcx
14004b2b5:     	movq	%r13, %rdx
14004b2b8:     	movq	%r12, %r8
14004b2bb:     	movl	%ebp, %r9d
14004b2be:     	callq	0x1400d6b90 <.text+0xd5b90>
14004b2c3:     	jmp	0x14004bf6b <.text+0x4af6b>
14004b2c8:     	xorl	%r15d, %r15d
14004b2cb:     	jmp	0x1400497c5 <.text+0x487c5>
14004b2d0:     	movl	0x60(%r13), %edx
14004b2d4:     	shrl	$0xc, %edx
14004b2d7:     	testb	$0x1, %dl
14004b2da:     	jne	0x14004ca3f <.text+0x4ba3f>
14004b2e0:     	decb	%cl
14004b2e2:     	movb	%cl, 0x2b13(%rbx)
14004b2e8:     	movq	0xc8(%r14), %rcx
14004b2ef:     	movl	$0x80000301, %edx       # imm = 0x80000301
14004b2f4:     	addq	$-0xff, %rdx
14004b2fb:     	movq	%rdx, 0xa8(%rcx)
14004b302:     	movq	$0x1, 0xb0(%rax)
14004b30d:     	movl	0xc(%rcx), %eax
14004b310:     	testl	$0x100000, %eax         # imm = 0x100000
14004b315:     	jne	0x14004ca3f <.text+0x4ba3f>
14004b31b:     	orl	$0x100000, %eax         # imm = 0x100000
14004b320:     	movl	%eax, 0xc(%rcx)
14004b323:     	andl	$0x1ffe, 0x110(%r14)    # imm = 0x1FFE
14004b32e:     	jmp	0x14004ca3f <.text+0x4ba3f>
14004b333:     	movb	$0xa, %al
14004b335:     	jmp	0x14004bfb8 <.text+0x4afb8>
14004b33a:     	movb	$0x6, %r12b
14004b33d:     	jmp	0x140047eeb <.text+0x46eeb>
14004b342:     	movb	$0x2, %r12b
14004b345:     	movq	0x1d8(%rsp), %rax
14004b34d:     	cmpq	$0x0, 0xb0(%rax)
14004b355:     	jne	0x140047eeb <.text+0x46eeb>
14004b35b:     	leaq	0x680(%rbx), %rdi
14004b362:     	movb	$0xe, %r12b
14004b365:     	movb	$0x2, %al
14004b367:     	movb	$0x1, %cl
14004b369:     	jmp	0x140047eff <.text+0x46eff>
14004b36e:     	movb	$0x5, %r12b
14004b371:     	jmp	0x140047eeb <.text+0x46eeb>
14004b376:     	movb	%bpl, 0xf0(%rsp)
14004b37e:     	movzbl	%bpl, %ecx
14004b382:     	addq	%r14, %rcx
14004b385:     	addq	$-0x301, %rcx           # imm = 0xFCFF
14004b38c:     	movq	%rcx, 0xa8(%rax)
14004b393:     	xorl	%eax, %eax
14004b395:     	movq	%rdi, %r13
14004b398:     	cmpb	$-0x1, 0x121(%rdi)
14004b39f:     	setne	%al
14004b3a2:     	andl	$0x1ff7, 0x110(%rdi,%rax,8) # imm = 0x1FF7
14004b3ad:     	movq	0xec93c(%rip), %rax     # 0x140137cf0
14004b3b4:     	cmpq	$0x4, %rax
14004b3b8:     	jbe	0x14004b4ac <.text+0x4a4ac>
14004b3be:     	leaq	0xf0(%rsp), %rax
14004b3c6:     	movq	%rax, 0x168(%rsp)
14004b3ce:     	leaq	-0xd3b5(%rip), %rax     # 0x14003e020 <.text+0x3d020>
14004b3d5:     	movq	%rax, 0x170(%rsp)
14004b3dd:     	movq	$0x5, 0x88(%rsp)
14004b3e9:     	leaq	0xcaadc(%rip), %rax     # 0x140115ecc
14004b3f0:     	movq	%rax, 0x90(%rsp)
14004b3f8:     	movq	$0x6, 0x98(%rsp)
14004b404:     	leaq	0xcac41(%rip), %rcx     # 0x14011604c
14004b40b:     	movq	%rcx, 0xa8(%rsp)
14004b413:     	leaq	0x168(%rsp), %rcx
14004b41b:     	movq	%rcx, 0xb0(%rsp)
14004b423:     	movq	$0x0, 0x58(%rsp)
14004b42c:     	movq	%rax, 0x60(%rsp)
14004b431:     	movq	$0x6, 0x68(%rsp)
14004b43a:     	movq	$0x0, 0x70(%rsp)
14004b443:     	leaq	0xcaa69(%rip), %rax     # 0x140115eb3
14004b44a:     	movq	%rax, 0x78(%rsp)
14004b44f:     	movq	$0x18, 0x80(%rsp)
14004b45b:     	movabsq	$0x1ab00000001, %rax    # imm = 0x1AB00000001
14004b465:     	movq	%rax, 0xa0(%rsp)
14004b46d:     	movq	0xec64c(%rip), %rax     # 0x140137ac0
14004b474:     	cmpq	$0x2, %rax
14004b478:     	movq	0xe5bc9(%rip), %rax     # 0x140131048
14004b47f:     	leaq	0xcb0ba(%rip), %rcx     # 0x140116540
14004b486:     	cmovneq	%rcx, %rax
14004b48a:     	movq	0xe5baf(%rip), %rcx     # 0x140131040
14004b491:     	leaq	0xcb0d8(%rip), %rdx     # 0x140116570
14004b498:     	cmovneq	%rdx, %rcx
14004b49c:     	leaq	0x58(%rsp), %rdx
14004b4a1:     	callq	*0x20(%rax)
14004b4a4:     	movzbl	0xf0(%rsp), %ebp
14004b4ac:     	movb	$0x1, %r14b
14004b4af:     	jmp	0x14004aafc <.text+0x49afc>
14004b4b4:     	addb	%dil, %dil
14004b4b7:     	andb	$0x6, %dil
14004b4bb:     	orb	%sil, %dil
14004b4be:     	movzbl	0x168(%rsp), %eax
14004b4c6:     	movzbl	%dil, %ecx
14004b4ca:     	btl	%ecx, %eax
14004b4cd:     	jae	0x140047eeb <.text+0x46eeb>
14004b4d3:     	jmp	0x140047ead <.text+0x46ead>
14004b4d8:     	movl	0x237(%rsp), %eax
14004b4df:     	movl	%eax, 0x247(%rsp)
14004b4e6:     	movq	0x230(%rsp), %rax
14004b4ee:     	movq	%rax, 0x240(%rsp)
14004b4f6:     	movb	%r13b, 0x24b(%rsp)
14004b4fe:     	movl	%r14d, 0x24c(%rsp)
14004b506:     	movq	0x50(%rsp), %r13
14004b50b:     	movq	0xc0(%r13), %rdx
14004b512:     	movq	0xc8(%r13), %r8
14004b519:     	leaq	0x240(%rsp), %rax
14004b521:     	movq	%rax, 0x20(%rsp)
14004b526:     	leaq	0x58(%rsp), %rcx
14004b52b:     	movq	%rbp, %r9
14004b52e:     	callq	0x140056010 <.text+0x55010>
14004b533:     	cmpb	$0x2, 0xc1(%rsp)
14004b53b:     	je	0x14004b92b <.text+0x4a92b>
14004b541:     	movq	0x58(%rsp), %r9
14004b546:     	movq	0x70(%rsp), %rcx
14004b54b:     	movzbl	0xc0(%rsp), %edx
14004b553:     	movq	%r13, %r8
14004b556:     	callq	0x14003fd40 <.text+0x3ed40>
14004b55b:     	testb	%al, %al
14004b55d:     	je	0x14004d822 <.text+0x4c822>
14004b563:     	movl	$0x80000301, %eax       # imm = 0x80000301
14004b568:     	movq	%rax, 0x150(%rsp)
14004b570:     	movq	$0x0, 0x158(%rsp)
14004b57c:     	jmp	0x14004d822 <.text+0x4c822>
14004b581:     	movq	%rbx, %rcx
14004b584:     	movq	0x50(%rsp), %r13
14004b589:     	movq	%r13, %rdx
14004b58c:     	callq	0x14008bc90 <.text+0x8ac90>
14004b591:     	xorl	%esi, %esi
14004b593:     	jmp	0x14004daf2 <.text+0x4caf2>
14004b598:     	movl	0x237(%rsp), %eax
14004b59f:     	movl	%eax, 0x2df(%rsp)
14004b5a6:     	movq	0x230(%rsp), %rax
14004b5ae:     	movq	%rax, 0x2d8(%rsp)
14004b5b6:     	movb	%r13b, 0x2e3(%rsp)
14004b5be:     	movl	%r14d, 0x2e4(%rsp)
14004b5c6:     	movq	0x50(%rsp), %r13
14004b5cb:     	movq	0xc0(%r13), %rdx
14004b5d2:     	movq	0xc8(%r13), %r8
14004b5d9:     	leaq	0x2d8(%rsp), %rax
14004b5e1:     	movq	%rax, 0x20(%rsp)
14004b5e6:     	leaq	0x168(%rsp), %rcx
14004b5ee:     	movq	%rbp, %r9
14004b5f1:     	callq	0x140056010 <.text+0x55010>
14004b5f6:     	cmpb	$0x2, 0x1d1(%rsp)
14004b5fe:     	jne	0x14004c065 <.text+0x4b065>
14004b604:     	movq	0x198(%rsp), %rax
14004b60c:     	movq	%rax, 0x120(%rsp)
14004b614:     	movq	0x190(%rsp), %rax
14004b61c:     	movq	%rax, 0x118(%rsp)
14004b624:     	movq	0x188(%rsp), %rax
14004b62c:     	movq	%rax, 0x110(%rsp)
14004b634:     	movq	0x180(%rsp), %rax
14004b63c:     	movq	%rax, 0x108(%rsp)
14004b644:     	movq	0x178(%rsp), %rax
14004b64c:     	movq	%rax, 0x100(%rsp)
14004b654:     	movq	0x168(%rsp), %rcx
14004b65c:     	movq	0x170(%rsp), %rax
14004b664:     	movq	%rax, 0xf8(%rsp)
14004b66c:     	movq	%rcx, 0xf0(%rsp)
14004b674:     	subq	$0x4, %rcx
14004b678:     	movl	$0x5, %eax
14004b67d:     	cmovaeq	%rcx, %rax
14004b681:     	testq	%rax, %rax
14004b684:     	je	0x14004c03b <.text+0x4b03b>
14004b68a:     	cmpq	$0x11, %rax
14004b68e:     	je	0x14004bdd0 <.text+0x4add0>
14004b694:     	jmp	0x14004c631 <.text+0x4b631>
14004b699:     	movl	0x237(%rsp), %eax
14004b6a0:     	movl	%eax, 0x247(%rsp)
14004b6a7:     	movq	0x230(%rsp), %rax
14004b6af:     	movq	%rax, 0x240(%rsp)
14004b6b7:     	movb	%r13b, 0x24b(%rsp)
14004b6bf:     	movl	%r14d, 0x24c(%rsp)
14004b6c7:     	movq	0x50(%rsp), %r15
14004b6cc:     	movq	0xc0(%r15), %rdx
14004b6d3:     	movq	0xc8(%r15), %r8
14004b6da:     	leaq	0x240(%rsp), %rax
14004b6e2:     	movq	%rax, 0x20(%rsp)
14004b6e7:     	leaq	0x58(%rsp), %rcx
14004b6ec:     	movq	%rbp, %r9
14004b6ef:     	callq	0x140056010 <.text+0x55010>
14004b6f4:     	cmpb	$0x2, 0xc1(%rsp)
14004b6fc:     	jne	0x14004c0c3 <.text+0x4b0c3>
14004b702:     	movq	0x88(%rsp), %rax
14004b70a:     	movq	%rax, 0x120(%rsp)
14004b712:     	movq	0x80(%rsp), %rax
14004b71a:     	movq	%rax, 0x118(%rsp)
14004b722:     	movq	0x78(%rsp), %rax
14004b727:     	movq	%rax, 0x110(%rsp)
14004b72f:     	movq	0x70(%rsp), %rax
14004b734:     	movq	%rax, 0x108(%rsp)
14004b73c:     	movq	0x68(%rsp), %rax
14004b741:     	movq	%rax, 0x100(%rsp)
14004b749:     	movq	0x58(%rsp), %rcx
14004b74e:     	movq	0x60(%rsp), %rax
14004b753:     	movq	%rax, 0xf8(%rsp)
14004b75b:     	movq	%rcx, 0xf0(%rsp)
14004b763:     	subq	$0x4, %rcx
14004b767:     	movl	$0x5, %eax
14004b76c:     	cmovaeq	%rcx, %rax
14004b770:     	testq	%rax, %rax
14004b773:     	je	0x14004c74c <.text+0x4b74c>
14004b779:     	cmpq	$0x11, %rax
14004b77d:     	movq	0x50(%rsp), %r13
14004b782:     	je	0x14004b9a8 <.text+0x4a9a8>
14004b788:     	jmp	0x14004b9b6 <.text+0x4a9b6>
14004b78d:     	movq	0xec55c(%rip), %rax     # 0x140137cf0
14004b794:     	cmpq	$0x4, %rax
14004b798:     	jbe	0x14004b85b <.text+0x4a85b>
14004b79e:     	movq	$0x5, 0x88(%rsp)
14004b7aa:     	leaq	0xbdb94(%rip), %rax     # 0x140109345
14004b7b1:     	movq	%rax, 0x90(%rsp)
14004b7b9:     	movq	$0xc, 0x98(%rsp)
14004b7c5:     	leaq	0xbdbfc(%rip), %rcx     # 0x1401093c8
14004b7cc:     	movq	%rcx, 0xa8(%rsp)
14004b7d4:     	movq	$0x8b, 0xb0(%rsp)
14004b7e0:     	movq	$0x0, 0x58(%rsp)
14004b7e9:     	movq	%rax, 0x60(%rsp)
14004b7ee:     	movq	$0xc, 0x68(%rsp)
14004b7f7:     	movq	$0x0, 0x70(%rsp)
14004b800:     	leaq	0xbdb24(%rip), %rax     # 0x14010932b
14004b807:     	movq	%rax, 0x78(%rsp)
14004b80c:     	movq	$0x19, 0x80(%rsp)
14004b818:     	movabsq	$0xa500000001, %rax     # imm = 0xA500000001
14004b822:     	movq	%rax, 0xa0(%rsp)
14004b82a:     	movq	0xec28f(%rip), %rax     # 0x140137ac0
14004b831:     	cmpq	$0x2, %rax
14004b835:     	leaq	0xcad04(%rip), %rax     # 0x140116540
14004b83c:     	cmoveq	0xe5804(%rip), %rax     # 0x140131048
14004b844:     	leaq	0xcad25(%rip), %rcx     # 0x140116570
14004b84b:     	cmoveq	0xe57ed(%rip), %rcx     # 0x140131040
14004b853:     	leaq	0x58(%rsp), %rdx
14004b858:     	callq	*0x20(%rax)
14004b85b:     	movb	$0x1, 0x2b11(%rbx)
14004b862:     	xorl	%esi, %esi
14004b864:     	movq	0x50(%rsp), %r13
14004b869:     	jmp	0x14004daf2 <.text+0x4caf2>
14004b86e:     	leaq	-0x84(%r15), %rcx
14004b875:     	cmpq	$0x3, %rcx
14004b879:     	jae	0x14004c198 <.text+0x4b198>
14004b87f:     	shll	$0x3, %ecx
14004b882:     	movl	$0x60302, %eax          # imm = 0x60302
14004b887:     	shrl	%cl, %eax
14004b889:     	movb	%al, 0x240(%rsp)
14004b890:     	movzbl	0x140f(%rbx), %ecx
14004b897:     	movb	$0x2, %al
14004b899:     	cmpq	$0xff, %rcx
14004b8a0:     	movq	0x50(%rsp), %r13
14004b8a5:     	je	0x14004b8eb <.text+0x4a8eb>
14004b8a7:     	leaq	(%rcx,%rcx,2), %rcx
14004b8ab:     	shll	$0x7, %ecx
14004b8ae:     	movzbl	0x8b(%rbx,%rcx), %edx
14004b8b6:     	cmpb	$0x2, %dl
14004b8b9:     	je	0x14004b8eb <.text+0x4a8eb>
14004b8bb:     	addq	%rbx, %rcx
14004b8be:     	movl	0x8c(%rcx), %eax
14004b8c4:     	movl	0x87(%rcx), %r8d
14004b8cb:     	movl	%r8d, 0x16f(%rsp)
14004b8d3:     	movq	0x80(%rcx), %rcx
14004b8da:     	movq	%rcx, 0x168(%rsp)
14004b8e2:     	movl	%eax, 0x174(%rsp)
14004b8e9:     	movl	%edx, %eax
14004b8eb:     	movb	%al, 0x173(%rsp)
14004b8f2:     	movq	0xc0(%r13), %rdx
14004b8f9:     	movq	0xc8(%r13), %r8
14004b900:     	leaq	0x168(%rsp), %rax
14004b908:     	movq	%rax, 0x20(%rsp)
14004b90d:     	leaq	0x58(%rsp), %rsi
14004b912:     	movq	%rsi, %rcx
14004b915:     	movq	%rbp, %r9
14004b918:     	callq	0x140056010 <.text+0x55010>
14004b91d:     	cmpb	$0x2, 0xc1(%rsp)
14004b925:     	jne	0x14004cbed <.text+0x4bbed>
14004b92b:     	movq	0x88(%rsp), %rax
14004b933:     	movq	%rax, 0x120(%rsp)
14004b93b:     	movq	0x80(%rsp), %rax
14004b943:     	movq	%rax, 0x118(%rsp)
14004b94b:     	movq	0x78(%rsp), %rax
14004b950:     	movq	%rax, 0x110(%rsp)
14004b958:     	movq	0x70(%rsp), %rax
14004b95d:     	movq	%rax, 0x108(%rsp)
14004b965:     	movq	0x68(%rsp), %rax
14004b96a:     	movq	%rax, 0x100(%rsp)
14004b972:     	movq	0x58(%rsp), %rcx
14004b977:     	movq	0x60(%rsp), %rax
14004b97c:     	movq	%rax, 0xf8(%rsp)
14004b984:     	movq	%rcx, 0xf0(%rsp)
14004b98c:     	subq	$0x4, %rcx
14004b990:     	movl	$0x5, %eax
14004b995:     	cmovaeq	%rcx, %rax
14004b999:     	testq	%rax, %rax
14004b99c:     	je	0x14004c03b <.text+0x4b03b>
14004b9a2:     	cmpq	$0x11, %rax
14004b9a6:     	jne	0x14004b9b6 <.text+0x4a9b6>
14004b9a8:     	cmpl	$0x1e, 0xf8(%rsp)
14004b9b0:     	je	0x14004bdde <.text+0x4adde>
14004b9b6:     	movq	0xec333(%rip), %rax     # 0x140137cf0
14004b9bd:     	movb	$0x1, %sil
14004b9c0:     	testq	%rax, %rax
14004b9c3:     	je	0x14004daf2 <.text+0x4caf2>
14004b9c9:     	movl	$0x578, %eax            # imm = 0x578
14004b9ce:     	addq	0xc8(%r13), %rax
14004b9d5:     	movq	%rax, 0x1e8(%rsp)
14004b9dd:     	leaq	-0x28e94(%rip), %rax    # 0x140022b50 <.text+0x21b50>
14004b9e4:     	movq	%rax, 0x1f0(%rsp)
14004b9ec:     	leaq	0xf0(%rsp), %rax
14004b9f4:     	movq	%rax, 0x1f8(%rsp)
14004b9fc:     	leaq	-0x98e3(%rip), %rax     # 0x140042120 <.text+0x41120>
14004ba03:     	movq	%rax, 0x200(%rsp)
14004ba0b:     	movq	$0x1, 0x198(%rsp)
14004ba17:     	leaq	0xbc5dc(%rip), %rax     # 0x140107ffa
14004ba1e:     	movq	%rax, 0x1a0(%rsp)
14004ba26:     	movq	$0x12, 0x1a8(%rsp)
14004ba32:     	leaq	0xbc56f(%rip), %rcx     # 0x140107fa8
14004ba39:     	movq	%rcx, 0x1b8(%rsp)
14004ba41:     	leaq	0x1e8(%rsp), %rcx
14004ba49:     	movq	%rcx, 0x1c0(%rsp)
14004ba51:     	movq	$0x0, 0x168(%rsp)
14004ba5d:     	movq	%rax, 0x170(%rsp)
14004ba65:     	movq	$0x12, 0x178(%rsp)
14004ba71:     	movq	$0x0, 0x180(%rsp)
14004ba7d:     	leaq	0xbc556(%rip), %rax     # 0x140107fda
14004ba84:     	movq	%rax, 0x188(%rsp)
14004ba8c:     	movq	$0x1f, 0x190(%rsp)
14004ba98:     	movabsq	$0x3a00000001, %rax     # imm = 0x3A00000001
14004baa2:     	movq	%rax, 0x1b0(%rsp)
14004baaa:     	movq	0xec00f(%rip), %rax     # 0x140137ac0
14004bab1:     	cmpq	$0x2, %rax
14004bab5:     	leaq	0xcaa84(%rip), %rax     # 0x140116540
14004babc:     	cmoveq	0xe5584(%rip), %rax     # 0x140131048
14004bac4:     	leaq	0xcaaa5(%rip), %rcx     # 0x140116570
14004bacb:     	cmoveq	0xe556d(%rip), %rcx     # 0x140131040
14004bad3:     	leaq	0x168(%rsp), %rdx
14004badb:     	callq	*0x20(%rax)
14004bade:     	jmp	0x14004daf2 <.text+0x4caf2>
14004bae3:     	cmpb	$0x2, %r13b
14004bae7:     	jne	0x14004c2c9 <.text+0x4b2c9>
14004baed:     	movl	%r12d, %r14d
14004baf0:     	movq	0x50(%rsp), %r13
14004baf5:     	movq	0xc8(%r13), %rax
14004bafc:     	movq	0x80(%rax), %r12
14004bb03:     	movq	%r12, %rcx
14004bb06:     	shrq	$0x34, %rcx
14004bb0a:     	jne	0x14004cc1c <.text+0x4bc1c>
14004bb10:     	movq	0x78(%rax), %r13
14004bb14:     	movq	%r12, 0x2d8(%rsp)
14004bb1c:     	leaq	0x1e8(%rsp), %rcx
14004bb24:     	movq	%rbp, %rdx
14004bb27:     	movq	%r12, %r8
14004bb2a:     	movq	%r13, %r9
14004bb2d:     	callq	0x1400a45e0 <.text+0xa35e0>
14004bb32:     	cmpb	$-0x1, 0x1e8(%rsp)
14004bb3a:     	je	0x14004d427 <.text+0x4c427>
14004bb40:     	movq	0x218(%rsp), %rax
14004bb48:     	movq	%rax, 0x198(%rsp)
14004bb50:     	movq	0x210(%rsp), %rax
14004bb58:     	movq	%rax, 0x190(%rsp)
14004bb60:     	movq	0x208(%rsp), %rax
14004bb68:     	movq	%rax, 0x188(%rsp)
14004bb70:     	movq	0x200(%rsp), %rax
14004bb78:     	movq	%rax, 0x180(%rsp)
14004bb80:     	movq	0x1f8(%rsp), %rax
14004bb88:     	movq	%rax, 0x178(%rsp)
14004bb90:     	movq	0x1e8(%rsp), %rax
14004bb98:     	movq	0x1f0(%rsp), %rcx
14004bba0:     	movq	%rcx, 0x170(%rsp)
14004bba8:     	movq	%rax, 0x168(%rsp)
14004bbb0:     	movq	0xec139(%rip), %rax     # 0x140137cf0
14004bbb7:     	testq	%rax, %rax
14004bbba:     	je	0x14004bcbf <.text+0x4acbf>
14004bbc0:     	leaq	0x2d8(%rsp), %rax
14004bbc8:     	movq	%rax, 0xf0(%rsp)
14004bbd0:     	leaq	-0x37b57(%rip), %rax    # 0x140014080 <.text+0x13080>
14004bbd7:     	movq	%rax, 0xf8(%rsp)
14004bbdf:     	leaq	0x168(%rsp), %rax
14004bbe7:     	movq	%rax, 0x100(%rsp)
14004bbef:     	leaq	0x621ba(%rip), %rax     # 0x1400addb0 <.text+0xacdb0>
14004bbf6:     	movq	%rax, 0x108(%rsp)
14004bbfe:     	movq	$0x1, 0x88(%rsp)
14004bc0a:     	leaq	0xbc5a2(%rip), %rax     # 0x1401081b3
14004bc11:     	movq	%rax, 0x90(%rsp)
14004bc19:     	movq	$0xa, 0x98(%rsp)
14004bc25:     	leaq	0xbc63e(%rip), %rcx     # 0x14010826a
14004bc2c:     	movq	%rcx, 0xa8(%rsp)
14004bc34:     	leaq	0xf0(%rsp), %rcx
14004bc3c:     	movq	%rcx, 0xb0(%rsp)
14004bc44:     	movq	$0x0, 0x58(%rsp)
14004bc4d:     	movq	%rax, 0x60(%rsp)
14004bc52:     	movq	$0xa, 0x68(%rsp)
14004bc5b:     	movq	$0x0, 0x70(%rsp)
14004bc64:     	leaq	0xbc530(%rip), %rax     # 0x14010819b
14004bc6b:     	movq	%rax, 0x78(%rsp)
14004bc70:     	movq	$0x17, 0x80(%rsp)
14004bc7c:     	movabsq	$0x3a00000001, %rax     # imm = 0x3A00000001
14004bc86:     	movq	%rax, 0xa0(%rsp)
14004bc8e:     	movq	0xebe2b(%rip), %rax     # 0x140137ac0
14004bc95:     	cmpq	$0x2, %rax
14004bc99:     	leaq	0xca8a0(%rip), %rax     # 0x140116540
14004bca0:     	cmoveq	0xe53a0(%rip), %rax     # 0x140131048
14004bca8:     	leaq	0xca8c1(%rip), %rcx     # 0x140116570
14004bcaf:     	cmoveq	0xe5389(%rip), %rcx     # 0x140131040
14004bcb7:     	leaq	0x58(%rsp), %rdx
14004bcbc:     	callq	*0x20(%rax)
14004bcbf:     	movb	$0x1, %sil
14004bcc2:     	movq	0x50(%rsp), %r13
14004bcc7:     	movl	%r14d, %r12d
14004bcca:     	jmp	0x14004daf2 <.text+0x4caf2>
14004bccf:     	movl	0x237(%rsp), %eax
14004bcd6:     	movl	%eax, 0x2bf(%rsp)
14004bcdd:     	movq	0x230(%rsp), %rax
14004bce5:     	movq	%rax, 0x2b8(%rsp)
14004bced:     	movb	%r13b, 0x2c3(%rsp)
14004bcf5:     	movl	%r14d, 0x2c4(%rsp)
14004bcfd:     	movq	0x50(%rsp), %rdi
14004bd02:     	movq	0xc0(%rdi), %rdx
14004bd09:     	movq	0xc8(%rdi), %r8
14004bd10:     	leaq	0x2b8(%rsp), %rax
14004bd18:     	movq	%rax, 0x20(%rsp)
14004bd1d:     	leaq	0x168(%rsp), %rcx
14004bd25:     	movq	%rbp, %r9
14004bd28:     	callq	0x140056010 <.text+0x55010>
14004bd2d:     	cmpb	$0x2, 0x1d1(%rsp)
14004bd35:     	jne	0x14004c3d8 <.text+0x4b3d8>
14004bd3b:     	movq	0x198(%rsp), %rax
14004bd43:     	movq	%rax, 0x120(%rsp)
14004bd4b:     	movq	0x190(%rsp), %rax
14004bd53:     	movq	%rax, 0x118(%rsp)
14004bd5b:     	movq	0x188(%rsp), %rax
14004bd63:     	movq	%rax, 0x110(%rsp)
14004bd6b:     	movq	0x180(%rsp), %rax
14004bd73:     	movq	%rax, 0x108(%rsp)
14004bd7b:     	movq	0x178(%rsp), %rax
14004bd83:     	movq	%rax, 0x100(%rsp)
14004bd8b:     	movq	0x168(%rsp), %rcx
14004bd93:     	movq	0x170(%rsp), %rax
14004bd9b:     	movq	%rax, 0xf8(%rsp)
14004bda3:     	movq	%rcx, 0xf0(%rsp)
14004bdab:     	subq	$0x4, %rcx
14004bdaf:     	movl	$0x5, %eax
14004bdb4:     	cmovaeq	%rcx, %rax
14004bdb8:     	testq	%rax, %rax
14004bdbb:     	je	0x14004c74c <.text+0x4b74c>
14004bdc1:     	cmpq	$0x11, %rax
14004bdc5:     	movq	0x50(%rsp), %r13
14004bdca:     	jne	0x14004c631 <.text+0x4b631>
14004bdd0:     	cmpl	$0x1e, 0xf8(%rsp)
14004bdd8:     	jne	0x14004c631 <.text+0x4b631>
14004bdde:     	movb	$0xe, %cl
14004bde0:     	movl	$0x1, %eax
14004bde5:     	jmp	0x14004c761 <.text+0x4b761>
14004bdea:     	xorl	%r12d, %r12d
14004bded:     	jmp	0x140047eeb <.text+0x46eeb>
14004bdf2:     	leaq	0x58(%rsp), %rcx
14004bdf7:     	callq	0x1400da3b0 <.text+0xd93b0>
14004bdfc:     	movzbl	0x58(%rsp), %eax
14004be01:     	movzbl	0x59(%rsp), %edx
14004be06:     	cmpb	$-0x1, %al
14004be08:     	je	0x14004ca17 <.text+0x4ba17>
14004be0e:     	movzbl	0x5a(%rsp), %ecx
14004be13:     	movzbl	0x5b(%rsp), %r8d
14004be19:     	movzbl	0x5c(%rsp), %r9d
14004be1f:     	movq	0x5d(%rsp), %r10
14004be24:     	movq	%r10, 0xf0(%rsp)
14004be2c:     	movq	0x65(%rsp), %r10
14004be31:     	movq	%r10, 0xf8(%rsp)
14004be39:     	movq	0x6d(%rsp), %r10
14004be3e:     	movq	%r10, 0x100(%rsp)
14004be46:     	movq	0x75(%rsp), %r10
14004be4b:     	movq	%r10, 0x108(%rsp)
14004be53:     	movq	0x7d(%rsp), %r10
14004be58:     	movq	%r10, 0x110(%rsp)
14004be60:     	movq	0x85(%rsp), %r10
14004be68:     	movq	%r10, 0x118(%rsp)
14004be70:     	movl	0x8c(%rsp), %r10d
14004be78:     	movl	%r10d, 0x11f(%rsp)
14004be80:     	jmp	0x14004bfc0 <.text+0x4afc0>
14004be85:     	testl	$0x2000000, %edx        # imm = 0x2000000
14004be8b:     	movl	$0xc, %edx
14004be90:     	movl	$0x3c, %r9d
14004be96:     	cmovel	%edx, %r9d
14004be9a:     	movl	0x10(%rax), %edx
14004be9d:     	movl	%r9d, %r10d
14004bea0:     	notl	%r10d
14004bea3:     	andl	%edx, %r10d
14004bea6:     	orl	%edx, %r9d
14004bea9:     	testb	$0x1, %r8b
14004bead:     	cmovnel	%r10d, %r9d
14004beb1:     	cmpl	%edx, %r9d
14004beb4:     	je	0x14004bed3 <.text+0x4aed3>
14004beb6:     	movl	%r9d, 0x10(%rax)
14004beba:     	xorl	%eax, %eax
14004bebc:     	cmpb	$-0x1, 0x121(%r13)
14004bec4:     	setne	%al
14004bec7:     	andl	$0x1ffe, 0x110(%r13,%rax,8) # imm = 0x1FFE
14004bed3:     	testb	$0x2, %cl
14004bed6:     	je	0x140049ecd <.text+0x48ecd>
14004bedc:     	leaq	0x58(%rsp), %rcx
14004bee1:     	callq	0x1400dae90 <.text+0xd9e90>
14004bee6:     	cmpb	$-0x1, 0x58(%rsp)
14004beeb:     	jne	0x140049f29 <.text+0x48f29>
14004bef1:     	cmpb	$0x0, 0x59(%rsp)
14004bef6:     	je	0x140049f29 <.text+0x48f29>
14004befc:     	movabsq	$0x180000b1e, %r8       # imm = 0x180000B1E
14004bf06:     	movq	%rbp, %rcx
14004bf09:     	movq	%r13, %rdx
14004bf0c:     	callq	0x140078a50 <.text+0x77a50>
14004bf11:     	jmp	0x140049f29 <.text+0x48f29>
14004bf16:     	testl	$0x2000000, %edx        # imm = 0x2000000
14004bf1c:     	movl	$0xc, %edx
14004bf21:     	movl	$0x3c, %ecx
14004bf26:     	cmovel	%edx, %ecx
14004bf29:     	testb	$0x1, %r8b
14004bf2d:     	je	0x14004c050 <.text+0x4b050>
14004bf33:     	movl	0x10(%rax), %edx
14004bf36:     	movl	%edx, %r8d
14004bf39:     	xorl	$0x10, %r8d
14004bf3d:     	andl	%ecx, %r8d
14004bf40:     	xorl	%edx, %r8d
14004bf43:     	movl	%r8d, %ecx
14004bf46:     	jmp	0x14004c055 <.text+0x4b055>
14004bf4b:     	movb	%cl, 0x28(%rsp)
14004bf4f:     	andb	$0x1, %sil
14004bf53:     	movb	%sil, 0x20(%rsp)
14004bf58:     	leaq	0x168(%rsp), %rcx
14004bf60:     	movq	%r13, %r8
14004bf63:     	movq	%r12, %r9
14004bf66:     	callq	0x1400dcd40 <.text+0xdbd40>
14004bf6b:     	movzbl	0x168(%rsp), %eax
14004bf73:     	cmpb	$-0x1, %al
14004bf75:     	movq	0x1d8(%rsp), %r8
14004bf7d:     	je	0x14004bf9b <.text+0x4af9b>
14004bf7f:     	movb	$0x19, %sil
14004bf82:     	cmpb	$0x19, %al
14004bf84:     	movq	0x50(%rsp), %r13
14004bf89:     	leaq	0x2ae8(%rbx), %rbp
14004bf90:     	jne	0x14004a4b7 <.text+0x494b7>
14004bf96:     	jmp	0x14004a5f9 <.text+0x495f9>
14004bf9b:     	movb	$-0x1, %sil
14004bf9e:     	movq	0x50(%rsp), %r13
14004bfa3:     	leaq	0x2ae8(%rbx), %rbp
14004bfaa:     	jmp	0x14004a5f9 <.text+0x495f9>
14004bfaf:     	movb	$0xa, %al
14004bfb1:     	jmp	0x14004c7c5 <.text+0x4b7c5>
14004bfb6:     	movb	$0xd, %al
14004bfb8:     	xorl	%r9d, %r9d
14004bfbb:     	xorl	%r8d, %r8d
14004bfbe:     	xorl	%ecx, %ecx
14004bfc0:     	movl	0x11f(%rsp), %r10d
14004bfc8:     	movl	%r10d, 0x26f(%rsp)
14004bfd0:     	movq	0x118(%rsp), %r10
14004bfd8:     	movq	%r10, 0x268(%rsp)
14004bfe0:     	movq	0x110(%rsp), %r10
14004bfe8:     	movq	%r10, 0x260(%rsp)
14004bff0:     	movq	0x108(%rsp), %r10
14004bff8:     	movq	%r10, 0x258(%rsp)
14004c000:     	movq	0x100(%rsp), %r10
14004c008:     	movq	%r10, 0x250(%rsp)
14004c010:     	movq	0xf0(%rsp), %r10
14004c018:     	movq	0xf8(%rsp), %r11
14004c020:     	movq	%r11, 0x248(%rsp)
14004c028:     	movq	%r10, 0x240(%rsp)
14004c030:     	movl	$0x6, %r10d
14004c036:     	jmp	0x14004c853 <.text+0x4b853>
14004c03b:     	movq	0xf8(%rsp), %rax
14004c043:     	movzbl	0x10c(%rsp), %ecx
14004c04b:     	jmp	0x14004c761 <.text+0x4b761>
14004c050:     	movl	0x10(%rax), %edx
14004c053:     	orl	%edx, %ecx
14004c055:     	cmpl	%edx, %ecx
14004c057:     	je	0x140049f29 <.text+0x48f29>
14004c05d:     	movl	%ecx, 0x10(%rax)
14004c060:     	jmp	0x140049f10 <.text+0x48f10>
14004c065:     	movl	%r12d, %r14d
14004c068:     	leaq	0x68(%rsp), %r12
14004c06d:     	leaq	0x168(%rsp), %rsi
14004c075:     	movl	$0xe, %ecx
14004c07a:     	movq	%r12, %rdi
14004c07d:     	rep		movsq	(%rsi), %es:(%rdi)
14004c080:     	movq	%r13, 0x58(%rsp)
14004c085:     	leaq	0x150(%rsp), %rax
14004c08d:     	movq	%rax, 0x60(%rsp)
14004c092:     	movl	(%r13), %edx
14004c096:     	movl	%edx, 0x2e8(%rsp)
14004c09d:     	cmpl	$0xc0000104, %edx       # imm = 0xC0000104
14004c0a3:     	je	0x14004d092 <.text+0x4c092>
14004c0a9:     	cmpl	$0x10, %edx
14004c0ac:     	je	0x14004d08d <.text+0x4c08d>
14004c0b2:     	cmpl	$0x3b, %edx
14004c0b5:     	jne	0x14004d2aa <.text+0x4c2aa>
14004c0bb:     	movb	$0x1, %r8b
14004c0be:     	jmp	0x14004d095 <.text+0x4c095>
14004c0c3:     	movl	%r12d, %edi
14004c0c6:     	movq	%rbp, %r12
14004c0c9:     	movq	0x58(%rsp), %r10
14004c0ce:     	movq	0x70(%rsp), %rsi
14004c0d3:     	movzbl	0xc0(%rsp), %ebp
14004c0db:     	movl	0x237(%rsp), %eax
14004c0e2:     	movl	%eax, 0x1ef(%rsp)
14004c0e9:     	movq	0x230(%rsp), %rax
14004c0f1:     	movq	%rax, 0x1e8(%rsp)
14004c0f9:     	movb	%r13b, 0x1f3(%rsp)
14004c101:     	movl	%r14d, 0x1f4(%rsp)
14004c109:     	movq	0xc8(%r15), %rax
14004c110:     	movq	0x5f8(%rax), %rcx
14004c117:     	movq	0x20(%r15), %r8
14004c11b:     	movq	0x28(%r15), %rdx
14004c11f:     	movq	%rcx, 0x2d8(%rsp)
14004c127:     	movq	%rcx, %rax
14004c12a:     	shrq	$0x20, %rax
14004c12e:     	cmpl	$0x50554c5a, %eax       # imm = 0x50554C5A
14004c133:     	movq	%r15, %r13
14004c136:     	jne	0x14004cba3 <.text+0x4bba3>
14004c13c:     	movl	%ecx, %r9d
14004c13f:     	andl	$0xffff0000, %r9d       # imm = 0xFFFF0000
14004c146:     	movl	$0x1, %eax
14004c14b:     	cmpl	$0x50000, %r9d          # imm = 0x50000
14004c152:     	jne	0x14004d96b <.text+0x4c96b>
14004c158:     	cmpw	$0x3, %cx
14004c15c:     	je	0x14004d922 <.text+0x4c922>
14004c162:     	movzwl	%cx, %r9d
14004c166:     	cmpl	$0x2, %r9d
14004c16a:     	je	0x14004d899 <.text+0x4c899>
14004c170:     	movl	$0x2, %eax
14004c175:     	cmpl	$0x1, %r9d
14004c179:     	jne	0x14004d96b <.text+0x4c96b>
14004c17f:     	movl	$0x3, %eax
14004c184:     	testb	$0x7, %dl
14004c187:     	jne	0x14004d96b <.text+0x4c96b>
14004c18d:     	movl	$0x2358, %r9d           # imm = 0x2358
14004c193:     	jmp	0x14004d932 <.text+0x4c932>
14004c198:     	movzbl	0x140f(%rbx), %ecx
14004c19f:     	movb	$0x2, %al
14004c1a1:     	cmpq	$0xff, %rcx
14004c1a8:     	movq	0x50(%rsp), %r13
14004c1ad:     	je	0x14004c1ea <.text+0x4b1ea>
14004c1af:     	leaq	(%rcx,%rcx,2), %rcx
14004c1b3:     	shll	$0x7, %ecx
14004c1b6:     	movzbl	0x8b(%rbx,%rcx), %edx
14004c1be:     	cmpb	$0x2, %dl
14004c1c1:     	je	0x14004c1ea <.text+0x4b1ea>
14004c1c3:     	addq	%rbx, %rcx
14004c1c6:     	movl	0x8c(%rcx), %eax
14004c1cc:     	movl	0x87(%rcx), %r8d
14004c1d3:     	movl	%r8d, 0x5f(%rsp)
14004c1d8:     	movq	0x80(%rcx), %rcx
14004c1df:     	movq	%rcx, 0x58(%rsp)
14004c1e4:     	movl	%eax, 0x64(%rsp)
14004c1e8:     	movl	%edx, %eax
14004c1ea:     	movb	%al, 0x63(%rsp)
14004c1ee:     	movq	0xc0(%r13), %rdx
14004c1f5:     	movq	0xc8(%r13), %r8
14004c1fc:     	movq	%rdi, 0x20(%rsp)
14004c201:     	leaq	0xf0(%rsp), %rcx
14004c209:     	movq	%rbp, %r9
14004c20c:     	callq	0x14005b7f0 <.text+0x5a7f0>
14004c211:     	cmpl	$-0x1, 0xf0(%rsp)
14004c219:     	je	0x14004ce72 <.text+0x4be72>
14004c21f:     	movq	0x120(%rsp), %rax
14004c227:     	movq	%rax, 0x198(%rsp)
14004c22f:     	movq	0x118(%rsp), %rax
14004c237:     	movq	%rax, 0x190(%rsp)
14004c23f:     	movq	0x110(%rsp), %rax
14004c247:     	movq	%rax, 0x188(%rsp)
14004c24f:     	movq	0x108(%rsp), %rax
14004c257:     	movq	%rax, 0x180(%rsp)
14004c25f:     	movq	0x100(%rsp), %rax
14004c267:     	movq	%rax, 0x178(%rsp)
14004c26f:     	movq	0xf0(%rsp), %rcx
14004c277:     	movq	0xf8(%rsp), %rax
14004c27f:     	movq	%rax, 0x170(%rsp)
14004c287:     	movq	%rcx, 0x168(%rsp)
14004c28f:     	subq	$0x4, %rcx
14004c293:     	movl	$0x5, %eax
14004c298:     	cmovaeq	%rcx, %rax
14004c29c:     	testq	%rax, %rax
14004c29f:     	je	0x14004d3e4 <.text+0x4c3e4>
14004c2a5:     	cmpq	$0x11, %rax
14004c2a9:     	jne	0x14004d04a <.text+0x4c04a>
14004c2af:     	cmpl	$0x1e, 0x170(%rsp)
14004c2b7:     	jne	0x14004d04a <.text+0x4c04a>
14004c2bd:     	movb	$0xe, %cl
14004c2bf:     	movl	$0x1, %eax
14004c2c4:     	jmp	0x14004d3f4 <.text+0x4c3f4>
14004c2c9:     	movl	0x237(%rsp), %eax
14004c2d0:     	movl	%eax, 0xf7(%rsp)
14004c2d7:     	movq	0x230(%rsp), %rax
14004c2df:     	movq	%rax, 0xf0(%rsp)
14004c2e7:     	movb	%r13b, 0xfb(%rsp)
14004c2ef:     	movl	%r14d, 0xfc(%rsp)
14004c2f7:     	movb	%r8b, 0x20(%rsp)
14004c2fc:     	leaq	0x58(%rsp), %rcx
14004c301:     	movq	%rbx, %rdx
14004c304:     	movq	0x50(%rsp), %r13
14004c309:     	movq	%r13, %r8
14004c30c:     	movq	%rbp, %r9
14004c30f:     	callq	0x140082d90 <.text+0x81d90>
14004c314:     	movl	0x58(%rsp), %eax
14004c318:     	cmpl	$-0x1, %eax
14004c31b:     	jne	0x14004db59 <.text+0x4cb59>
14004c321:     	movzwl	0x60(%rsp), %eax
14004c326:     	leal	-0x6(%rax), %ecx
14004c329:     	cmpl	$0x6, %eax
14004c32c:     	movl	$0x2, %edx
14004c331:     	cmovael	%ecx, %edx
14004c334:     	movzwl	%dx, %ecx
14004c337:     	cmpw	$0x3, %cx
14004c33b:     	jae	0x14004ea9f <.text+0x4da9f>
14004c341:     	movq	0xcc8(%rbx,%rcx,8), %rdx
14004c349:     	incq	%rdx
14004c34c:     	movq	$-0x1, %r9
14004c353:     	cmoveq	%r9, %rdx
14004c357:     	movzwl	0x62(%rsp), %r8d
14004c35d:     	movq	%rdx, 0xcc8(%rbx,%rcx,8)
14004c365:     	movq	0x1340(%rbx,%rcx,8), %rdx
14004c36d:     	incq	%rdx
14004c370:     	cmoveq	%r9, %rdx
14004c374:     	movq	%rdx, 0x1340(%rbx,%rcx,8)
14004c37c:     	cmpq	$0x2, %rcx
14004c380:     	jne	0x14004d822 <.text+0x4c822>
14004c386:     	movq	0xc8(%r13), %rcx
14004c38d:     	movq	0x80(%rcx), %rdx
14004c394:     	movabsq	$0x10000000000000, %r9  # imm = 0x10000000000000
14004c39e:     	decq	%r9
14004c3a1:     	andq	%rdx, %r9
14004c3a4:     	movl	%eax, %eax
14004c3a6:     	leaq	0xd7897(%rip), %r10     # 0x140123c44
14004c3ad:     	movslq	(%r10,%rax,4), %rax
14004c3b1:     	addq	%r10, %rax
14004c3b4:     	jmpq	*%rax
14004c3b6:     	leaq	0xf0(%rsp), %r8
14004c3be:     	leaq	0x150(%rsp), %r9
14004c3c6:     	movq	%r13, %rcx
14004c3c9:     	movq	%rbp, %rdx
14004c3cc:     	callq	0x14005c090 <.text+0x5b090>
14004c3d1:     	movl	%eax, %esi
14004c3d3:     	jmp	0x14004daf2 <.text+0x4caf2>
14004c3d8:     	movq	0x168(%rsp), %rsi
14004c3e0:     	movq	0xc8(%rdi), %r8
14004c3e7:     	movq	0x78(%r8), %r9
14004c3eb:     	testq	%r9, %r9
14004c3ee:     	js	0x14004ceac <.text+0x4beac>
14004c3f4:     	movl	%r12d, 0x1e4(%rsp)
14004c3fc:     	movq	0xc0(%rdi), %rdx
14004c403:     	leaq	0x58(%rsp), %r12
14004c408:     	movq	%r12, %rcx
14004c40b:     	callq	0x14007af30 <.text+0x79f30>
14004c410:     	movq	0x878(%rbp), %rax
14004c417:     	movq	0x880(%rbp), %rcx
14004c41e:     	movq	%rbp, 0xc0(%rsp)
14004c426:     	movq	%rax, 0xc8(%rsp)
14004c42e:     	movq	%rcx, 0xd0(%rsp)
14004c436:     	movq	0x230(%rsp), %rax
14004c43e:     	movq	%rax, 0xd8(%rsp)
14004c446:     	movl	0x237(%rsp), %eax
14004c44d:     	movl	%eax, 0xdf(%rsp)
14004c454:     	movb	%r13b, 0xe3(%rsp)
14004c45c:     	movl	%r14d, 0xe4(%rsp)
14004c464:     	movq	0xc8(%rdi), %rdx
14004c46b:     	leaq	0xf0(%rsp), %rcx
14004c473:     	movq	%r12, %r8
14004c476:     	callq	0x14005bbf0 <.text+0x5abf0>
14004c47b:     	movq	0xf0(%rsp), %rcx
14004c483:     	cmpq	$-0x1, %rcx
14004c487:     	jne	0x14004c4d6 <.text+0x4b4d6>
14004c489:     	movq	%rdi, %r13
14004c48c:     	movl	0x114(%rsp), %edx
14004c493:     	movzwl	0x118(%rsp), %eax
14004c49b:     	leal	-0x423(%rax), %ecx
14004c4a1:     	cmpl	$0x2, %ecx
14004c4a4:     	jb	0x14004c4b7 <.text+0x4b4b7>
14004c4a6:     	addl	$0xfffffbd9, %eax       # imm = 0xFFFFFBD9
14004c4ab:     	cmpl	$0x1, %eax
14004c4ae:     	ja	0x14004dcb9 <.text+0x4ccb9>
14004c4b4:     	shrl	$0x8, %edx
14004c4b7:     	leaq	0xf0(%rsp), %rcx
14004c4bf:     	callq	0x140041030 <.text+0x40030>
14004c4c4:     	movq	0xf0(%rsp), %rcx
14004c4cc:     	cmpq	$-0x1, %rcx
14004c4d0:     	je	0x14004d883 <.text+0x4c883>
14004c4d6:     	movq	%rbp, 0x228(%rsp)
14004c4de:     	movq	0xf8(%rsp), %r10
14004c4e6:     	movq	0x100(%rsp), %rdx
14004c4ee:     	movl	0x108(%rsp), %r8d
14004c4f6:     	movl	0x10c(%rsp), %r11d
14004c4fe:     	movl	0x110(%rsp), %eax
14004c505:     	movl	%eax, 0x1d8(%rsp)
14004c50c:     	movl	0x114(%rsp), %eax
14004c513:     	movl	%eax, 0x278(%rsp)
14004c51a:     	movzwl	0x118(%rsp), %esi
14004c522:     	movzbl	0x11a(%rsp), %ebp
14004c52a:     	movzbl	0x11b(%rsp), %r14d
14004c533:     	movzbl	0x11c(%rsp), %r15d
14004c53c:     	movzbl	0x11d(%rsp), %r12d
14004c545:     	movzbl	0x11e(%rsp), %r13d
14004c54e:     	movzbl	0x11f(%rsp), %edi
14004c556:     	movq	0x120(%rsp), %rax
14004c55e:     	movq	%rcx, 0xf0(%rsp)
14004c566:     	movq	%r10, %r9
14004c569:     	movq	%r10, 0xf8(%rsp)
14004c571:     	movq	%rdx, 0x308(%rsp)
14004c579:     	movq	%rdx, 0x100(%rsp)
14004c581:     	movl	%r8d, 0x108(%rsp)
14004c589:     	movl	%r11d, 0x10c(%rsp)
14004c591:     	movl	0x1d8(%rsp), %edx
14004c598:     	movl	%edx, 0x110(%rsp)
14004c59f:     	movl	0x278(%rsp), %edx
14004c5a6:     	movl	%edx, 0x114(%rsp)
14004c5ad:     	movw	%si, 0x118(%rsp)
14004c5b5:     	movb	%bpl, 0x11a(%rsp)
14004c5bd:     	movb	%r14b, 0x11b(%rsp)
14004c5c5:     	movb	%r15b, 0x11c(%rsp)
14004c5cd:     	movb	%r12b, 0x11d(%rsp)
14004c5d5:     	movb	%r13b, 0x11e(%rsp)
14004c5dd:     	movb	%dil, 0x11f(%rsp)
14004c5e5:     	movq	%rax, 0x120(%rsp)
14004c5ed:     	subq	$0x4, %rcx
14004c5f1:     	movl	$0x5, %eax
14004c5f6:     	cmovaeq	%rcx, %rax
14004c5fa:     	testq	%rax, %rax
14004c5fd:     	je	0x14004d6a2 <.text+0x4c6a2>
14004c603:     	cmpq	$0x11, %rax
14004c607:     	movq	0x50(%rsp), %r13
14004c60c:     	movq	0x228(%rsp), %rbp
14004c614:     	movl	0x1e4(%rsp), %r12d
14004c61c:     	jne	0x14004c631 <.text+0x4b631>
14004c61e:     	cmpq	$0x1e, %r9
14004c622:     	jne	0x14004c631 <.text+0x4b631>
14004c624:     	movb	$0xe, %r11b
14004c627:     	movl	$0x1, %edx
14004c62c:     	jmp	0x14004d6ba <.text+0x4c6ba>
14004c631:     	movq	0xeb6b8(%rip), %rax     # 0x140137cf0
14004c638:     	movb	$0x1, %sil
14004c63b:     	testq	%rax, %rax
14004c63e:     	je	0x14004daf2 <.text+0x4caf2>
14004c644:     	movl	$0x578, %eax            # imm = 0x578
14004c649:     	addq	0xc8(%r13), %rax
14004c650:     	movq	%rax, 0x1e8(%rsp)
14004c658:     	leaq	-0x29b0f(%rip), %rax    # 0x140022b50 <.text+0x21b50>
14004c65f:     	movq	%rax, 0x1f0(%rsp)
14004c667:     	leaq	0xf0(%rsp), %rax
14004c66f:     	movq	%rax, 0x1f8(%rsp)
14004c677:     	leaq	-0xa55e(%rip), %rax     # 0x140042120 <.text+0x41120>
14004c67e:     	movq	%rax, 0x200(%rsp)
14004c686:     	movq	$0x1, 0x88(%rsp)
14004c692:     	leaq	0xbb961(%rip), %rax     # 0x140107ffa
14004c699:     	movq	%rax, 0x90(%rsp)
14004c6a1:     	movq	$0x12, 0x98(%rsp)
14004c6ad:     	leaq	0xbb8f4(%rip), %rcx     # 0x140107fa8
14004c6b4:     	movq	%rcx, 0xa8(%rsp)
14004c6bc:     	leaq	0x1e8(%rsp), %rcx
14004c6c4:     	movq	%rcx, 0xb0(%rsp)
14004c6cc:     	movq	$0x0, 0x58(%rsp)
14004c6d5:     	movq	%rax, 0x60(%rsp)
14004c6da:     	movq	$0x12, 0x68(%rsp)
14004c6e3:     	movq	$0x0, 0x70(%rsp)
14004c6ec:     	leaq	0xbb8e7(%rip), %rax     # 0x140107fda
14004c6f3:     	movq	%rax, 0x78(%rsp)
14004c6f8:     	movq	$0x1f, 0x80(%rsp)
14004c704:     	movabsq	$0x3a00000001, %rax     # imm = 0x3A00000001
14004c70e:     	movq	%rax, 0xa0(%rsp)
14004c716:     	movq	0xeb3a3(%rip), %rax     # 0x140137ac0
14004c71d:     	cmpq	$0x2, %rax
14004c721:     	leaq	0xc9e18(%rip), %rax     # 0x140116540
14004c728:     	cmoveq	0xe4918(%rip), %rax     # 0x140131048
14004c730:     	leaq	0xc9e39(%rip), %rcx     # 0x140116570
14004c737:     	cmoveq	0xe4901(%rip), %rcx     # 0x140131040
14004c73f:     	leaq	0x58(%rsp), %rdx
14004c744:     	callq	*0x20(%rax)
14004c747:     	jmp	0x14004daf2 <.text+0x4caf2>
14004c74c:     	movq	0xf8(%rsp), %rax
14004c754:     	movzbl	0x10c(%rsp), %ecx
14004c75c:     	movq	0x50(%rsp), %r13
14004c761:     	movq	0x100(%rsp), %rdx
14004c769:     	movzbl	%cl, %ecx
14004c76c:     	cmpb	$0x20, %cl
14004c76f:     	setb	%r8b
14004c773:     	movl	$0x60227d00, %r9d       # imm = 0x60227D00
14004c779:     	shrl	%cl, %r9d
14004c77c:     	andb	%r8b, %r9b
14004c77f:     	movzbl	%r9b, %r8d
14004c783:     	shll	$0xb, %r8d
14004c787:     	movl	0x108(%rsp), %r9d
14004c78f:     	shlq	$0x20, %r9
14004c793:     	orq	%rcx, %r9
14004c796:     	orq	%r8, %r9
14004c799:     	movl	$0x80000301, %ecx       # imm = 0x80000301
14004c79e:     	addq	%r9, %rcx
14004c7a1:     	decq	%rcx
14004c7a4:     	movq	%rcx, 0x150(%rsp)
14004c7ac:     	movq	%rax, 0x158(%rsp)
14004c7b4:     	movq	%rdx, 0x160(%rsp)
14004c7bc:     	xorl	%esi, %esi
14004c7be:     	jmp	0x14004daf2 <.text+0x4caf2>
14004c7c3:     	movb	$0xd, %al
14004c7c5:     	movzbl	0x2ba(%rsp), %esi
14004c7cd:     	movb	%sil, 0x152(%rsp)
14004c7d5:     	movzwl	0x2b8(%rsp), %esi
14004c7dd:     	movw	%si, 0x150(%rsp)
14004c7e5:     	movq	0x1e8(%rsp), %rsi
14004c7ed:     	movq	0x1f0(%rsp), %rdi
14004c7f5:     	movq	%rsi, 0x240(%rsp)
14004c7fd:     	movq	%rdi, 0x248(%rsp)
14004c805:     	movq	0x1f8(%rsp), %rsi
14004c80d:     	movq	%rsi, 0x250(%rsp)
14004c815:     	movq	0x200(%rsp), %rsi
14004c81d:     	movq	%rsi, 0x258(%rsp)
14004c825:     	movq	0x208(%rsp), %rsi
14004c82d:     	movq	%rsi, 0x260(%rsp)
14004c835:     	movq	0x210(%rsp), %rsi
14004c83d:     	movq	%rsi, 0x268(%rsp)
14004c845:     	movl	0x217(%rsp), %esi
14004c84c:     	movl	%esi, 0x26f(%rsp)
14004c853:     	movl	%r10d, 0x168(%rsp)
14004c85b:     	movb	%r11b, 0x16c(%rsp)
14004c863:     	movzwl	0x150(%rsp), %r10d
14004c86c:     	movw	%r10w, 0x16d(%rsp)
14004c875:     	movzbl	0x152(%rsp), %r10d
14004c87e:     	movb	%r10b, 0x16f(%rsp)
14004c886:     	movb	%al, 0x170(%rsp)
14004c88d:     	movb	%dl, 0x171(%rsp)
14004c894:     	movb	%cl, 0x172(%rsp)
14004c89b:     	movb	%r8b, 0x173(%rsp)
14004c8a3:     	movb	%r9b, 0x174(%rsp)
14004c8ab:     	movq	0x240(%rsp), %rax
14004c8b3:     	movq	0x248(%rsp), %rcx
14004c8bb:     	movq	%rax, 0x175(%rsp)
14004c8c3:     	movq	%rcx, 0x17d(%rsp)
14004c8cb:     	movq	0x250(%rsp), %rax
14004c8d3:     	movq	%rax, 0x185(%rsp)
14004c8db:     	movq	0x258(%rsp), %rax
14004c8e3:     	movq	%rax, 0x18d(%rsp)
14004c8eb:     	movq	0x260(%rsp), %rax
14004c8f3:     	movq	%rax, 0x195(%rsp)
14004c8fb:     	movq	0x268(%rsp), %rax
14004c903:     	movq	%rax, 0x19d(%rsp)
14004c90b:     	movl	0x26f(%rsp), %eax
14004c912:     	movl	%eax, 0x1a4(%rsp)
14004c919:     	movq	0xeb3d0(%rip), %rax     # 0x140137cf0
14004c920:     	testq	%rax, %rax
14004c923:     	je	0x14004ca09 <.text+0x4ba09>
14004c929:     	leaq	0x168(%rsp), %rax
14004c931:     	movq	%rax, 0xf0(%rsp)
14004c939:     	leaq	0x42b90(%rip), %rax     # 0x14008f4d0 <.text+0x8e4d0>
14004c940:     	movq	%rax, 0xf8(%rsp)
14004c948:     	movq	$0x1, 0x88(%rsp)
14004c954:     	leaq	0xbb551(%rip), %rax     # 0x140107eac
14004c95b:     	movq	%rax, 0x90(%rsp)
14004c963:     	movq	$0x5, 0x98(%rsp)
14004c96f:     	leaq	0xbbaf5(%rip), %rcx     # 0x14010846b
14004c976:     	movq	%rcx, 0xa8(%rsp)
14004c97e:     	leaq	0xf0(%rsp), %rcx
14004c986:     	movq	%rcx, 0xb0(%rsp)
14004c98e:     	movq	$0x0, 0x58(%rsp)
14004c997:     	movq	%rax, 0x60(%rsp)
14004c99c:     	movq	$0x5, 0x68(%rsp)
14004c9a5:     	movq	$0x0, 0x70(%rsp)
14004c9ae:     	leaq	0xbb4df(%rip), %rax     # 0x140107e94
14004c9b5:     	movq	%rax, 0x78(%rsp)
14004c9ba:     	movq	$0x17, 0x80(%rsp)
14004c9c6:     	movabsq	$0x2f700000001, %rax    # imm = 0x2F700000001
14004c9d0:     	movq	%rax, 0xa0(%rsp)
14004c9d8:     	movq	0xeb0e1(%rip), %rax     # 0x140137ac0
14004c9df:     	cmpq	$0x2, %rax
14004c9e3:     	leaq	0xc9b56(%rip), %rax     # 0x140116540
14004c9ea:     	cmoveq	0xe4656(%rip), %rax     # 0x140131048
14004c9f2:     	leaq	0xc9b77(%rip), %rcx     # 0x140116570
14004c9f9:     	cmoveq	0xe463f(%rip), %rcx     # 0x140131040
14004ca01:     	leaq	0x58(%rsp), %rdx
14004ca06:     	callq	*0x20(%rax)
14004ca09:     	movb	$0x0, 0x2b18(%rbx)
14004ca10:     	movb	$0x1, %al
14004ca12:     	jmp	0x14004cb8f <.text+0x4bb8f>
14004ca17:     	cmpb	$0x1, %dl
14004ca1a:     	jne	0x14004948b <.text+0x4848b>
14004ca20:     	movzbl	0x5a(%rsp), %ebp
14004ca25:     	movzbl	%bpl, %eax
14004ca29:     	movl	$0x80000301, %ecx       # imm = 0x80000301
14004ca2e:     	addq	%rcx, %rax
14004ca31:     	addq	$-0x301, %rax           # imm = 0xFCFF
14004ca37:     	movq	%rax, 0xa8(%r12)
14004ca3f:     	movq	0xc8(%r14), %rax
14004ca46:     	testb	$0x1, 0x61(%rax)
14004ca4a:     	jne	0x14004ca50 <.text+0x4ba50>
14004ca4c:     	xorl	%eax, %eax
14004ca4e:     	jmp	0x14004ca59 <.text+0x4ba59>
14004ca50:     	movzbl	0xc(%rax), %eax
14004ca54:     	andb	$0x10, %al
14004ca56:     	shrb	$0x4, %al
14004ca59:     	cmpb	$0x2, %sil
14004ca5d:     	jne	0x14004cb74 <.text+0x4bb74>
14004ca63:     	testb	%al, %al
14004ca65:     	jne	0x14004cb74 <.text+0x4bb74>
14004ca6b:     	movq	0xce8(%rbx), %rax
14004ca72:     	incq	%rax
14004ca75:     	movq	$-0x1, %rcx
14004ca7c:     	cmoveq	%rcx, %rax
14004ca80:     	movq	%rax, 0xce8(%rbx)
14004ca87:     	movq	0x1360(%rbx), %rax
14004ca8e:     	incq	%rax
14004ca91:     	cmoveq	%rcx, %rax
14004ca95:     	movq	%rax, 0x1360(%rbx)
14004ca9c:     	cmpq	$0x1, %rax
14004caa0:     	jne	0x14004cb74 <.text+0x4bb74>
14004caa6:     	movq	0xeb243(%rip), %rax     # 0x140137cf0
14004caad:     	cmpq	$0x2, %rax
14004cab1:     	jb	0x14004cb74 <.text+0x4bb74>
14004cab7:     	movq	$0x2, 0x88(%rsp)
14004cac3:     	leaq	0xc9fec(%rip), %rax     # 0x140116ab6
14004caca:     	movq	%rax, 0x90(%rsp)
14004cad2:     	movq	$0xe, 0x98(%rsp)
14004cade:     	leaq	0xc9f37(%rip), %rcx     # 0x140116a1c
14004cae5:     	movq	%rcx, 0xa8(%rsp)
14004caed:     	movq	$0xfd, 0xb0(%rsp)
14004caf9:     	movq	$0x0, 0x58(%rsp)
14004cb02:     	movq	%rax, 0x60(%rsp)
14004cb07:     	movq	$0xe, 0x68(%rsp)
14004cb10:     	movq	$0x0, 0x70(%rsp)
14004cb19:     	leaq	0xc9f7a(%rip), %rax     # 0x140116a9a
14004cb20:     	movq	%rax, 0x78(%rsp)
14004cb25:     	movq	$0x1b, 0x80(%rsp)
14004cb31:     	movabsq	$0x18b00000001, %rax    # imm = 0x18B00000001
14004cb3b:     	movq	%rax, 0xa0(%rsp)
14004cb43:     	movq	0xeaf76(%rip), %rax     # 0x140137ac0
14004cb4a:     	cmpq	$0x2, %rax
14004cb4e:     	leaq	0xc99eb(%rip), %rax     # 0x140116540
14004cb55:     	cmoveq	0xe44eb(%rip), %rax     # 0x140131048
14004cb5d:     	leaq	0xc9a0c(%rip), %rcx     # 0x140116570
14004cb64:     	cmoveq	0xe44d4(%rip), %rcx     # 0x140131040
14004cb6c:     	leaq	0x58(%rsp), %rdx
14004cb71:     	callq	*0x20(%rax)
14004cb74:     	movq	%rdi, %rcx
14004cb77:     	movq	%r14, %rdx
14004cb7a:     	callq	0x1400a3820 <.text+0xa2820>
14004cb7f:     	movq	%rbx, %rcx
14004cb82:     	movq	%rdi, %rdx
14004cb85:     	movl	%r15d, %r8d
14004cb88:     	callq	0x140086520 <.text+0x85520>
14004cb8d:     	xorl	%eax, %eax
14004cb8f:     	addq	$0x318, %rsp            # imm = 0x318
14004cb96:     	popq	%rbx
14004cb97:     	popq	%rbp
14004cb98:     	popq	%rdi
14004cb99:     	popq	%rsi
14004cb9a:     	popq	%r12
14004cb9c:     	popq	%r13
14004cb9e:     	popq	%r14
14004cba0:     	popq	%r15
14004cba2:     	retq
14004cba3:     	movl	$0x80000301, %eax       # imm = 0x80000301
14004cba8:     	addq	$0x5, %rax
14004cbac:     	jmp	0x14004dad6 <.text+0x4cad6>
14004cbb1:     	movl	%ebp, %r10d
14004cbb4:     	xorl	$0x7, %r10d
14004cbb8:     	orl	%r8d, %r10d
14004cbbb:     	jne	0x14004d318 <.text+0x4c318>
14004cbc1:     	movl	%ecx, %r8d
14004cbc4:     	andl	$-0x11, %r8d
14004cbc8:     	movzbl	0x54a(%r14), %r10d
14004cbd0:     	shrb	$0x6, %r10b
14004cbd4:     	andl	$0x8, %ecx
14004cbd7:     	shrl	$0x3, %ecx
14004cbda:     	andb	%r10b, %cl
14004cbdd:     	movzbl	%cl, %r12d
14004cbe1:     	shll	$0x4, %r12d
14004cbe5:     	orl	%r8d, %r12d
14004cbe8:     	jmp	0x14004d343 <.text+0x4c343>
14004cbed:     	leaq	0x150(%rsp), %rax
14004cbf5:     	movq	%rax, 0x28(%rsp)
14004cbfa:     	movq	%rsi, 0x20(%rsp)
14004cbff:     	leaq	0x240(%rsp), %r9
14004cc07:     	movq	%r13, %rcx
14004cc0a:     	movq	%rbp, %rdx
14004cc0d:     	movq	%rbx, %r8
14004cc10:     	callq	0x14005b980 <.text+0x5a980>
14004cc15:     	movl	%eax, %esi
14004cc17:     	jmp	0x14004daf2 <.text+0x4caf2>
14004cc1c:     	movq	%r12, 0xf0(%rsp)
14004cc24:     	movq	0xeb0c5(%rip), %rax     # 0x140137cf0
14004cc2b:     	testq	%rax, %rax
14004cc2e:     	je	0x14004cd14 <.text+0x4bd14>
14004cc34:     	leaq	0xf0(%rsp), %rax
14004cc3c:     	movq	%rax, 0x168(%rsp)
14004cc44:     	leaq	-0x2a0fb(%rip), %rax    # 0x140022b50 <.text+0x21b50>
14004cc4b:     	movq	%rax, 0x170(%rsp)
14004cc53:     	movq	$0x1, 0x88(%rsp)
14004cc5f:     	leaq	0xbb54d(%rip), %rax     # 0x1401081b3
14004cc66:     	movq	%rax, 0x90(%rsp)
14004cc6e:     	movq	$0xa, 0x98(%rsp)
14004cc7a:     	leaq	0xbc389(%rip), %rcx     # 0x14010900a
14004cc81:     	movq	%rcx, 0xa8(%rsp)
14004cc89:     	leaq	0x168(%rsp), %rcx
14004cc91:     	movq	%rcx, 0xb0(%rsp)
14004cc99:     	movq	$0x0, 0x58(%rsp)
14004cca2:     	movq	%rax, 0x60(%rsp)
14004cca7:     	movq	$0xa, 0x68(%rsp)
14004ccb0:     	movq	$0x0, 0x70(%rsp)
14004ccb9:     	leaq	0xbb4db(%rip), %rax     # 0x14010819b
14004ccc0:     	movq	%rax, 0x78(%rsp)
14004ccc5:     	movq	$0x17, 0x80(%rsp)
14004ccd1:     	movabsq	$0x10700000001, %rax    # imm = 0x10700000001
14004ccdb:     	movq	%rax, 0xa0(%rsp)
14004cce3:     	movq	0xeadd6(%rip), %rax     # 0x140137ac0
14004ccea:     	cmpq	$0x2, %rax
14004ccee:     	leaq	0xc984b(%rip), %rax     # 0x140116540
14004ccf5:     	cmoveq	0xe434b(%rip), %rax     # 0x140131048
14004ccfd:     	leaq	0xc986c(%rip), %rcx     # 0x140116570
14004cd04:     	cmoveq	0xe4334(%rip), %rcx     # 0x140131040
14004cd0c:     	leaq	0x58(%rsp), %rdx
14004cd11:     	callq	*0x20(%rax)
14004cd14:     	movb	$0x1, %sil
14004cd17:     	movl	%r14d, %r12d
14004cd1a:     	jmp	0x14004daf2 <.text+0x4caf2>
14004cd1f:     	movb	%cl, 0xf0(%rsp)
14004cd26:     	movq	0xeafc3(%rip), %rcx     # 0x140137cf0
14004cd2d:     	testq	%rcx, %rcx
14004cd30:     	je	0x14004d343 <.text+0x4c343>
14004cd36:     	leaq	0xf0(%rsp), %rcx
14004cd3e:     	movq	%rcx, 0x1e8(%rsp)
14004cd46:     	leaq	0x7af33(%rip), %rcx     # 0x1400c7c80 <.text+0xc6c80>
14004cd4d:     	movq	%rcx, 0x1f0(%rsp)
14004cd55:     	movq	$0x1, 0x198(%rsp)
14004cd61:     	leaq	0xbb6f7(%rip), %rcx     # 0x14010845f
14004cd68:     	movq	%rcx, 0x1a0(%rsp)
14004cd70:     	movq	$0xc, 0x1a8(%rsp)
14004cd7c:     	leaq	0xbb68c(%rip), %r8      # 0x14010840f
14004cd83:     	movq	%r8, 0x1b8(%rsp)
14004cd8b:     	leaq	0x1e8(%rsp), %r8
14004cd93:     	movq	%r8, 0x1c0(%rsp)
14004cd9b:     	movq	$0x0, 0x168(%rsp)
14004cda7:     	movq	%rcx, 0x170(%rsp)
14004cdaf:     	movq	$0xc, 0x178(%rsp)
14004cdbb:     	movq	$0x0, 0x180(%rsp)
14004cdc7:     	leaq	0xbb677(%rip), %rcx     # 0x140108445
14004cdce:     	movq	%rcx, 0x188(%rsp)
14004cdd6:     	movq	$0x19, 0x190(%rsp)
14004cde2:     	movabsq	$0x7f00000001, %rcx     # imm = 0x7F00000001
14004cdec:     	movq	%rcx, 0x1b0(%rsp)
14004cdf4:     	movq	0xeacc5(%rip), %rcx     # 0x140137ac0
14004cdfb:     	cmpq	$0x2, %rcx
14004cdff:     	leaq	0xc973a(%rip), %r10     # 0x140116540
14004ce06:     	cmoveq	0xe423a(%rip), %r10     # 0x140131048
14004ce0e:     	leaq	0xc975b(%rip), %rcx     # 0x140116570
14004ce15:     	cmoveq	0xe4223(%rip), %rcx     # 0x140131040
14004ce1d:     	leaq	0x168(%rsp), %r8
14004ce25:     	movl	%edx, %r13d
14004ce28:     	movq	%r8, %rdx
14004ce2b:     	movl	%r15d, 0x278(%rsp)
14004ce33:     	movq	%rsi, %r15
14004ce36:     	movq	%r9, %rsi
14004ce39:     	movq	%r14, 0x1d8(%rsp)
14004ce41:     	movl	%edi, %r14d
14004ce44:     	movl	%eax, %edi
14004ce46:     	callq	*0x20(%r10)
14004ce4a:     	movl	%r13d, %edx
14004ce4d:     	movq	0x50(%rsp), %r13
14004ce52:     	movl	%edi, %eax
14004ce54:     	movl	%r14d, %edi
14004ce57:     	movq	0x1d8(%rsp), %r14
14004ce5f:     	movq	%rsi, %r9
14004ce62:     	movq	%r15, %rsi
14004ce65:     	movl	0x278(%rsp), %r15d
14004ce6d:     	jmp	0x14004d343 <.text+0x4c343>
14004ce72:     	movzbl	0x101(%rsp), %ecx
14004ce7a:     	cmpl	$0xff, %ecx
14004ce80:     	je	0x14004d822 <.text+0x4c822>
14004ce86:     	movq	0xc0(%r13), %rax
14004ce8d:     	movq	0x5f8(%rax), %rax
14004ce94:     	testl	%ecx, %ecx
14004ce96:     	je	0x14004d829 <.text+0x4c829>
14004ce9c:     	cmpl	$0x1, %ecx
14004ce9f:     	jne	0x14004d82c <.text+0x4c82c>
14004cea5:     	movl	%eax, %eax
14004cea7:     	jmp	0x14004d82c <.text+0x4c82c>
14004ceac:     	andb	$0xf, %r9b
14004ceb0:     	movq	%rdi, %r13
14004ceb3:     	movl	%r12d, %r8d
14004ceb6:     	andb	$0x1, %r8b
14004ceba:     	leaq	0x1e8(%rsp), %rcx
14004cec2:     	movq	%r13, %rdx
14004cec5:     	callq	0x14008ef90 <.text+0x8df90>
14004ceca:     	cmpl	$-0x1, 0x1e8(%rsp)
14004ced2:     	je	0x14004d713 <.text+0x4c713>
14004ced8:     	movq	0x220(%rsp), %rax
14004cee0:     	movq	%rax, 0x128(%rsp)
14004cee8:     	movq	0x218(%rsp), %rax
14004cef0:     	movq	%rax, 0x120(%rsp)
14004cef8:     	movq	0x210(%rsp), %rax
14004cf00:     	movq	%rax, 0x118(%rsp)
14004cf08:     	movq	0x208(%rsp), %rax
14004cf10:     	movq	%rax, 0x110(%rsp)
14004cf18:     	movq	0x200(%rsp), %rax
14004cf20:     	movq	%rax, 0x108(%rsp)
14004cf28:     	movq	0x1f8(%rsp), %rax
14004cf30:     	movq	%rax, 0x100(%rsp)
14004cf38:     	movq	0x1e8(%rsp), %rax
14004cf40:     	movq	0x1f0(%rsp), %rcx
14004cf48:     	movq	%rcx, 0xf8(%rsp)
14004cf50:     	movq	%rax, 0xf0(%rsp)
14004cf58:     	movq	0xead91(%rip), %rax     # 0x140137cf0
14004cf5f:     	testq	%rax, %rax
14004cf62:     	je	0x14004d25c <.text+0x4c25c>
14004cf68:     	leaq	0xf0(%rsp), %rax
14004cf70:     	movq	%rax, 0x240(%rsp)
14004cf78:     	leaq	0x42551(%rip), %rax     # 0x14008f4d0 <.text+0x8e4d0>
14004cf7f:     	movq	%rax, 0x248(%rsp)
14004cf87:     	movq	$0x1, 0x88(%rsp)
14004cf93:     	leaq	0xbc3ab(%rip), %rax     # 0x140109345
14004cf9a:     	movq	%rax, 0x90(%rsp)
14004cfa2:     	movq	$0xc, 0x98(%rsp)
14004cfae:     	leaq	0xbc335(%rip), %rcx     # 0x1401092ea
14004cfb5:     	movq	%rcx, 0xa8(%rsp)
14004cfbd:     	leaq	0x240(%rsp), %rcx
14004cfc5:     	movq	%rcx, 0xb0(%rsp)
14004cfcd:     	movq	$0x0, 0x58(%rsp)
14004cfd6:     	movq	%rax, 0x60(%rsp)
14004cfdb:     	movq	$0xc, 0x68(%rsp)
14004cfe4:     	movq	$0x0, 0x70(%rsp)
14004cfed:     	leaq	0xbc337(%rip), %rax     # 0x14010932b
14004cff4:     	movq	%rax, 0x78(%rsp)
14004cff9:     	movq	$0x19, 0x80(%rsp)
14004d005:     	movabsq	$0x11b00000001, %rax    # imm = 0x11B00000001
14004d00f:     	movq	%rax, 0xa0(%rsp)
14004d017:     	movq	0xeaaa2(%rip), %rax     # 0x140137ac0
14004d01e:     	cmpq	$0x2, %rax
14004d022:     	leaq	0xc9517(%rip), %rax     # 0x140116540
14004d029:     	cmoveq	0xe4017(%rip), %rax     # 0x140131048
14004d031:     	leaq	0xc9538(%rip), %rcx     # 0x140116570
14004d038:     	cmoveq	0xe4000(%rip), %rcx     # 0x140131040
14004d040:     	leaq	0x58(%rsp), %rdx
14004d045:     	jmp	0x14004d259 <.text+0x4c259>
14004d04a:     	movq	0xeac9f(%rip), %rax     # 0x140137cf0
14004d051:     	movb	$0x1, %sil
14004d054:     	testq	%rax, %rax
14004d057:     	je	0x14004daf2 <.text+0x4caf2>
14004d05d:     	movl	$0x578, %eax            # imm = 0x578
14004d062:     	addq	0xc8(%r13), %rax
14004d069:     	movq	%rax, 0x1e8(%rsp)
14004d071:     	leaq	-0x2a528(%rip), %rax    # 0x140022b50 <.text+0x21b50>
14004d078:     	movq	%rax, 0x1f0(%rsp)
14004d080:     	leaq	0x168(%rsp), %rax
14004d088:     	jmp	0x14004c66f <.text+0x4b66f>
14004d08d:     	xorl	%r8d, %r8d
14004d090:     	jmp	0x14004d095 <.text+0x4c095>
14004d092:     	movb	$0x2, %r8b
14004d095:     	movq	0xc8(%r13), %rsi
14004d09c:     	cmpq	$0x0, 0x78(%rsi)
14004d0a1:     	movl	%r14d, %r12d
14004d0a4:     	je	0x14004d264 <.text+0x4c264>
14004d0aa:     	movq	0x8(%r13), %rax
14004d0ae:     	shlq	$0x20, %rax
14004d0b2:     	movl	0x5f8(%rsi), %r9d
14004d0b9:     	orq	%rax, %r9
14004d0bc:     	leaq	0x240(%rsp), %rcx
14004d0c4:     	movq	%r13, %rdx
14004d0c7:     	callq	0x140056240 <.text+0x55240>
14004d0cc:     	movzbl	0x240(%rsp), %eax
14004d0d4:     	cmpl	$0xfe, %eax
14004d0d9:     	je	0x14004d7a9 <.text+0x4c7a9>
14004d0df:     	cmpl	$0xff, %eax
14004d0e4:     	je	0x14004d29a <.text+0x4c29a>
14004d0ea:     	movq	0x270(%rsp), %rax
14004d0f2:     	movq	%rax, 0x218(%rsp)
14004d0fa:     	movq	0x268(%rsp), %rax
14004d102:     	movq	%rax, 0x210(%rsp)
14004d10a:     	movq	0x260(%rsp), %rax
14004d112:     	movq	%rax, 0x208(%rsp)
14004d11a:     	movq	0x258(%rsp), %rax
14004d122:     	movq	%rax, 0x200(%rsp)
14004d12a:     	movq	0x250(%rsp), %rax
14004d132:     	movq	%rax, 0x1f8(%rsp)
14004d13a:     	movq	0x240(%rsp), %rax
14004d142:     	movq	0x248(%rsp), %rcx
14004d14a:     	movq	%rcx, 0x1f0(%rsp)
14004d152:     	movq	%rax, 0x1e8(%rsp)
14004d15a:     	movq	0xeab8f(%rip), %rax     # 0x140137cf0
14004d161:     	testq	%rax, %rax
14004d164:     	je	0x14004d25c <.text+0x4c25c>
14004d16a:     	leaq	0x1e8(%rsp), %rax
14004d172:     	movq	%rax, 0x2b8(%rsp)
14004d17a:     	leaq	0x7aaff(%rip), %rax     # 0x1400c7c80 <.text+0xc6c80>
14004d181:     	movq	%rax, 0x2c0(%rsp)
14004d189:     	movq	$0x1, 0x120(%rsp)
14004d195:     	leaq	0xbad84(%rip), %rax     # 0x140107f20
14004d19c:     	movq	%rax, 0x128(%rsp)
14004d1a4:     	movq	$0xa, 0x130(%rsp)
14004d1b0:     	leaq	0xbaf09(%rip), %rcx     # 0x1401080c0
14004d1b7:     	movq	%rcx, 0x140(%rsp)
14004d1bf:     	leaq	0x2b8(%rsp), %rcx
14004d1c7:     	movq	%rcx, 0x148(%rsp)
14004d1cf:     	movq	$0x0, 0xf0(%rsp)
14004d1db:     	movq	%rax, 0xf8(%rsp)
14004d1e3:     	movq	$0xa, 0x100(%rsp)
14004d1ef:     	movq	$0x0, 0x108(%rsp)
14004d1fb:     	leaq	0xbacea(%rip), %rax     # 0x140107eec
14004d202:     	movq	%rax, 0x110(%rsp)
14004d20a:     	movq	$0x17, 0x118(%rsp)
14004d216:     	movabsq	$0x19f00000001, %rax    # imm = 0x19F00000001
14004d220:     	movq	%rax, 0x138(%rsp)
14004d228:     	movq	0xea891(%rip), %rax     # 0x140137ac0
14004d22f:     	cmpq	$0x2, %rax
14004d233:     	leaq	0xc9306(%rip), %rax     # 0x140116540
14004d23a:     	cmoveq	0xe3e06(%rip), %rax     # 0x140131048
14004d242:     	leaq	0xc9327(%rip), %rcx     # 0x140116570
14004d249:     	cmoveq	0xe3def(%rip), %rcx     # 0x140131040
14004d251:     	leaq	0xf0(%rsp), %rdx
14004d259:     	callq	*0x20(%rax)
14004d25c:     	movb	$0x1, %sil
14004d25f:     	jmp	0x14004daf2 <.text+0x4caf2>
14004d264:     	cmpb	$0x2, %r8b
14004d268:     	je	0x14004d29a <.text+0x4c29a>
14004d26a:     	movzbl	%r8b, %eax
14004d26e:     	cmpl	$0x1, %eax
14004d271:     	jne	0x14004d78b <.text+0x4c78b>
14004d277:     	movq	0xe8(%r13), %rdx
14004d27e:     	movzbl	0xeaa13(%rip), %eax     # 0x140137c98
14004d285:     	cmpb	$0x2, %al
14004d287:     	jne	0x14004ea6f <.text+0x4da6f>
14004d28d:     	testb	$0x1, 0xeaa01(%rip)     # 0x140137c95
14004d294:     	jne	0x14004d798 <.text+0x4c798>
14004d29a:     	movl	$0x80000301, %eax       # imm = 0x80000301
14004d29f:     	orq	$0x80c, %rax            # imm = 0x80C
14004d2a5:     	jmp	0x14004d7cf <.text+0x4c7cf>
14004d2aa:     	cmpl	$0x7ff, %edx            # imm = 0x7FF
14004d2b0:     	jbe	0x14004d72e <.text+0x4c72e>
14004d2b6:     	cmpl	$0xc00, %edx            # imm = 0xC00
14004d2bc:     	jb	0x14004d8ca <.text+0x4c8ca>
14004d2c2:     	movl	%edx, %eax
14004d2c4:     	andl	$-0x10, %eax
14004d2c7:     	cmpl	$0x200, %eax            # imm = 0x200
14004d2cc:     	je	0x14004e608 <.text+0x4d608>
14004d2d2:     	movq	%rdx, %rsi
14004d2d5:     	cmpl	$0x24f, %edx            # imm = 0x24F
14004d2db:     	jle	0x14004e431 <.text+0x4d431>
14004d2e1:     	movq	%rsi, %rdx
14004d2e4:     	leal	-0x250(%rsi), %eax
14004d2ea:     	cmpl	$0x27, %eax
14004d2ed:     	movq	0x50(%rsp), %r13
14004d2f2:     	ja	0x14004e8e8 <.text+0x4d8e8>
14004d2f8:     	movl	$0xff000301, %ecx       # imm = 0xFF000301
14004d2fd:     	btq	%rax, %rcx
14004d301:     	jb	0x14004e608 <.text+0x4d608>
14004d307:     	cmpq	$0x27, %rax
14004d30b:     	jne	0x14004e8e8 <.text+0x4d8e8>
14004d311:     	movb	$0x4, %al
14004d313:     	jmp	0x14004e9b7 <.text+0x4d9b7>
14004d318:     	cmpl	$0xd, %ebp
14004d31b:     	sete	%r10b
14004d31f:     	cmpl	$0x2, %r8d
14004d323:     	setb	%r11b
14004d327:     	testb	%r11b, %r10b
14004d32a:     	je	0x14004d754 <.text+0x4c754>
14004d330:     	movl	$0xd, %eax
14004d335:     	movl	%r8d, %ecx
14004d338:     	movq	%rbx, %r15
14004d33b:     	cpuid
14004d33d:     	xchgq	%rbx, %r15
14004d340:     	movl	%ecx, %r12d
14004d343:     	movl	%r12d, %r8d
14004d346:     	andl	$0x7fffffff, %r8d       # imm = 0x7FFFFFFF
14004d34d:     	cmpl	$0x1, %ebp
14004d350:     	cmovnel	%r12d, %r8d
14004d354:     	cmpl	$0x80000001, %ebp       # imm = 0x80000001
14004d35a:     	movl	0x1e4(%rsp), %r12d
14004d362:     	je	0x14004d39e <.text+0x4c39e>
14004d364:     	cmpl	$0x8000000a, %ebp       # imm = 0x8000000A
14004d36a:     	je	0x14004d385 <.text+0x4c385>
14004d36c:     	cmpl	$0x8000001f, %ebp       # imm = 0x8000001F
14004d372:     	jne	0x14004d3a5 <.text+0x4c3a5>
14004d374:     	andl	$0x1, %eax
14004d377:     	andl	$0xfff, %r15d           # imm = 0xFFF
14004d37e:     	xorl	%r8d, %r8d
14004d381:     	xorl	%edx, %edx
14004d383:     	jmp	0x14004d3a5 <.text+0x4c3a5>
14004d385:     	movzbl	0x66c(%rbx), %eax
14004d38c:     	movl	0x660(%rbx), %edx
14004d392:     	movl	0x668(%rbx), %r15d
14004d399:     	xorl	%r8d, %r8d
14004d39c:     	jmp	0x14004d3a5 <.text+0x4c3a5>
14004d39e:     	andl	$0xffffefff, %r8d       # imm = 0xFFFFEFFF
14004d3a5:     	movq	0x228(%rsp), %rbp
14004d3ad:     	movl	%eax, %eax
14004d3af:     	movq	%rax, 0x5f8(%r14)
14004d3b6:     	movl	%r15d, %eax
14004d3b9:     	movq	%rax, 0x10(%r13)
14004d3bd:     	movl	%r8d, %eax
14004d3c0:     	movq	%rax, (%r13)
14004d3c4:     	movl	%edx, %eax
14004d3c6:     	movq	%rax, 0x8(%r13)
14004d3ca:     	movq	%rsi, %rcx
14004d3cd:     	movl	%edi, %edx
14004d3cf:     	movq	%r13, %r8
14004d3d2:     	callq	0x14003fd40 <.text+0x3ed40>
14004d3d7:     	testb	%al, %al
14004d3d9:     	jne	0x14004d7ca <.text+0x4c7ca>
14004d3df:     	jmp	0x14004d822 <.text+0x4c822>
14004d3e4:     	movq	0x170(%rsp), %rax
14004d3ec:     	movzbl	0x184(%rsp), %ecx
14004d3f4:     	movq	0x178(%rsp), %rdx
14004d3fc:     	movzbl	%cl, %ecx
14004d3ff:     	cmpb	$0x20, %cl
14004d402:     	setb	%r8b
14004d406:     	movl	$0x60227d00, %r9d       # imm = 0x60227D00
14004d40c:     	shrl	%cl, %r9d
14004d40f:     	andb	%r8b, %r9b
14004d412:     	movzbl	%r9b, %r8d
14004d416:     	shll	$0xb, %r8d
14004d41a:     	movl	0x180(%rsp), %r9d
14004d422:     	jmp	0x14004c78f <.text+0x4b78f>
14004d427:     	movzwl	0x1f0(%rsp), %eax
14004d42f:     	leaq	0xd6826(%rip), %rcx     # 0x140123c5c
14004d436:     	movslq	(%rcx,%rax,4), %rax
14004d43a:     	addq	%rcx, %rax
14004d43d:     	jmpq	*%rax
14004d43f:     	movq	0x1f8(%rsp), %rdi
14004d447:     	movq	%rdi, 0x2b8(%rsp)
14004d44f:     	movq	%rbp, 0x228(%rsp)
14004d457:     	cmpq	$0x0, 0x900(%rbp)
14004d45f:     	je	0x14004e45a <.text+0x4d45a>
14004d465:     	movq	0x228(%rsp), %r15
14004d46d:     	leaq	0x900(%r15), %rax
14004d474:     	movq	%rax, 0x1d8(%rsp)
14004d47c:     	movq	0x50(%rsp), %rsi
14004d481:     	movq	0xc0(%rsi), %rdx
14004d488:     	movq	0xc8(%rsi), %r8
14004d48f:     	leaq	0x58(%rsp), %rbp
14004d494:     	movq	%rbp, %rcx
14004d497:     	callq	0x14007af30 <.text+0x79f30>
14004d49c:     	movq	0x878(%r15), %rax
14004d4a3:     	movq	0x880(%r15), %rcx
14004d4aa:     	movq	%r15, 0xc0(%rsp)
14004d4b2:     	movq	%rax, 0xc8(%rsp)
14004d4ba:     	movq	%rcx, 0xd0(%rsp)
14004d4c2:     	movq	%r13, 0x20(%rsp)
14004d4c7:     	leaq	0xf0(%rsp), %rcx
14004d4cf:     	movq	%rsi, %rdx
14004d4d2:     	movq	%rbp, %r8
14004d4d5:     	movq	%r12, %r9
14004d4d8:     	callq	0x14005c7e0 <.text+0x5b7e0>
14004d4dd:     	cmpl	$-0x1, 0xf0(%rsp)
14004d4e5:     	je	0x14004e47c <.text+0x4d47c>
14004d4eb:     	movq	0x120(%rsp), %rax
14004d4f3:     	movq	%rax, 0x198(%rsp)
14004d4fb:     	movq	0x118(%rsp), %rax
14004d503:     	movq	%rax, 0x190(%rsp)
14004d50b:     	movq	0x110(%rsp), %rax
14004d513:     	movq	%rax, 0x188(%rsp)
14004d51b:     	movq	0x108(%rsp), %rax
14004d523:     	movq	%rax, 0x180(%rsp)
14004d52b:     	movq	0x100(%rsp), %rax
14004d533:     	movq	%rax, 0x178(%rsp)
14004d53b:     	movq	0xf0(%rsp), %rax
14004d543:     	movq	0xf8(%rsp), %rcx
14004d54b:     	movq	%rcx, 0x170(%rsp)
14004d553:     	movq	%rax, 0x168(%rsp)
14004d55b:     	movq	0xea78e(%rip), %rax     # 0x140137cf0
14004d562:     	cmpq	$0x4, %rax
14004d566:     	jbe	0x14004d673 <.text+0x4c673>
14004d56c:     	leaq	0x2b8(%rsp), %rax
14004d574:     	movq	%rax, 0x240(%rsp)
14004d57c:     	leaq	-0x39503(%rip), %rax    # 0x140014080 <.text+0x13080>
14004d583:     	movq	%rax, 0x248(%rsp)
14004d58b:     	leaq	0x168(%rsp), %rax
14004d593:     	movq	%rax, 0x250(%rsp)
14004d59b:     	leaq	-0xb482(%rip), %rax     # 0x140042120 <.text+0x41120>
14004d5a2:     	movq	%rax, 0x258(%rsp)
14004d5aa:     	movq	$0x5, 0x88(%rsp)
14004d5b6:     	leaq	0xbabf6(%rip), %rax     # 0x1401081b3
14004d5bd:     	movq	%rax, 0x90(%rsp)
14004d5c5:     	movq	$0xa, 0x98(%rsp)
14004d5d1:     	leaq	0xbad13(%rip), %rcx     # 0x1401082eb
14004d5d8:     	movq	%rcx, 0xa8(%rsp)
14004d5e0:     	leaq	0x240(%rsp), %rcx
14004d5e8:     	movq	%rcx, 0xb0(%rsp)
14004d5f0:     	movq	$0x0, 0x58(%rsp)
14004d5f9:     	movq	%rax, 0x60(%rsp)
14004d5fe:     	movq	$0xa, 0x68(%rsp)
14004d607:     	movq	$0x0, 0x70(%rsp)
14004d610:     	leaq	0xbab84(%rip), %rax     # 0x14010819b
14004d617:     	movq	%rax, 0x78(%rsp)
14004d61c:     	movq	$0x17, 0x80(%rsp)
14004d628:     	movabsq	$0x8f00000001, %rax     # imm = 0x8F00000001
14004d632:     	movq	%rax, 0xa0(%rsp)
14004d63a:     	movq	0xea47f(%rip), %rax     # 0x140137ac0
14004d641:     	cmpq	$0x2, %rax
14004d645:     	leaq	0xc8ef4(%rip), %rax     # 0x140116540
14004d64c:     	cmoveq	0xe39f4(%rip), %rax     # 0x140131048
14004d654:     	leaq	0xc8f15(%rip), %rcx     # 0x140116570
14004d65b:     	cmoveq	0xe39dd(%rip), %rcx     # 0x140131040
14004d663:     	leaq	0x58(%rsp), %rdx
14004d668:     	callq	*0x20(%rax)
14004d66b:     	movq	0x2b8(%rsp), %rdi
14004d673:     	movq	0x228(%rsp), %rcx
14004d67b:     	movq	0x1d8(%rsp), %rdx
14004d683:     	movq	%rdi, %r8
14004d686:     	callq	0x1400aceb0 <.text+0xabeb0>
14004d68b:     	xorl	%esi, %esi
14004d68d:     	movq	0x50(%rsp), %r13
14004d692:     	movq	0x228(%rsp), %rbp
14004d69a:     	movl	%r14d, %r12d
14004d69d:     	jmp	0x14004daf2 <.text+0x4caf2>
14004d6a2:     	movq	0x50(%rsp), %r13
14004d6a7:     	movq	0x228(%rsp), %rbp
14004d6af:     	movl	0x1e4(%rsp), %r12d
14004d6b7:     	movq	%r9, %rdx
14004d6ba:     	movzbl	%r11b, %ecx
14004d6be:     	cmpb	$0x20, %cl
14004d6c1:     	setb	%al
14004d6c4:     	movl	$0x60227d00, %r9d       # imm = 0x60227D00
14004d6ca:     	shrl	%cl, %r9d
14004d6cd:     	andb	%al, %r9b
14004d6d0:     	movzbl	%r9b, %eax
14004d6d4:     	shll	$0xb, %eax
14004d6d7:     	shlq	$0x20, %r8
14004d6db:     	orq	%rcx, %r8
14004d6de:     	orq	%rax, %r8
14004d6e1:     	movl	$0x80000301, %eax       # imm = 0x80000301
14004d6e6:     	addq	%r8, %rax
14004d6e9:     	decq	%rax
14004d6ec:     	movq	%rax, 0x150(%rsp)
14004d6f4:     	movq	%rdx, 0x158(%rsp)
14004d6fc:     	movq	0x308(%rsp), %rax
14004d704:     	movq	%rax, 0x160(%rsp)
14004d70c:     	xorl	%esi, %esi
14004d70e:     	jmp	0x14004daf2 <.text+0x4caf2>
14004d713:     	cmpl	$0x1, 0x1f0(%rsp)
14004d71b:     	jne	0x14004d7ea <.text+0x4c7ea>
14004d721:     	movq	0x1f8(%rsp), %rcx
14004d729:     	jmp	0x14004d80e <.text+0x4c80e>
14004d72e:     	cmpl	$0x2fe, %edx            # imm = 0x2FE
14004d734:     	jg	0x14004d8b2 <.text+0x4c8b2>
14004d73a:     	cmpl	$0x1b, %edx
14004d73d:     	je	0x14004d8ca <.text+0x4c8ca>
14004d743:     	cmpl	$0xfe, %edx
14004d749:     	je	0x14004e608 <.text+0x4d608>
14004d74f:     	jmp	0x14004d2c2 <.text+0x4c2c2>
14004d754:     	movl	%ebp, %r10d
14004d757:     	andl	$0xffffff00, %r10d      # imm = 0xFFFFFF00
14004d75e:     	movl	%ecx, %r8d
14004d761:     	andl	$-0x9, %r8d
14004d765:     	cmpl	$0x80000001, %ebp       # imm = 0x80000001
14004d76b:     	cmovnel	%ecx, %r8d
14004d76f:     	cmpl	$0x40000000, %r10d      # imm = 0x40000000
14004d776:     	jne	0x14004d354 <.text+0x4c354>
14004d77c:     	xorl	%r8d, %r8d
14004d77f:     	xorl	%eax, %eax
14004d781:     	xorl	%r15d, %r15d
14004d784:     	xorl	%edx, %edx
14004d786:     	jmp	0x14004d354 <.text+0x4c354>
14004d78b:     	rdtsc
14004d78d:     	shlq	$0x20, %rdx
14004d791:     	orq	%rax, %rdx
14004d794:     	addq	0x50(%rsi), %rdx
14004d798:     	movl	%edx, %eax
14004d79a:     	movq	%rax, 0x5f8(%rsi)
14004d7a1:     	shrq	$0x20, %rdx
14004d7a5:     	movq	%rdx, 0x8(%r13)
14004d7a9:     	movq	0x180(%rsp), %rcx
14004d7b1:     	movzbl	0x1d0(%rsp), %edx
14004d7b9:     	movq	0x68(%rsp), %r9
14004d7be:     	movq	%r13, %r8
14004d7c1:     	callq	0x14003fd40 <.text+0x3ed40>
14004d7c6:     	testb	%al, %al
14004d7c8:     	je	0x14004d822 <.text+0x4c822>
14004d7ca:     	movl	$0x80000301, %eax       # imm = 0x80000301
14004d7cf:     	movq	%rax, 0x150(%rsp)
14004d7d7:     	movq	$0x0, 0x158(%rsp)
14004d7e3:     	xorl	%esi, %esi
14004d7e5:     	jmp	0x14004daf2 <.text+0x4caf2>
14004d7ea:     	movq	0x180(%rsp), %rcx
14004d7f2:     	movzbl	0x1d0(%rsp), %edx
14004d7fa:     	movq	%r13, %r8
14004d7fd:     	movq	%rsi, %r9
14004d800:     	callq	0x14003fd40 <.text+0x3ed40>
14004d805:     	movl	$0x80000301, %ecx       # imm = 0x80000301
14004d80a:     	testb	%al, %al
14004d80c:     	je	0x14004d822 <.text+0x4c822>
14004d80e:     	movq	%rcx, 0x150(%rsp)
14004d816:     	movq	$0x0, 0x158(%rsp)
14004d822:     	xorl	%esi, %esi
14004d824:     	jmp	0x14004daf2 <.text+0x4caf2>
14004d829:     	movzwl	%ax, %eax
14004d82c:     	xorl	%esi, %esi
14004d82e:     	addq	$-0x7a, %r15
14004d832:     	cmpq	$0x9, %r15
14004d836:     	ja	0x14004daf2 <.text+0x4caf2>
14004d83c:     	movq	0xf8(%rsp), %r14
14004d844:     	movzbl	0x100(%rsp), %ecx
14004d84c:     	leaq	0xd6421(%rip), %rdx     # 0x140123c74
14004d853:     	movslq	(%rdx,%r15,4), %r8
14004d857:     	addq	%rdx, %r8
14004d85a:     	jmpq	*%r8
14004d85d:     	cmpb	$0x3, %cl
14004d860:     	jne	0x14004b862 <.text+0x4a862>
14004d866:     	movq	0x50(%rsp), %rcx
14004d86b:     	movl	(%rcx), %ecx
14004d86d:     	movq	%rax, 0x170(%rsp)
14004d875:     	movl	%ecx, 0x16c(%rsp)
14004d87c:     	movb	$0x5, %al
14004d87e:     	jmp	0x14004dc78 <.text+0x4cc78>
14004d883:     	movzbl	0xf8(%rsp), %r9d
14004d88c:     	movl	0x1e4(%rsp), %r12d
14004d894:     	jmp	0x14004ceb3 <.text+0x4beb3>
14004d899:     	movl	$0x3, %eax
14004d89e:     	testb	$0x7, %dl
14004d8a1:     	jne	0x14004d96b <.text+0x4c96b>
14004d8a7:     	movl	$0x778, %r9d            # imm = 0x778
14004d8ad:     	jmp	0x14004d932 <.text+0x4c932>
14004d8b2:     	cmpl	$0x2ff, %edx            # imm = 0x2FF
14004d8b8:     	je	0x14004e608 <.text+0x4d608>
14004d8be:     	cmpl	$0x6e0, %edx            # imm = 0x6E0
14004d8c4:     	jne	0x14004d2c2 <.text+0x4c2c2>
14004d8ca:     	movl	%edx, 0x2ec(%rsp)
14004d8d1:     	movq	0xc8(%r13), %rsi
14004d8d8:     	cmpq	$0x0, 0x78(%rsi)
14004d8dd:     	je	0x14004dcc8 <.text+0x4ccc8>
14004d8e3:     	movq	0x8(%r13), %rax
14004d8e7:     	movq	0xc0(%r13), %rcx
14004d8ee:     	shlq	$0x20, %rax
14004d8f2:     	movl	0x5f8(%rsi), %r8d
14004d8f9:     	orq	%rax, %r8
14004d8fc:     	movq	0x50(%rcx), %r9
14004d900:     	leaq	0x240(%rsp), %rcx
14004d908:     	callq	0x1400dea50 <.text+0xdda50>
14004d90d:     	movzbl	0x240(%rsp), %eax
14004d915:     	cmpb	$-0x1, %al
14004d917:     	jne	0x14004dd5e <.text+0x4cd5e>
14004d91d:     	jmp	0x14004e3e8 <.text+0x4d3e8>
14004d922:     	movl	$0x3, %eax
14004d927:     	testb	$0x7, %dl
14004d92a:     	jne	0x14004d96b <.text+0x4c96b>
14004d92c:     	movl	$0x948, %r9d            # imm = 0x948
14004d932:     	movl	$0x4, %eax
14004d937:     	cmpq	%r9, %r8
14004d93a:     	jb	0x14004d96b <.text+0x4c96b>
14004d93c:     	leaq	0x1540(%rbx), %r9
14004d943:     	movw	%cx, 0x30(%rsp)
14004d948:     	movq	%rdx, 0x28(%rsp)
14004d94d:     	movq	%rbx, 0x20(%rsp)
14004d952:     	leaq	0x1e8(%rsp), %r8
14004d95a:     	movq	%r13, %rcx
14004d95d:     	movq	%r12, %rdx
14004d960:     	movq	%r10, %r14
14004d963:     	callq	0x140057580 <.text+0x56580>
14004d968:     	movq	%r14, %r10
14004d96b:     	movq	%rax, 0x2b8(%rsp)
14004d973:     	movq	0xea376(%rip), %rcx     # 0x140137cf0
14004d97a:     	cmpq	$0x5, %rcx
14004d97e:     	jb	0x14004daa3 <.text+0x4caa3>
14004d984:     	leaq	0x2d8(%rsp), %rax
14004d98c:     	movq	%rax, 0xf0(%rsp)
14004d994:     	leaq	-0x2ae4b(%rip), %rax    # 0x140022b50 <.text+0x21b50>
14004d99b:     	movq	%rax, 0xf8(%rsp)
14004d9a3:     	leaq	0x2b8(%rsp), %rax
14004d9ab:     	movq	%rax, 0x100(%rsp)
14004d9b3:     	leaq	0xde06(%rip), %rax      # 0x14005b7c0 <.text+0x5a7c0>
14004d9ba:     	movq	%rax, 0x108(%rsp)
14004d9c2:     	movq	$0x5, 0x198(%rsp)
14004d9ce:     	leaq	0xbaa2a(%rip), %rax     # 0x1401083ff
14004d9d5:     	movq	%rax, 0x1a0(%rsp)
14004d9dd:     	movq	$0x10, 0x1a8(%rsp)
14004d9e9:     	leaq	0xba9ba(%rip), %rcx     # 0x1401083aa
14004d9f0:     	movq	%rcx, 0x1b8(%rsp)
14004d9f8:     	leaq	0xf0(%rsp), %rcx
14004da00:     	movq	%rcx, 0x1c0(%rsp)
14004da08:     	movq	$0x0, 0x168(%rsp)
14004da14:     	movq	%rax, 0x170(%rsp)
14004da1c:     	movq	$0x10, 0x178(%rsp)
14004da28:     	movq	$0x0, 0x180(%rsp)
14004da34:     	leaq	0xba9a6(%rip), %rax     # 0x1401083e1
14004da3b:     	movq	%rax, 0x188(%rsp)
14004da43:     	movq	$0x1d, 0x190(%rsp)
14004da4f:     	movabsq	$0x6a00000001, %rax     # imm = 0x6A00000001
14004da59:     	movq	%rax, 0x1b0(%rsp)
14004da61:     	movq	0xea058(%rip), %rax     # 0x140137ac0
14004da68:     	cmpq	$0x2, %rax
14004da6c:     	leaq	0xc8acd(%rip), %rax     # 0x140116540
14004da73:     	cmoveq	0xe35cd(%rip), %rax     # 0x140131048
14004da7b:     	leaq	0xc8aee(%rip), %rcx     # 0x140116570
14004da82:     	cmoveq	0xe35b6(%rip), %rcx     # 0x140131040
14004da8a:     	leaq	0x168(%rsp), %rdx
14004da92:     	movq	%r10, %r14
14004da95:     	callq	*0x20(%rax)
14004da98:     	movq	%r14, %r10
14004da9b:     	movq	0x2b8(%rsp), %rax
14004daa3:     	leaq	0xe9d4e(%rip), %rcx     # 0x1401377f8
14004daaa:     	lock
14004daab:     	incq	(%rcx,%rax,8)
14004daaf:     	movq	0xc8(%r13), %rcx
14004dab6:     	movq	%rax, 0x5f8(%rcx)
14004dabd:     	movq	%rsi, %rcx
14004dac0:     	movl	%ebp, %edx
14004dac2:     	movq	%r13, %r8
14004dac5:     	movq	%r10, %r9
14004dac8:     	callq	0x14003fd40 <.text+0x3ed40>
14004dacd:     	testb	%al, %al
14004dacf:     	je	0x14004daea <.text+0x4caea>
14004dad1:     	movl	$0x80000301, %eax       # imm = 0x80000301
14004dad6:     	movq	%rax, 0x150(%rsp)
14004dade:     	movq	$0x0, 0x158(%rsp)
14004daea:     	xorl	%esi, %esi
14004daec:     	movq	%r12, %rbp
14004daef:     	movl	%edi, %r12d
14004daf2:     	leaq	0x2ae8(%rbx), %rdi
14004daf9:     	movq	0x158(%rsp), %rax
14004db01:     	cmpq	$0x2, %rax
14004db05:     	je	0x14004dbd8 <.text+0x4cbd8>
14004db0b:     	movq	0x150(%rsp), %rcx
14004db13:     	movq	0x160(%rsp), %rdx
14004db1b:     	movzbl	0xef(%rsp), %r8d
14004db24:     	movq	%rdx, 0x40(%rsp)
14004db29:     	movq	%rax, 0x38(%rsp)
14004db2e:     	movq	%rcx, 0x30(%rsp)
14004db33:     	movb	%r8b, 0x28(%rsp)
14004db38:     	movq	%rdi, 0x20(%rsp)
14004db3d:     	leaq	0x58(%rsp), %rcx
14004db42:     	movq	%rbx, %rdx
14004db45:     	movq	%r13, %r8
14004db48:     	movq	%rbp, %r9
14004db4b:     	callq	0x14008b900 <.text+0x8a900>
14004db50:     	movl	0x58(%rsp), %eax
14004db54:     	cmpl	$-0x1, %eax
14004db57:     	je	0x14004dbd8 <.text+0x4cbd8>
14004db59:     	movl	0x5c(%rsp), %ecx
14004db5d:     	movzwl	0x60(%rsp), %edx
14004db62:     	movzwl	0x62(%rsp), %r8d
14004db68:     	movq	0x64(%rsp), %r9
14004db6d:     	movq	%r9, 0x280(%rsp)
14004db75:     	movl	0x6c(%rsp), %r9d
14004db7a:     	movl	%r9d, 0x288(%rsp)
14004db82:     	movq	0x70(%rsp), %r9
14004db87:     	movq	%r9, 0x290(%rsp)
14004db8f:     	movq	0x78(%rsp), %r9
14004db94:     	movq	%r9, 0x298(%rsp)
14004db9c:     	movq	0x80(%rsp), %r9
14004dba4:     	movq	%r9, 0x2a0(%rsp)
14004dbac:     	movq	0x88(%rsp), %r9
14004dbb4:     	movq	%r9, 0x2a8(%rsp)
14004dbbc:     	movq	0x90(%rsp), %r9
14004dbc4:     	movq	%r9, 0x2b0(%rsp)
14004dbcc:     	movl	%ecx, %r9d
14004dbcf:     	shrl	$0x8, %r9d
14004dbd3:     	jmp	0x140048ed5 <.text+0x47ed5>
14004dbd8:     	cmpb	$0x6, %r12b
14004dbdc:     	setne	%al
14004dbdf:     	orb	%sil, %al
14004dbe2:     	jne	0x14004dc1e <.text+0x4cc1e>
14004dbe4:     	movzbl	0x140f(%rbx), %eax
14004dbeb:     	cmpb	$-0x1, %al
14004dbed:     	je	0x14004dc1e <.text+0x4cc1e>
14004dbef:     	cmpb	0xef(%rsp), %al
14004dbf6:     	jne	0x14004dc1e <.text+0x4cc1e>
14004dbf8:     	movq	%rbx, 0x58(%rsp)
14004dbfd:     	movq	%r13, 0x60(%rsp)
14004dc02:     	movq	%rdi, 0x68(%rsp)
14004dc07:     	leaq	0xef(%rsp), %rax
14004dc0f:     	movq	%rax, 0x70(%rsp)
14004dc14:     	leaq	0x58(%rsp), %rcx
14004dc19:     	callq	0x14005dce0 <.text+0x5cce0>
14004dc1e:     	testb	%sil, %sil
14004dc21:     	jne	0x14004ca09 <.text+0x4ba09>
14004dc27:     	jmp	0x14004cb8d <.text+0x4bb8d>
14004dc2c:     	cmpb	$0x1, %cl
14004dc2f:     	jne	0x14004b862 <.text+0x4a862>
14004dc35:     	movq	%rax, 0x170(%rsp)
14004dc3d:     	xorl	%eax, %eax
14004dc3f:     	jmp	0x14004dc78 <.text+0x4cc78>
14004dc41:     	testb	%cl, %cl
14004dc43:     	jne	0x14004b862 <.text+0x4a862>
14004dc49:     	movq	%rax, 0x170(%rsp)
14004dc51:     	movq	%r14, 0x178(%rsp)
14004dc59:     	movb	$0x1, 0x169(%rsp)
14004dc61:     	movb	$0x4, %al
14004dc63:     	jmp	0x14004dc78 <.text+0x4cc78>
14004dc65:     	cmpb	$0x2, %cl
14004dc68:     	jne	0x14004b862 <.text+0x4a862>
14004dc6e:     	movq	%rax, 0x170(%rsp)
14004dc76:     	movb	$0x1, %al
14004dc78:     	movb	%al, 0x168(%rsp)
14004dc7f:     	leaq	0x60(%rsp), %rcx
14004dc84:     	movq	0x50(%rsp), %r13
14004dc89:     	movq	0xc8(%r13), %rdx
14004dc90:     	callq	0x14003fb60 <.text+0x3eb60>
14004dc95:     	movq	%r14, 0x58(%rsp)
14004dc9a:     	leaq	0x150(%rsp), %rax
14004dca2:     	movq	%rax, 0x28(%rsp)
14004dca7:     	movq	%rdi, 0x20(%rsp)
14004dcac:     	leaq	0x168(%rsp), %r9
14004dcb4:     	jmp	0x14004cc07 <.text+0x4bc07>
14004dcb9:     	xorl	%esi, %esi
14004dcbb:     	movl	0x1e4(%rsp), %r12d
14004dcc3:     	jmp	0x14004daf2 <.text+0x4caf2>
14004dcc8:     	movq	0xc0(%r13), %rax
14004dccf:     	movq	0x50(%rax), %r8
14004dcd3:     	leaq	0xf0(%rsp), %rcx
14004dcdb:     	callq	0x1400dd640 <.text+0xdc640>
14004dce0:     	cmpb	$-0x1, 0xf0(%rsp)
14004dce8:     	je	0x14004e3ca <.text+0x4d3ca>
14004dcee:     	movq	0x120(%rsp), %rax
14004dcf6:     	movq	%rax, 0x270(%rsp)
14004dcfe:     	movq	0x118(%rsp), %rax
14004dd06:     	movq	%rax, 0x268(%rsp)
14004dd0e:     	movq	0x110(%rsp), %rax
14004dd16:     	movq	%rax, 0x260(%rsp)
14004dd1e:     	movq	0x108(%rsp), %rax
14004dd26:     	movq	%rax, 0x258(%rsp)
14004dd2e:     	movq	0x100(%rsp), %rax
14004dd36:     	movq	%rax, 0x250(%rsp)
14004dd3e:     	movq	0xf0(%rsp), %rax
14004dd46:     	movq	0xf8(%rsp), %rcx
14004dd4e:     	movq	%rcx, 0x248(%rsp)
14004dd56:     	movq	%rax, 0x240(%rsp)
14004dd5e:     	cmpb	$0xe, %al
14004dd60:     	jne	0x14004dd72 <.text+0x4cd72>
14004dd62:     	movl	$0x80000301, %eax       # imm = 0x80000301
14004dd67:     	orq	$0x80c, %rax            # imm = 0x80C
14004dd6d:     	jmp	0x14004e40e <.text+0x4d40e>
14004dd72:     	movq	0x270(%rsp), %rax
14004dd7a:     	movq	%rax, 0x218(%rsp)
14004dd82:     	movq	0x268(%rsp), %rax
14004dd8a:     	movq	%rax, 0x210(%rsp)
14004dd92:     	movq	0x260(%rsp), %rax
14004dd9a:     	movq	%rax, 0x208(%rsp)
14004dda2:     	movq	0x258(%rsp), %rax
14004ddaa:     	movq	%rax, 0x200(%rsp)
14004ddb2:     	movq	0x250(%rsp), %rax
14004ddba:     	movq	%rax, 0x1f8(%rsp)
14004ddc2:     	movq	0x240(%rsp), %rax
14004ddca:     	movq	0x248(%rsp), %rcx
14004ddd2:     	movq	%rcx, 0x1f0(%rsp)
14004ddda:     	movq	%rax, 0x1e8(%rsp)
14004dde2:     	movq	0xe9f07(%rip), %rax     # 0x140137cf0
14004dde9:     	testq	%rax, %rax
14004ddec:     	je	0x14004df03 <.text+0x4cf03>
14004ddf2:     	leaq	0x2ec(%rsp), %rax
14004ddfa:     	movq	%rax, 0x2b8(%rsp)
14004de02:     	leaq	-0x2a619(%rip), %rax    # 0x1400237f0 <.text+0x227f0>
14004de09:     	movq	%rax, 0x2c0(%rsp)
14004de11:     	leaq	0x1e8(%rsp), %rax
14004de19:     	movq	%rax, 0x2c8(%rsp)
14004de21:     	leaq	0x79e58(%rip), %rax     # 0x1400c7c80 <.text+0xc6c80>
14004de28:     	movq	%rax, 0x2d0(%rsp)
14004de30:     	movq	$0x1, 0x120(%rsp)
14004de3c:     	leaq	0xba0dd(%rip), %rax     # 0x140107f20
14004de43:     	movq	%rax, 0x128(%rsp)
14004de4b:     	movq	$0xa, 0x130(%rsp)
14004de57:     	leaq	0xba1ae(%rip), %rcx     # 0x14010800c
14004de5e:     	movq	%rcx, 0x140(%rsp)
14004de66:     	leaq	0x2b8(%rsp), %rcx
14004de6e:     	movq	%rcx, 0x148(%rsp)
14004de76:     	movq	$0x0, 0xf0(%rsp)
14004de82:     	movq	%rax, 0xf8(%rsp)
14004de8a:     	movq	$0xa, 0x100(%rsp)
14004de96:     	movq	$0x0, 0x108(%rsp)
14004dea2:     	leaq	0xba043(%rip), %rax     # 0x140107eec
14004dea9:     	movq	%rax, 0x110(%rsp)
14004deb1:     	movq	$0x17, 0x118(%rsp)
14004debd:     	movabsq	$0x2a200000001, %rax    # imm = 0x2A200000001
14004dec7:     	movq	%rax, 0x138(%rsp)
14004decf:     	movq	0xe9bea(%rip), %rax     # 0x140137ac0
14004ded6:     	cmpq	$0x2, %rax
14004deda:     	leaq	0xc865f(%rip), %rax     # 0x140116540
14004dee1:     	cmoveq	0xe315f(%rip), %rax     # 0x140131048
14004dee9:     	leaq	0xc8680(%rip), %rcx     # 0x140116570
14004def0:     	cmoveq	0xe3148(%rip), %rcx     # 0x140131040
14004def8:     	leaq	0xf0(%rsp), %rdx
14004df00:     	callq	*0x20(%rax)
14004df03:     	movb	$0x1, %sil
14004df06:     	jmp	0x14004e424 <.text+0x4d424>
14004df0b:     	movzwl	0x1f2(%rsp), %r8d
14004df14:     	movb	$0x2, 0x63(%rsp)
14004df19:     	leaq	0x150(%rsp), %rax
14004df21:     	movq	%rax, 0x30(%rsp)
14004df26:     	movq	%rdi, 0x28(%rsp)
14004df2b:     	movq	%r13, 0x20(%rsp)
14004df30:     	movq	0x50(%rsp), %r13
14004df35:     	movq	%r13, %rcx
14004df38:     	movq	%rbp, %rdx
14004df3b:     	movq	%r12, %r9
14004df3e:     	callq	0x14005c460 <.text+0x5b460>
14004df43:     	jmp	0x14004df67 <.text+0x4cf67>
14004df45:     	movb	$0x2, 0x63(%rsp)
14004df4a:     	leaq	0x58(%rsp), %r8
14004df4f:     	leaq	0x150(%rsp), %r9
14004df57:     	movq	0x50(%rsp), %r13
14004df5c:     	movq	%r13, %rcx
14004df5f:     	movq	%rbp, %rdx
14004df62:     	callq	0x14005c090 <.text+0x5b090>
14004df67:     	movl	%eax, %esi
14004df69:     	movl	%r14d, %r12d
14004df6c:     	jmp	0x14004daf2 <.text+0x4caf2>
14004df71:     	movq	%r12, 0xf0(%rsp)
14004df79:     	movq	0xe9d70(%rip), %rax     # 0x140137cf0
14004df80:     	testq	%rax, %rax
14004df83:     	je	0x14004e071 <.text+0x4d071>
14004df89:     	leaq	0xf0(%rsp), %rax
14004df91:     	movq	%rax, 0x168(%rsp)
14004df99:     	leaq	-0x39f20(%rip), %rax    # 0x140014080 <.text+0x13080>
14004dfa0:     	movq	%rax, 0x170(%rsp)
14004dfa8:     	movq	$0x1, 0x88(%rsp)
14004dfb4:     	leaq	0xba1f8(%rip), %rax     # 0x1401081b3
14004dfbb:     	movq	%rax, 0x90(%rsp)
14004dfc3:     	movq	$0xa, 0x98(%rsp)
14004dfcf:     	leaq	0xba126(%rip), %rcx     # 0x1401080fc
14004dfd6:     	movq	%rcx, 0xa8(%rsp)
14004dfde:     	leaq	0x168(%rsp), %rcx
14004dfe6:     	movq	%rcx, 0xb0(%rsp)
14004dfee:     	movq	$0x0, 0x58(%rsp)
14004dff7:     	movq	%rax, 0x60(%rsp)
14004dffc:     	movq	$0xa, 0x68(%rsp)
14004e005:     	movq	$0x0, 0x70(%rsp)
14004e00e:     	leaq	0xba186(%rip), %rax     # 0x14010819b
14004e015:     	movq	%rax, 0x78(%rsp)
14004e01a:     	movq	$0x17, 0x80(%rsp)
14004e026:     	movabsq	$0xf400000001, %rax     # imm = 0xF400000001
14004e030:     	movq	%rax, 0xa0(%rsp)
14004e038:     	movq	0xe9a81(%rip), %rax     # 0x140137ac0
14004e03f:     	cmpq	$0x2, %rax
14004e043:     	leaq	0xc84f6(%rip), %rax     # 0x140116540
14004e04a:     	cmoveq	0xe2ff6(%rip), %rax     # 0x140131048
14004e052:     	leaq	0xc8517(%rip), %rcx     # 0x140116570
14004e059:     	cmoveq	0xe2fdf(%rip), %rcx     # 0x140131040
14004e061:     	leaq	0x58(%rsp), %rdx
14004e066:     	callq	*0x20(%rax)
14004e069:     	movq	0xf0(%rsp), %r12
14004e071:     	movabsq	$0x380000b0e, %rax      # imm = 0x380000B0E
14004e07b:     	movq	%rax, 0x150(%rsp)
14004e083:     	movq	$0x1, 0x158(%rsp)
14004e08f:     	movq	%r12, 0x160(%rsp)
14004e097:     	xorl	%esi, %esi
14004e099:     	movq	0x50(%rsp), %r13
14004e09e:     	movl	%r14d, %r12d
14004e0a1:     	jmp	0x14004daf2 <.text+0x4caf2>
14004e0a6:     	movq	%r12, 0xf0(%rsp)
14004e0ae:     	movq	0xe9c3b(%rip), %rax     # 0x140137cf0
14004e0b5:     	testq	%rax, %rax
14004e0b8:     	je	0x14004bcbf <.text+0x4acbf>
14004e0be:     	leaq	0xf0(%rsp), %rax
14004e0c6:     	movq	%rax, 0x168(%rsp)
14004e0ce:     	leaq	-0x2b585(%rip), %rax    # 0x140022b50 <.text+0x21b50>
14004e0d5:     	movq	%rax, 0x170(%rsp)
14004e0dd:     	movq	$0x1, 0x88(%rsp)
14004e0e9:     	leaq	0xba0c3(%rip), %rax     # 0x1401081b3
14004e0f0:     	movq	%rax, 0x90(%rsp)
14004e0f8:     	movq	$0xa, 0x98(%rsp)
14004e104:     	leaq	0xbaeff(%rip), %rcx     # 0x14010900a
14004e10b:     	movq	%rcx, 0xa8(%rsp)
14004e113:     	leaq	0x168(%rsp), %rcx
14004e11b:     	movq	%rcx, 0xb0(%rsp)
14004e123:     	movq	$0x0, 0x58(%rsp)
14004e12c:     	movq	%rax, 0x60(%rsp)
14004e131:     	movq	$0xa, 0x68(%rsp)
14004e13a:     	movq	$0x0, 0x70(%rsp)
14004e143:     	leaq	0xba051(%rip), %rax     # 0x14010819b
14004e14a:     	movq	%rax, 0x78(%rsp)
14004e14f:     	movq	$0x17, 0x80(%rsp)
14004e15b:     	movabsq	$0x10700000001, %rax    # imm = 0x10700000001
14004e165:     	jmp	0x14004bc86 <.text+0x4ac86>
14004e16a:     	movq	%r9, 0x1e8(%rsp)
14004e172:     	movq	0xe9b77(%rip), %rax     # 0x140137cf0
14004e179:     	testq	%rax, %rax
14004e17c:     	je	0x14004e26a <.text+0x4d26a>
14004e182:     	leaq	0x1e8(%rsp), %rax
14004e18a:     	movq	%rax, 0x168(%rsp)
14004e192:     	leaq	-0x3a119(%rip), %rax    # 0x140014080 <.text+0x13080>
14004e199:     	movq	%rax, 0x170(%rsp)
14004e1a1:     	movq	$0x1, 0x88(%rsp)
14004e1ad:     	leaq	0xb9fff(%rip), %rax     # 0x1401081b3
14004e1b4:     	movq	%rax, 0x90(%rsp)
14004e1bc:     	movq	$0xa, 0x98(%rsp)
14004e1c8:     	leaq	0xb9f2d(%rip), %rcx     # 0x1401080fc
14004e1cf:     	movq	%rcx, 0xa8(%rsp)
14004e1d7:     	leaq	0x168(%rsp), %rcx
14004e1df:     	movq	%rcx, 0xb0(%rsp)
14004e1e7:     	movq	$0x0, 0x58(%rsp)
14004e1f0:     	movq	%rax, 0x60(%rsp)
14004e1f5:     	movq	$0xa, 0x68(%rsp)
14004e1fe:     	movq	$0x0, 0x70(%rsp)
14004e207:     	leaq	0xb9f8d(%rip), %rax     # 0x14010819b
14004e20e:     	movq	%rax, 0x78(%rsp)
14004e213:     	movq	$0x17, 0x80(%rsp)
14004e21f:     	movabsq	$0xf400000001, %rax     # imm = 0xF400000001
14004e229:     	movq	%rax, 0xa0(%rsp)
14004e231:     	movq	0xe9888(%rip), %rax     # 0x140137ac0
14004e238:     	cmpq	$0x2, %rax
14004e23c:     	leaq	0xc82fd(%rip), %rax     # 0x140116540
14004e243:     	cmoveq	0xe2dfd(%rip), %rax     # 0x140131048
14004e24b:     	leaq	0xc831e(%rip), %rcx     # 0x140116570
14004e252:     	cmoveq	0xe2de6(%rip), %rcx     # 0x140131040
14004e25a:     	leaq	0x58(%rsp), %rdx
14004e25f:     	callq	*0x20(%rax)
14004e262:     	movq	0x1e8(%rsp), %r9
14004e26a:     	movabsq	$0x380000b0e, %rax      # imm = 0x380000B0E
14004e274:     	movq	%rax, 0x150(%rsp)
14004e27c:     	movq	$0x1, 0x158(%rsp)
14004e288:     	movq	%r9, 0x160(%rsp)
14004e290:     	jmp	0x14004b862 <.text+0x4a862>
14004e295:     	movq	%rdx, 0x1e8(%rsp)
14004e29d:     	movq	0xe9a4c(%rip), %rax     # 0x140137cf0
14004e2a4:     	testq	%rax, %rax
14004e2a7:     	je	0x14004e38d <.text+0x4d38d>
14004e2ad:     	leaq	0x1e8(%rsp), %rax
14004e2b5:     	movq	%rax, 0x168(%rsp)
14004e2bd:     	leaq	-0x2b774(%rip), %rax    # 0x140022b50 <.text+0x21b50>
14004e2c4:     	movq	%rax, 0x170(%rsp)
14004e2cc:     	movq	$0x1, 0x88(%rsp)
14004e2d8:     	leaq	0xb9ed4(%rip), %rax     # 0x1401081b3
14004e2df:     	movq	%rax, 0x90(%rsp)
14004e2e7:     	movq	$0xa, 0x98(%rsp)
14004e2f3:     	leaq	0xbad10(%rip), %rcx     # 0x14010900a
14004e2fa:     	movq	%rcx, 0xa8(%rsp)
14004e302:     	leaq	0x168(%rsp), %rcx
14004e30a:     	movq	%rcx, 0xb0(%rsp)
14004e312:     	movq	$0x0, 0x58(%rsp)
14004e31b:     	movq	%rax, 0x60(%rsp)
14004e320:     	movq	$0xa, 0x68(%rsp)
14004e329:     	movq	$0x0, 0x70(%rsp)
14004e332:     	leaq	0xb9e62(%rip), %rax     # 0x14010819b
14004e339:     	movq	%rax, 0x78(%rsp)
14004e33e:     	movq	$0x17, 0x80(%rsp)
14004e34a:     	movabsq	$0x10700000001, %rax    # imm = 0x10700000001
14004e354:     	movq	%rax, 0xa0(%rsp)
14004e35c:     	movq	0xe975d(%rip), %rax     # 0x140137ac0
14004e363:     	cmpq	$0x2, %rax
14004e367:     	leaq	0xc81d2(%rip), %rax     # 0x140116540
14004e36e:     	cmoveq	0xe2cd2(%rip), %rax     # 0x140131048
14004e376:     	leaq	0xc81f3(%rip), %rcx     # 0x140116570
14004e37d:     	cmoveq	0xe2cbb(%rip), %rcx     # 0x140131040
14004e385:     	leaq	0x58(%rsp), %rdx
14004e38a:     	callq	*0x20(%rax)
14004e38d:     	movb	$0x1, %sil
14004e390:     	jmp	0x14004b864 <.text+0x4a864>
14004e395:     	movq	0x78(%rcx), %rax
14004e399:     	leaq	0x150(%rsp), %rcx
14004e3a1:     	movq	%rcx, 0x30(%rsp)
14004e3a6:     	leaq	0xf0(%rsp), %rcx
14004e3ae:     	movq	%rcx, 0x28(%rsp)
14004e3b3:     	movq	%rax, 0x20(%rsp)
14004e3b8:     	movq	%r13, %rcx
14004e3bb:     	movq	%rbp, %rdx
14004e3be:     	callq	0x14005c460 <.text+0x5b460>
14004e3c3:     	movl	%eax, %esi
14004e3c5:     	jmp	0x14004daf2 <.text+0x4caf2>
14004e3ca:     	movq	0xf8(%rsp), %rax
14004e3d2:     	movl	%eax, %ecx
14004e3d4:     	movq	%rcx, 0x5f8(%rsi)
14004e3db:     	shrq	$0x20, %rax
14004e3df:     	movq	0x50(%rsp), %r13
14004e3e4:     	movq	%rax, 0x8(%r13)
14004e3e8:     	movq	0x180(%rsp), %rcx
14004e3f0:     	movzbl	0x1d0(%rsp), %edx
14004e3f8:     	movq	0x68(%rsp), %r9
14004e3fd:     	movq	%r13, %r8
14004e400:     	callq	0x14003fd40 <.text+0x3ed40>
14004e405:     	testb	%al, %al
14004e407:     	je	0x14004e422 <.text+0x4d422>
14004e409:     	movl	$0x80000301, %eax       # imm = 0x80000301
14004e40e:     	movq	%rax, 0x150(%rsp)
14004e416:     	movq	$0x0, 0x158(%rsp)
14004e422:     	xorl	%esi, %esi
14004e424:     	movq	0x50(%rsp), %r13
14004e429:     	movl	%r14d, %r12d
14004e42c:     	jmp	0x14004daf2 <.text+0x4caf2>
14004e431:     	leal	0x3ffefeec(%rsi), %eax
14004e437:     	cmpl	$0x7, %eax
14004e43a:     	ja	0x14004e5e8 <.text+0x4d5e8>
14004e440:     	leaq	0xd5855(%rip), %rcx     # 0x140123c9c
14004e447:     	movslq	(%rcx,%rax,4), %rax
14004e44b:     	addq	%rcx, %rax
14004e44e:     	movq	%rsi, %rdx
14004e451:     	jmpq	*%rax
14004e453:     	xorl	%eax, %eax
14004e455:     	jmp	0x14004e9b7 <.text+0x4d9b7>
14004e45a:     	movq	0x228(%rsp), %rbp
14004e462:     	movq	%rbp, %rcx
14004e465:     	movq	%rdi, %rdx
14004e468:     	callq	0x14005db00 <.text+0x5cb00>
14004e46d:     	movl	%eax, %esi
14004e46f:     	movq	0x50(%rsp), %r13
14004e474:     	movl	%r14d, %r12d
14004e477:     	jmp	0x14004daf2 <.text+0x4caf2>
14004e47c:     	movq	0xf8(%rsp), %rsi
14004e484:     	cmpq	$-0x1, %rsi
14004e488:     	je	0x14004e7f9 <.text+0x4d7f9>
14004e48e:     	movzwl	0x110(%rsp), %r9d
14004e497:     	movzbl	0x112(%rsp), %eax
14004e49f:     	addw	%r9w, %ax
14004e4a3:     	movl	$0xffff, %ecx           # imm = 0xFFFF
14004e4a8:     	cmovael	%eax, %ecx
14004e4ab:     	movw	%cx, 0x20(%rsp)
14004e4b0:     	movq	0x228(%rsp), %rcx
14004e4b8:     	movq	0x1d8(%rsp), %rdx
14004e4c0:     	movq	%rdi, %r8
14004e4c3:     	callq	0x1400ad700 <.text+0xac700>
14004e4c8:     	testb	%al, %al
14004e4ca:     	je	0x14004e5c1 <.text+0x4d5c1>
14004e4d0:     	movq	0xe9819(%rip), %rax     # 0x140137cf0
14004e4d7:     	cmpq	$0x4, %rax
14004e4db:     	jbe	0x14004e5c1 <.text+0x4d5c1>
14004e4e1:     	leaq	0x2b8(%rsp), %rax
14004e4e9:     	movq	%rax, 0x168(%rsp)
14004e4f1:     	leaq	-0x3a478(%rip), %rax    # 0x140014080 <.text+0x13080>
14004e4f8:     	movq	%rax, 0x170(%rsp)
14004e500:     	movq	$0x5, 0x88(%rsp)
14004e50c:     	leaq	0xb9ca0(%rip), %rax     # 0x1401081b3
14004e513:     	movq	%rax, 0x90(%rsp)
14004e51b:     	movq	$0xa, 0x98(%rsp)
14004e527:     	leaq	0xb9d74(%rip), %rcx     # 0x1401082a2
14004e52e:     	movq	%rcx, 0xa8(%rsp)
14004e536:     	leaq	0x168(%rsp), %rcx
14004e53e:     	movq	%rcx, 0xb0(%rsp)
14004e546:     	movq	$0x0, 0x58(%rsp)
14004e54f:     	movq	%rax, 0x60(%rsp)
14004e554:     	movq	$0xa, 0x68(%rsp)
14004e55d:     	movq	$0x0, 0x70(%rsp)
14004e566:     	leaq	0xb9c2e(%rip), %rax     # 0x14010819b
14004e56d:     	movq	%rax, 0x78(%rsp)
14004e572:     	movq	$0x17, 0x80(%rsp)
14004e57e:     	movabsq	$0x8400000001, %rax     # imm = 0x8400000001
14004e588:     	movq	%rax, 0xa0(%rsp)
14004e590:     	movq	0xe9529(%rip), %rax     # 0x140137ac0
14004e597:     	cmpq	$0x2, %rax
14004e59b:     	leaq	0xc7f9e(%rip), %rax     # 0x140116540
14004e5a2:     	cmoveq	0xe2a9e(%rip), %rax     # 0x140131048
14004e5aa:     	leaq	0xc7fbf(%rip), %rcx     # 0x140116570
14004e5b1:     	cmoveq	0xe2a87(%rip), %rcx     # 0x140131040
14004e5b9:     	leaq	0x58(%rsp), %rdx
14004e5be:     	callq	*0x20(%rax)
14004e5c1:     	cmpl	$0x5, %esi
14004e5c4:     	jne	0x14004d68b <.text+0x4c68b>
14004e5ca:     	movl	$0x80000301, %eax       # imm = 0x80000301
14004e5cf:     	movq	%rax, 0x150(%rsp)
14004e5d7:     	movq	$0x0, 0x158(%rsp)
14004e5e3:     	jmp	0x14004d68b <.text+0x4c68b>
14004e5e8:     	cmpl	$0xc0000080, %esi       # imm = 0xC0000080
14004e5ee:     	je	0x14004e9b5 <.text+0x4d9b5>
14004e5f4:     	movq	%rsi, %rdx
14004e5f7:     	cmpl	$0xc0010010, %edx       # imm = 0xC0010010
14004e5fd:     	movq	0x50(%rsp), %r13
14004e602:     	jne	0x14004e8e8 <.text+0x4d8e8>
14004e608:     	leaq	0x1450(%rbx), %rcx
14004e60f:     	movl	$0x80000301, %esi       # imm = 0x80000301
14004e614:     	movl	%edx, 0x240(%rsp)
14004e61b:     	movq	0x1538(%rbx), %r9
14004e622:     	movq	0xc8(%r13), %rdi
14004e629:     	cmpq	$0x0, 0x78(%rdi)
14004e62e:     	je	0x14004e658 <.text+0x4d658>
14004e630:     	shrl	$0x13, %r9d
14004e634:     	andl	$0x1, %r9d
14004e638:     	movq	0x8(%r13), %rax
14004e63c:     	shlq	$0x20, %rax
14004e640:     	movl	0x5f8(%rdi), %r8d
14004e647:     	orq	%rax, %r8
14004e64a:     	callq	0x140056590 <.text+0x55590>
14004e64f:     	testb	%al, %al
14004e651:     	jne	0x14004e670 <.text+0x4d670>
14004e653:     	jmp	0x14004e792 <.text+0x4d792>
14004e658:     	shrl	$0x13, %r9d
14004e65c:     	andl	$0x1, %r9d
14004e660:     	movl	%r9d, %r8d
14004e663:     	callq	0x140056420 <.text+0x55420>
14004e668:     	testb	$0x1, %al
14004e66a:     	je	0x14004e781 <.text+0x4d781>
14004e670:     	movq	0xe9679(%rip), %rax     # 0x140137cf0
14004e677:     	addq	$0x80c, %rsi            # imm = 0x80C
14004e67e:     	cmpq	$0x5, %rax
14004e682:     	jb	0x14004e77a <.text+0x4d77a>
14004e688:     	leaq	0x240(%rsp), %rax
14004e690:     	movq	%rax, 0x1e8(%rsp)
14004e698:     	leaq	-0x2aeaf(%rip), %rax    # 0x1400237f0 <.text+0x227f0>
14004e69f:     	movq	%rax, 0x1f0(%rsp)
14004e6a7:     	movq	$0x5, 0x120(%rsp)
14004e6b3:     	leaq	0xb9866(%rip), %rax     # 0x140107f20
14004e6ba:     	movq	%rax, 0x128(%rsp)
14004e6c2:     	movq	$0xa, 0x130(%rsp)
14004e6ce:     	leaq	0xb99a9(%rip), %rcx     # 0x14010807e
14004e6d5:     	movq	%rcx, 0x140(%rsp)
14004e6dd:     	leaq	0x1e8(%rsp), %rcx
14004e6e5:     	movq	%rcx, 0x148(%rsp)
14004e6ed:     	movq	$0x0, 0xf0(%rsp)
14004e6f9:     	movq	%rax, 0xf8(%rsp)
14004e701:     	movq	$0xa, 0x100(%rsp)
14004e70d:     	movq	$0x0, 0x108(%rsp)
14004e719:     	leaq	0xb97cc(%rip), %rax     # 0x140107eec
14004e720:     	movq	%rax, 0x110(%rsp)
14004e728:     	movq	$0x17, 0x118(%rsp)
14004e734:     	movabsq	$0x2bf00000001, %rax    # imm = 0x2BF00000001
14004e73e:     	movq	%rax, 0x138(%rsp)
14004e746:     	movq	0xe9373(%rip), %rax     # 0x140137ac0
14004e74d:     	cmpq	$0x2, %rax
14004e751:     	leaq	0xc7de8(%rip), %rax     # 0x140116540
14004e758:     	cmoveq	0xe28e8(%rip), %rax     # 0x140131048
14004e760:     	leaq	0xc7e09(%rip), %rcx     # 0x140116570
14004e767:     	cmoveq	0xe28d1(%rip), %rcx     # 0x140131040
14004e76f:     	leaq	0xf0(%rsp), %rdx
14004e777:     	callq	*0x20(%rax)
14004e77a:     	movq	0x50(%rsp), %r13
14004e77f:     	jmp	0x14004e7b3 <.text+0x4d7b3>
14004e781:     	movl	%edx, %eax
14004e783:     	movq	%rax, 0x5f8(%rdi)
14004e78a:     	shrq	$0x20, %rdx
14004e78e:     	movq	%rdx, 0x8(%r13)
14004e792:     	movq	0x180(%rsp), %rcx
14004e79a:     	movzbl	0x1d0(%rsp), %edx
14004e7a2:     	movq	0x68(%rsp), %r9
14004e7a7:     	movq	%r13, %r8
14004e7aa:     	callq	0x14003fd40 <.text+0x3ed40>
14004e7af:     	testb	%al, %al
14004e7b1:     	je	0x14004e7c7 <.text+0x4d7c7>
14004e7b3:     	movq	%rsi, 0x150(%rsp)
14004e7bb:     	movq	$0x0, 0x158(%rsp)
14004e7c7:     	xorl	%esi, %esi
14004e7c9:     	movl	%r14d, %r12d
14004e7cc:     	jmp	0x14004daf2 <.text+0x4caf2>
14004e7d1:     	leaq	0xcf818(%rip), %rcx     # 0x14011dff0
14004e7d8:     	leaq	0xcf8b1(%rip), %r8      # 0x14011e090
14004e7df:     	movl	$0x43, %edx
14004e7e4:     	callq	0x1400fc010 <.text+0xfb010>
14004e7e9:     	ud2
14004e7eb:     	leaq	0xcd7ee(%rip), %rcx     # 0x14011bfe0
14004e7f2:     	callq	0x1400fc090 <.text+0xfb090>
14004e7f7:     	ud2
14004e7f9:     	movq	0x100(%rsp), %rax
14004e801:     	movq	0x108(%rsp), %rdx
14004e809:     	movzbl	0x114(%rsp), %ecx
14004e811:     	cmpq	$0x20, %rcx
14004e815:     	setb	%r8b
14004e819:     	movl	$0x60227d00, %r9d       # imm = 0x60227D00
14004e81f:     	shrl	%cl, %r9d
14004e822:     	andb	%r8b, %r9b
14004e825:     	movzbl	%r9b, %r8d
14004e829:     	shll	$0xb, %r8d
14004e82d:     	movl	0x110(%rsp), %r9d
14004e835:     	shlq	$0x20, %r9
14004e839:     	orq	%rcx, %r9
14004e83c:     	orq	%r8, %r9
14004e83f:     	movl	$0x80000301, %ecx       # imm = 0x80000301
14004e844:     	addq	%r9, %rcx
14004e847:     	decq	%rcx
14004e84a:     	movq	%rcx, 0x150(%rsp)
14004e852:     	movq	%rax, 0x158(%rsp)
14004e85a:     	movq	%rdx, 0x160(%rsp)
14004e862:     	jmp	0x14004d68b <.text+0x4c68b>
14004e867:     	movq	0xe9482(%rip), %rax     # 0x140137cf0
14004e86e:     	cmpq	$0x5, %rax
14004e872:     	jb	0x14004dd62 <.text+0x4cd62>
14004e878:     	leaq	0xb96a1(%rip), %rax     # 0x140107f20
14004e87f:     	movq	%rax, 0xf0(%rsp)
14004e887:     	movq	$0xa, 0xf8(%rsp)
14004e893:     	movq	%rax, 0x100(%rsp)
14004e89b:     	movq	$0xa, 0x108(%rsp)
14004e8a7:     	leaq	0xb965a(%rip), %rax     # 0x140107f08
14004e8ae:     	movq	%rax, 0x110(%rsp)
14004e8b6:     	leaq	0xb95f4(%rip), %rcx     # 0x140107eb1
14004e8bd:     	leaq	0xf0(%rsp), %r9
14004e8c5:     	movl	$0x77, %edx
14004e8ca:     	movl	$0x5, %r8d
14004e8d0:     	callq	0x140001700 <.text+0x700>
14004e8d5:     	jmp	0x14004dd62 <.text+0x4cd62>
14004e8da:     	movb	$0x1, %al
14004e8dc:     	jmp	0x14004e9b7 <.text+0x4d9b7>
14004e8e1:     	movb	$0x2, %al
14004e8e3:     	jmp	0x14004e9b7 <.text+0x4d9b7>
14004e8e8:     	leaq	0xf0(%rsp), %rcx
14004e8f0:     	callq	0x140056ae0 <.text+0x55ae0>
14004e8f5:     	cmpq	$0x0, 0xf0(%rsp)
14004e8fe:     	je	0x14004ea50 <.text+0x4da50>
14004e904:     	movq	0xe93e5(%rip), %rax     # 0x140137cf0
14004e90b:     	movb	$0x1, %sil
14004e90e:     	testq	%rax, %rax
14004e911:     	je	0x14004e424 <.text+0x4d424>
14004e917:     	leaq	0x2e8(%rsp), %rax
14004e91f:     	movq	%rax, 0x1e8(%rsp)
14004e927:     	leaq	-0x2b13e(%rip), %rax    # 0x1400237f0 <.text+0x227f0>
14004e92e:     	movq	%rax, 0x1f0(%rsp)
14004e936:     	leaq	0xb95e3(%rip), %rax     # 0x140107f20
14004e93d:     	movq	%rax, 0xf0(%rsp)
14004e945:     	movq	$0xa, 0xf8(%rsp)
14004e951:     	movq	%rax, 0x100(%rsp)
14004e959:     	movq	$0xa, 0x108(%rsp)
14004e965:     	leaq	0xb95ec(%rip), %rax     # 0x140107f58
14004e96c:     	movq	%rax, 0x110(%rsp)
14004e974:     	leaq	0xb95af(%rip), %rcx     # 0x140107f2a
14004e97b:     	leaq	0x1e8(%rsp), %rdx
14004e983:     	leaq	0xf0(%rsp), %r9
14004e98b:     	movl	$0x1, %r8d
14004e991:     	callq	0x140001700 <.text+0x700>
14004e996:     	jmp	0x14004e424 <.text+0x4d424>
14004e99b:     	leaq	0xce4e6(%rip), %rcx     # 0x14011ce88
14004e9a2:     	leaq	0xce4c7(%rip), %r8      # 0x14011ce70
14004e9a9:     	movl	$0x37, %edx
14004e9ae:     	callq	0x1400fbf10 <.text+0xfaf10>
14004e9b3:     	ud2
14004e9b5:     	movb	$0x3, %al
14004e9b7:     	movq	0x50(%rsp), %rcx
14004e9bc:     	movq	0xc8(%rcx), %rsi
14004e9c3:     	cmpq	$0x0, 0x78(%rsi)
14004e9c8:     	je	0x14004e9ff <.text+0x4d9ff>
14004e9ca:     	leaq	0x1440(%rbx), %rcx
14004e9d1:     	movq	0x50(%rsp), %rdx
14004e9d6:     	movq	0x8(%rdx), %r8
14004e9da:     	shlq	$0x20, %r8
14004e9de:     	movl	0x5f8(%rsi), %r9d
14004e9e5:     	orq	%r8, %r9
14004e9e8:     	movq	%rbx, 0x20(%rsp)
14004e9ed:     	movl	%eax, %r8d
14004e9f0:     	callq	0x140056c30 <.text+0x55c30>
14004e9f5:     	testb	%al, %al
14004e9f7:     	jne	0x14004dd62 <.text+0x4cd62>
14004e9fd:     	jmp	0x14004ea33 <.text+0x4da33>
14004e9ff:     	movq	0x1440(%rbx), %rcx
14004ea06:     	movq	0x1448(%rbx), %rdx
14004ea0d:     	movq	%rbx, 0x20(%rsp)
14004ea12:     	movq	%rsi, %r8
14004ea15:     	movl	%eax, %r9d
14004ea18:     	callq	0x140056b60 <.text+0x55b60>
14004ea1d:     	movl	%eax, %ecx
14004ea1f:     	movq	%rcx, 0x5f8(%rsi)
14004ea26:     	shrq	$0x20, %rax
14004ea2a:     	movq	0x50(%rsp), %rcx
14004ea2f:     	movq	%rax, 0x8(%rcx)
14004ea33:     	leaq	0x150(%rsp), %r8
14004ea3b:     	movq	%r12, %rcx
14004ea3e:     	movq	0x50(%rsp), %r13
14004ea43:     	movq	%r13, %rdx
14004ea46:     	callq	0x140057300 <.text+0x56300>
14004ea4b:     	jmp	0x14004e7c7 <.text+0x4d7c7>
14004ea50:     	leaq	0x150(%rsp), %r8
14004ea58:     	movq	0x50(%rsp), %r13
14004ea5d:     	movq	%r13, %rcx
14004ea60:     	movl	%esi, %edx
14004ea62:     	movq	%r12, %r9
14004ea65:     	callq	0x140057380 <.text+0x56380>
14004ea6a:     	jmp	0x14004e7c7 <.text+0x4d7c7>
14004ea6f:     	movq	%rdx, %rdi
14004ea72:     	callq	0x1400feeb0 <.text+0xfdeb0>
14004ea77:     	movq	%rdi, %rdx
14004ea7a:     	testb	$0x1, 0xe9214(%rip)     # 0x140137c95
14004ea81:     	je	0x14004d29a <.text+0x4c29a>
14004ea87:     	jmp	0x14004d798 <.text+0x4c798>
14004ea8c:     	leaq	0xc825d(%rip), %r8      # 0x140116cf0
14004ea93:     	movl	$0x2000, %edx           # imm = 0x2000
14004ea98:     	callq	0x1400fc029 <.text+0xfb029>
14004ea9d:     	ud2
14004ea9f:     	leaq	0xba4da(%rip), %r8      # 0x140108f80
14004eaa6:     	movl	$0x3, %edx
14004eaab:     	callq	0x1400fc029 <.text+0xfb029>
14004eab0:     	ud2
