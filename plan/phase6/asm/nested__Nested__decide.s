
target/asm/x86_64-unknown-uefi/release/hv-core.efi:	file format coff-x86-64

Disassembly of section .text:

0000000140001000 <.text>:
140086750:     	pushq	%r15
140086752:     	pushq	%r14
140086754:     	pushq	%r13
140086756:     	pushq	%r12
140086758:     	pushq	%rsi
140086759:     	pushq	%rdi
14008675a:     	pushq	%rbp
14008675b:     	pushq	%rbx
14008675c:     	subq	$0x68, %rsp
140086760:     	movzbl	0xd8(%rsp), %r10d
140086769:     	movzbl	0xe0(%rsp), %r15d
140086772:     	movq	0xd0(%rsp), %rax
14008677a:     	leaq	(%r10,%r10,2), %rsi
14008677e:     	shll	$0x7, %esi
140086781:     	addq	%rdx, %rsi
140086784:     	cmpb	$0x0, 0x2b(%rax)
140086788:     	je	0x1400867c0 <.text+0x857c0>
14008678a:     	cmpb	$0x0, 0x2a(%rax)
14008678e:     	je	0x14008679a <.text+0x8579a>
140086790:     	movzbl	0x28(%rax), %eax
140086794:     	testb	$0x1, %al
140086796:     	je	0x1400867a5 <.text+0x857a5>
140086798:     	jmp	0x1400867c0 <.text+0x857c0>
14008679a:     	movl	0x60(%r8), %eax
14008679e:     	shrl	$0xc, %eax
1400867a1:     	testb	$0x1, %al
1400867a3:     	jne	0x1400867c0 <.text+0x857c0>
1400867a5:     	testb	$0x2, 0x150(%rsi)
1400867ac:     	jne	0x1400869bc <.text+0x859bc>
1400867b2:     	cmpq	$0x0, 0xb0(%rsi)
1400867ba:     	je	0x1400869da <.text+0x859da>
1400867c0:     	movzbl	0x154(%rsi), %ebp
1400867c7:     	movb	$0x3, %dil
1400867ca:     	testb	%bpl, %bpl
1400867cd:     	je	0x1400869c6 <.text+0x859c6>
1400867d3:     	movzbl	0xb153e(%rip), %eax     # 0x140137d18
1400867da:     	xorl	%r14d, %r14d
1400867dd:     	cmpb	$0x2, %al
1400867df:     	jne	0x140086839 <.text+0x85839>
1400867e1:     	movq	0xb1528(%rip), %rax     # 0x140137d10
1400867e8:     	movq	%gs:0x0, %r10
1400867f1:     	movq	0x8(%r10), %r10
1400867f5:     	cmpq	0x8(%rax), %r10
1400867f9:     	jae	0x140086829 <.text+0x85829>
1400867fb:     	movq	(%rax), %rax
1400867fe:     	imulq	$0x1c0, %r10, %r10      # imm = 0x1C0
140086805:     	movl	0x104(%rax,%r10), %r11d
14008680d:     	movl	$0x1, %r14d
140086813:     	cmpl	$0x1, 0x13f8(%rdx)
14008681a:     	jne	0x140086829 <.text+0x85829>
14008681c:     	cmpl	0x13fc(%rdx), %r11d
140086823:     	je	0x1400869c6 <.text+0x859c6>
140086829:     	movzbl	0xb14e8(%rip), %eax     # 0x140137d18
140086830:     	cmpb	$0x2, %al
140086832:     	je	0x140086848 <.text+0x85848>
140086834:     	jmp	0x1400868f7 <.text+0x858f7>
140086839:     	movzbl	0xb14d8(%rip), %eax     # 0x140137d18
140086840:     	cmpb	$0x2, %al
140086842:     	jne	0x1400868f7 <.text+0x858f7>
140086848:     	movq	0xb14c1(%rip), %r10     # 0x140137d10
14008684f:     	movq	%gs:0x0, %rax
140086858:     	movq	0x8(%rax), %rax
14008685c:     	cmpq	0x8(%r10), %rax
140086860:     	jae	0x1400868f7 <.text+0x858f7>
140086866:     	imulq	$0x1c0, %rax, %rax      # imm = 0x1C0
14008686d:     	addq	(%r10), %rax
140086870:     	movq	%rcx, %r12
140086873:     	movq	%rax, %rcx
140086876:     	movq	%r9, %rbx
140086879:     	movq	%rdx, %r15
14008687c:     	movq	%r8, %r13
14008687f:     	movl	%r11d, %edi
140086882:     	callq	0x1400e13f0 <.text+0xe03f0>
140086887:     	movl	%edi, %r11d
14008688a:     	movb	$0x3, %dil
14008688d:     	movq	%r13, %r8
140086890:     	movq	%r15, %rdx
140086893:     	movzbl	0xe0(%rsp), %r15d
14008689c:     	movq	%rbx, %r9
14008689f:     	movq	%r12, %rcx
1400868a2:     	testb	$0x1, %al
1400868a4:     	je	0x1400868f7 <.text+0x858f7>
1400868a6:     	cmpb	$0x1, %bpl
1400868aa:     	jne	0x140086a02 <.text+0x85a02>
1400868b0:     	testb	$0x1, 0x150(%rsi)
1400868b7:     	jne	0x140086bfe <.text+0x85bfe>
1400868bd:     	movb	$0x2, %dil
1400868c0:     	testb	$-0x80, 0xab(%r9)
1400868c8:     	jne	0x1400869c6 <.text+0x859c6>
1400868ce:     	cmpl	$0x2, 0xe0(%rsi)
1400868d5:     	jne	0x1400869c6 <.text+0x859c6>
1400868db:     	testb	$0x1, 0x151(%rsi)
1400868e2:     	jne	0x140086c0b <.text+0x85c0b>
1400868e8:     	cmpb	$0x2, 0x153(%rsi)
1400868ef:     	sete	%al
1400868f2:     	jmp	0x140086c14 <.text+0x85c14>
1400868f7:     	testb	$-0x80, 0x63(%r8)
1400868fc:     	je	0x1400869ac <.text+0x859ac>
140086902:     	movzbl	0xb13ff(%rip), %eax     # 0x140137d08
140086909:     	cmpb	$0x2, %al
14008690b:     	jne	0x1400869ac <.text+0x859ac>
140086911:     	movzbl	0xb1400(%rip), %eax     # 0x140137d18
140086918:     	cmpb	$0x2, %al
14008691a:     	jne	0x1400869ac <.text+0x859ac>
140086920:     	movq	0xb13e9(%rip), %rax     # 0x140137d10
140086927:     	movq	%gs:0x0, %r8
140086930:     	movq	0x8(%r8), %r8
140086934:     	cmpq	0x8(%rax), %r8
140086938:     	jae	0x1400869ac <.text+0x859ac>
14008693a:     	movq	(%rax), %r10
14008693d:     	imulq	$0x1c0, %r8, %r8        # imm = 0x1C0
140086944:     	movq	0xb13b5(%rip), %rax     # 0x140137d00
14008694b:     	movq	0x90(%r10,%r8), %r8
140086953:     	cmpq	0x38(%rax), %r8
140086957:     	jae	0x1400869ac <.text+0x859ac>
140086959:     	movq	0x30(%rax), %r10
14008695d:     	shlq	$0x4, %r8
140086961:     	cmpl	$0x1, (%r10,%r8)
140086966:     	jne	0x1400869ac <.text+0x859ac>
140086968:     	addq	%r8, %r10
14008696b:     	movq	0x8(%r10), %r8
14008696f:     	leaq	0x30(%rsp), %r10
140086974:     	movq	%rcx, %r12
140086977:     	movq	%r10, %rcx
14008697a:     	movq	%rdx, %r13
14008697d:     	movq	%rax, %rdx
140086980:     	movq	%r9, %rbx
140086983:     	movl	%r11d, %edi
140086986:     	callq	0x1400c7360 <.text+0xc6360>
14008698b:     	movl	%edi, %r11d
14008698e:     	movb	$0x3, %dil
140086991:     	movq	%r13, %rdx
140086994:     	movq	%r12, %rcx
140086997:     	cmpb	$-0x1, 0x30(%rsp)
14008699c:     	jne	0x1400869ac <.text+0x859ac>
14008699e:     	movq	%rbx, %r9
1400869a1:     	testb	$0x1, 0x31(%rsp)
1400869a6:     	jne	0x1400868a6 <.text+0x858a6>
1400869ac:     	movl	%r14d, 0x13f8(%rdx)
1400869b3:     	movl	%r11d, 0x13fc(%rdx)
1400869ba:     	jmp	0x1400869c6 <.text+0x859c6>
1400869bc:     	movq	$0x61, 0x8(%rcx)
1400869c4:     	xorl	%edi, %edi
1400869c6:     	movb	%dil, (%rcx)
1400869c9:     	addq	$0x68, %rsp
1400869cd:     	popq	%rbx
1400869ce:     	popq	%rbp
1400869cf:     	popq	%rdi
1400869d0:     	popq	%rsi
1400869d1:     	popq	%r12
1400869d3:     	popq	%r13
1400869d5:     	popq	%r14
1400869d7:     	popq	%r15
1400869d9:     	retq
1400869da:     	testb	$-0x80, 0xab(%r9)
1400869e2:     	jne	0x140086a59 <.text+0x85a59>
1400869e4:     	cmpl	$0x2, 0xe0(%rsi)
1400869eb:     	jne	0x140086a59 <.text+0x85a59>
1400869ed:     	testb	$0x1, 0x151(%rsi)
1400869f4:     	jne	0x140086a33 <.text+0x85a33>
1400869f6:     	cmpb	$0x2, 0x153(%rsi)
1400869fd:     	sete	%al
140086a00:     	jmp	0x140086a3c <.text+0x85a3c>
140086a02:     	movb	$0x2, %dil
140086a05:     	testb	$0x2, 0x571(%r9)
140086a0d:     	je	0x1400869c6 <.text+0x859c6>
140086a0f:     	testb	%r15b, %r15b
140086a12:     	jne	0x1400868b0 <.text+0x858b0>
140086a18:     	movq	0x68(%r9), %rax
140086a1c:     	testb	$0x1, 0x150(%rsi)
140086a23:     	jne	0x140086bf6 <.text+0x85bf6>
140086a29:     	testb	$0x1, %al
140086a2b:     	je	0x1400868bd <.text+0x858bd>
140086a31:     	jmp	0x1400869c6 <.text+0x859c6>
140086a33:     	movzbl	0x61(%r9), %eax
140086a38:     	andb	$0x2, %al
140086a3a:     	shrb	%al
140086a3c:     	testb	%r15b, %r15b
140086a3f:     	jne	0x140086a55 <.text+0x85a55>
140086a41:     	testb	%al, %al
140086a43:     	je	0x140086a55 <.text+0x85a55>
140086a45:     	testb	$0x1, 0x68(%r9)
140086a4a:     	jne	0x140086a59 <.text+0x85a59>
140086a4c:     	movb	$0x0, 0x1(%rcx)
140086a50:     	jmp	0x140086c36 <.text+0x85c36>
140086a55:     	testb	%al, %al
140086a57:     	jne	0x140086a4c <.text+0x85a4c>
140086a59:     	movzbl	0x154(%rsi), %ebp
140086a60:     	movb	$0x2, %dil
140086a63:     	testb	%bpl, %bpl
140086a66:     	je	0x1400869c6 <.text+0x859c6>
140086a6c:     	movzbl	0xb12a5(%rip), %eax     # 0x140137d18
140086a73:     	xorl	%ebx, %ebx
140086a75:     	cmpb	$0x2, %al
140086a77:     	jne	0x140086ac2 <.text+0x85ac2>
140086a79:     	movq	0xb1290(%rip), %rax     # 0x140137d10
140086a80:     	movq	%gs:0x0, %r10
140086a89:     	movq	0x8(%r10), %r10
140086a8d:     	cmpq	0x8(%rax), %r10
140086a91:     	jae	0x140086ac2 <.text+0x85ac2>
140086a93:     	movq	(%rax), %rax
140086a96:     	imulq	$0x1c0, %r10, %r10      # imm = 0x1C0
140086a9d:     	movl	0x104(%rax,%r10), %r14d
140086aa5:     	movl	$0x1, %ebx
140086aaa:     	cmpl	$0x1, 0x13f8(%rdx)
140086ab1:     	jne	0x140086ac2 <.text+0x85ac2>
140086ab3:     	cmpl	0x13fc(%rdx), %r14d
140086aba:     	je	0x1400869c6 <.text+0x859c6>
140086ac0:     	jmp	0x140086ac2 <.text+0x85ac2>
140086ac2:     	movzbl	0xb124f(%rip), %eax     # 0x140137d18
140086ac9:     	cmpb	$0x2, %al
140086acb:     	jne	0x140086b2a <.text+0x85b2a>
140086acd:     	movq	0xb123c(%rip), %r10     # 0x140137d10
140086ad4:     	movq	%gs:0x0, %rax
140086add:     	movq	0x8(%rax), %rax
140086ae1:     	cmpq	0x8(%r10), %rax
140086ae5:     	jae	0x140086b2a <.text+0x85b2a>
140086ae7:     	imulq	$0x1c0, %rax, %rax      # imm = 0x1C0
140086aee:     	addq	(%r10), %rax
140086af1:     	movq	%rcx, %r12
140086af4:     	movq	%rax, %rcx
140086af7:     	movq	%r9, %r15
140086afa:     	movl	%ebx, 0x2c(%rsp)
140086afe:     	movq	%rdx, %rbx
140086b01:     	movq	%r8, %r13
140086b04:     	callq	0x1400e13f0 <.text+0xe03f0>
140086b09:     	movq	%r13, %r8
140086b0c:     	movq	%rbx, %rdx
140086b0f:     	movl	0x2c(%rsp), %ebx
140086b13:     	movq	%r15, %r9
140086b16:     	movzbl	0xe0(%rsp), %r15d
140086b1f:     	movq	%r12, %rcx
140086b22:     	testb	$0x1, %al
140086b24:     	jne	0x1400868a6 <.text+0x858a6>
140086b2a:     	testb	$-0x80, 0x63(%r8)
140086b2f:     	je	0x140086be4 <.text+0x85be4>
140086b35:     	movzbl	0xb11cc(%rip), %eax     # 0x140137d08
140086b3c:     	cmpb	$0x2, %al
140086b3e:     	jne	0x140086be4 <.text+0x85be4>
140086b44:     	movzbl	0xb11cd(%rip), %eax     # 0x140137d18
140086b4b:     	cmpb	$0x2, %al
140086b4d:     	jne	0x140086be4 <.text+0x85be4>
140086b53:     	movq	0xb11b6(%rip), %rax     # 0x140137d10
140086b5a:     	movq	%gs:0x0, %r8
140086b63:     	movq	0x8(%r8), %r8
140086b67:     	cmpq	0x8(%rax), %r8
140086b6b:     	jae	0x140086be4 <.text+0x85be4>
140086b6d:     	movq	(%rax), %r10
140086b70:     	imulq	$0x1c0, %r8, %r8        # imm = 0x1C0
140086b77:     	movq	0xb1182(%rip), %rax     # 0x140137d00
140086b7e:     	movq	0x90(%r10,%r8), %r8
140086b86:     	cmpq	0x38(%rax), %r8
140086b8a:     	jae	0x140086be4 <.text+0x85be4>
140086b8c:     	movq	0x30(%rax), %r10
140086b90:     	shlq	$0x4, %r8
140086b94:     	cmpl	$0x1, (%r10,%r8)
140086b99:     	jne	0x140086be4 <.text+0x85be4>
140086b9b:     	addq	%r8, %r10
140086b9e:     	movq	0x8(%r10), %r8
140086ba2:     	leaq	0x30(%rsp), %r10
140086ba7:     	movq	%rcx, %r12
140086baa:     	movq	%r10, %rcx
140086bad:     	movq	%rdx, %r13
140086bb0:     	movq	%rax, %rdx
140086bb3:     	movl	%ebx, 0x2c(%rsp)
140086bb7:     	movl	%r15d, %ebx
140086bba:     	movq	%r9, %r15
140086bbd:     	callq	0x1400c7360 <.text+0xc6360>
140086bc2:     	movq	%r13, %rdx
140086bc5:     	movq	%r15, %r9
140086bc8:     	movl	%ebx, %r15d
140086bcb:     	movl	0x2c(%rsp), %ebx
140086bcf:     	movq	%r12, %rcx
140086bd2:     	cmpb	$-0x1, 0x30(%rsp)
140086bd7:     	jne	0x140086be4 <.text+0x85be4>
140086bd9:     	testb	$0x1, 0x31(%rsp)
140086bde:     	jne	0x1400868a6 <.text+0x858a6>
140086be4:     	movl	%ebx, 0x13f8(%rdx)
140086bea:     	movl	%r14d, 0x13fc(%rdx)
140086bf1:     	jmp	0x1400869c6 <.text+0x859c6>
140086bf6:     	testb	$0x1, %al
140086bf8:     	jne	0x1400869c6 <.text+0x859c6>
140086bfe:     	movq	$0x60, 0x8(%rcx)
140086c06:     	jmp	0x1400869c4 <.text+0x859c4>
140086c0b:     	movzbl	0x61(%r9), %eax
140086c10:     	andb	$0x2, %al
140086c12:     	shrb	%al
140086c14:     	testb	%r15b, %r15b
140086c17:     	jne	0x140086c2a <.text+0x85c2a>
140086c19:     	testb	%al, %al
140086c1b:     	je	0x140086c2a <.text+0x85c2a>
140086c1d:     	testb	$0x1, 0x68(%r9)
140086c22:     	jne	0x1400869c6 <.text+0x859c6>
140086c28:     	jmp	0x140086c32 <.text+0x85c32>
140086c2a:     	testb	%al, %al
140086c2c:     	je	0x1400869c6 <.text+0x859c6>
140086c32:     	movb	$0x1, 0x1(%rcx)
140086c36:     	movb	$0x1, %dil
140086c39:     	jmp	0x1400869c6 <.text+0x859c6>
