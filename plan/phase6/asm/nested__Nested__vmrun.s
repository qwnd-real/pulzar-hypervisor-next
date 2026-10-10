
target/asm/x86_64-unknown-uefi/release/hv-core.efi:	file format coff-x86-64

Disassembly of section .text:

0000000140001000 <.text>:
140087d30:     	pushq	%r15
140087d32:     	pushq	%r14
140087d34:     	pushq	%r13
140087d36:     	pushq	%r12
140087d38:     	pushq	%rsi
140087d39:     	pushq	%rdi
140087d3a:     	pushq	%rbp
140087d3b:     	pushq	%rbx
140087d3c:     	subq	$0x8b8, %rsp            # imm = 0x8B8
140087d43:     	movq	%rcx, %rbx
140087d46:     	movq	0x920(%rsp), %r14
140087d4e:     	movzbl	0xaff3c(%rip), %eax     # 0x140137c91
140087d55:     	cmpb	$0x2, %al
140087d57:     	jne	0x14008854d <.text+0x8754d>
140087d5d:     	movq	%r14, %rax
140087d60:     	shlq	$0x34, %rax
140087d64:     	jne	0x140087d78 <.text+0x86d78>
140087d66:     	movzbl	0xaff25(%rip), %ecx     # 0x140137c92
140087d6d:     	movq	%r14, %rax
140087d70:     	shrq	%cl, %rax
140087d73:     	testq	%rax, %rax
140087d76:     	je	0x140087da3 <.text+0x86da3>
140087d78:     	movq	$0x2, 0x8(%rbx)
140087d80:     	movl	$0x80000b0d, %eax       # imm = 0x80000B0D
140087d85:     	movq	%rax, 0x10(%rbx)
140087d89:     	movl	$0xffffffff, (%rbx)     # imm = 0xFFFFFFFF
140087d8f:     	addq	$0x8b8, %rsp            # imm = 0x8B8
140087d96:     	popq	%rbx
140087d97:     	popq	%rbp
140087d98:     	popq	%rdi
140087d99:     	popq	%rsi
140087d9a:     	popq	%r12
140087d9c:     	popq	%r13
140087d9e:     	popq	%r14
140087da0:     	popq	%r15
140087da2:     	retq
140087da3:     	movabsq	$0xffffffffff000, %rsi  # imm = 0xFFFFFFFFFF000
140087dad:     	movq	%r14, %rbp
140087db0:     	andq	%rsi, %rbp
140087db3:     	movq	%rbp, 0xa8(%rsp)
140087dbb:     	cmpq	$0x0, 0x13e0(%rdx)
140087dc3:     	je	0x140087d78 <.text+0x86d78>
140087dc5:     	cmpb	$0x0, 0x930(%rsp)
140087dcd:     	movq	%r8, 0x50(%rsp)
140087dd2:     	je	0x140087f57 <.text+0x86f57>
140087dd8:     	movl	0x600(%rdx), %ecx
140087dde:     	movzbl	%cl, %eax
140087de1:     	leaq	(%rax,%rax,2), %r10
140087de5:     	shll	$0x7, %r10d
140087de9:     	cmpq	$0x1, 0xf8(%rdx,%r10)
140087df2:     	jne	0x140087e02 <.text+0x86e02>
140087df4:     	addq	%rdx, %r10
140087df7:     	movl	%ecx, %eax
140087df9:     	cmpq	%rbp, 0x100(%r10)
140087e00:     	je	0x140087e75 <.text+0x86e75>
140087e02:     	movl	%ecx, %eax
140087e04:     	shrl	$0x8, %eax
140087e07:     	movzbl	%al, %r10d
140087e0b:     	leaq	(%r10,%r10,2), %r10
140087e0f:     	shll	$0x7, %r10d
140087e13:     	cmpq	$0x1, 0xf8(%rdx,%r10)
140087e1c:     	jne	0x140087e2a <.text+0x86e2a>
140087e1e:     	addq	%rdx, %r10
140087e21:     	cmpq	%rbp, 0x100(%r10)
140087e28:     	je	0x140087e75 <.text+0x86e75>
140087e2a:     	movl	%ecx, %eax
140087e2c:     	shrl	$0x10, %eax
140087e2f:     	movzbl	%al, %r10d
140087e33:     	leaq	(%r10,%r10,2), %r10
140087e37:     	shll	$0x7, %r10d
140087e3b:     	cmpq	$0x1, 0xf8(%rdx,%r10)
140087e44:     	jne	0x140087e52 <.text+0x86e52>
140087e46:     	addq	%rdx, %r10
140087e49:     	cmpq	%rbp, 0x100(%r10)
140087e50:     	je	0x140087e75 <.text+0x86e75>
140087e52:     	movl	%ecx, %eax
140087e54:     	shrl	$0x18, %eax
140087e57:     	leaq	(%rax,%rax,2), %rcx
140087e5b:     	shll	$0x7, %ecx
140087e5e:     	cmpq	$0x1, 0xf8(%rdx,%rcx)
140087e67:     	jne	0x140087ec2 <.text+0x86ec2>
140087e69:     	addq	%rdx, %rcx
140087e6c:     	cmpq	%rbp, 0x100(%rcx)
140087e73:     	jne	0x140087ec2 <.text+0x86ec2>
140087e75:     	cmpb	$-0x1, %al
140087e77:     	je	0x140087ec2 <.text+0x86ec2>
140087e79:     	movzbl	%al, %ecx
140087e7c:     	cmpb	$0x3, %al
140087e7e:     	ja	0x140088651 <.text+0x87651>
140087e84:     	leaq	(%rcx,%rcx,2), %rax
140087e88:     	shll	$0x7, %eax
140087e8b:     	testb	$0x1, 0xf8(%rdx,%rax)
140087e93:     	je	0x140087ec2 <.text+0x86ec2>
140087e95:     	addq	%rdx, %rax
140087e98:     	movq	0x110(%rax), %rdi
140087e9f:     	movq	0x100(%rax), %r13
140087ea6:     	movq	0x108(%rax), %rax
140087ead:     	movq	%rax, 0x48(%rsp)
140087eb2:     	movq	0x810(%r9), %rax
140087eb9:     	cmpq	%rax, %rdi
140087ebc:     	je	0x140088276 <.text+0x87276>
140087ec2:     	movq	%rdx, %r12
140087ec5:     	movq	0x810(%r9), %rdi
140087ecc:     	leaq	0xb8(%rsp), %rcx
140087ed4:     	movq	%r9, %r15
140087ed7:     	movq	%r9, %rdx
140087eda:     	movq	%rbp, %r8
140087edd:     	callq	0x140080930 <.text+0x7f930>
140087ee2:     	movl	0xb8(%rsp), %eax
140087ee9:     	cmpl	$-0x1, %eax
140087eec:     	je	0x14008824d <.text+0x8724d>
140087ef2:     	movl	0xbc(%rsp), %ecx
140087ef9:     	movq	0xc0(%rsp), %rdx
140087f01:     	movq	0xc8(%rsp), %r8
140087f09:     	movq	0xd0(%rsp), %r9
140087f11:     	movq	0xd8(%rsp), %r10
140087f19:     	movq	0xf0(%rsp), %r11
140087f21:     	movq	%r11, 0x38(%rbx)
140087f25:     	movq	0xe8(%rsp), %r11
140087f2d:     	movq	%r11, 0x30(%rbx)
140087f31:     	movq	0xe0(%rsp), %r11
140087f39:     	movq	%r11, 0x28(%rbx)
140087f3d:     	movl	%eax, (%rbx)
140087f3f:     	movl	%ecx, 0x4(%rbx)
140087f42:     	movq	%rdx, 0x8(%rbx)
140087f46:     	movq	%r8, 0x10(%rbx)
140087f4a:     	movq	%r9, 0x18(%rbx)
140087f4e:     	movq	%r10, 0x20(%rbx)
140087f52:     	jmp	0x140087d8f <.text+0x86d8f>
140087f57:     	movb	$0x24, %cl
140087f59:     	movb	%cl, 0x60(%rsp)
140087f5d:     	movw	%r8w, 0x61(%rsp)
140087f63:     	shrl	$0x10, %r8d
140087f67:     	movb	%r8b, 0x63(%rsp)
140087f6c:     	movl	%eax, 0x64(%rsp)
140087f70:     	movq	%r10, 0x68(%rsp)
140087f75:     	movq	0xafd74(%rip), %rax     # 0x140137cf0
140087f7c:     	cmpq	$0x4, %rax
140087f80:     	jbe	0x1400880a4 <.text+0x870a4>
140087f86:     	leaq	0xa8(%rsp), %rax
140087f8e:     	movq	%rax, 0x4b8(%rsp)
140087f96:     	leaq	-0x73f1d(%rip), %rax    # 0x140014080 <.text+0x13080>
140087f9d:     	movq	%rax, 0x4c0(%rsp)
140087fa5:     	leaq	0x60(%rsp), %rax
140087faa:     	movq	%rax, 0x4c8(%rsp)
140087fb2:     	leaq	0x3857(%rip), %rax      # 0x14008b810 <.text+0x8a810>
140087fb9:     	movq	%rax, 0x4d0(%rsp)
140087fc1:     	movq	$0x5, 0xe8(%rsp)
140087fcd:     	leaq	0x8ea1f(%rip), %rax     # 0x1401169f3
140087fd4:     	movq	%rax, 0xf0(%rsp)
140087fdc:     	movq	$0xd, 0xf8(%rsp)
140087fe8:     	leaq	0x8e9d1(%rip), %rcx     # 0x1401169c0
140087fef:     	movq	%rcx, 0x108(%rsp)
140087ff7:     	leaq	0x4b8(%rsp), %rcx
140087fff:     	movq	%rcx, 0x110(%rsp)
140088007:     	movq	$0x0, 0xb8(%rsp)
140088013:     	movq	%rax, 0xc0(%rsp)
14008801b:     	movq	$0xd, 0xc8(%rsp)
140088027:     	movq	$0x0, 0xd0(%rsp)
140088033:     	leaq	0x8e886(%rip), %rax     # 0x1401168c0
14008803a:     	movq	%rax, 0xd8(%rsp)
140088042:     	movq	$0x1a, 0xe0(%rsp)
14008804e:     	movabsq	$0x7f00000001, %rax     # imm = 0x7F00000001
140088058:     	movq	%rax, 0x100(%rsp)
140088060:     	movq	0xafa59(%rip), %rax     # 0x140137ac0
140088067:     	cmpq	$0x2, %rax
14008806b:     	leaq	0x8e4ce(%rip), %r8      # 0x140116540
140088072:     	cmoveq	0xa8fce(%rip), %r8      # 0x140131048
14008807a:     	leaq	0x8e4ef(%rip), %rcx     # 0x140116570
140088081:     	cmoveq	0xa8fb7(%rip), %rcx     # 0x140131040
140088089:     	leaq	0xb8(%rsp), %rax
140088091:     	movq	%rdx, %rsi
140088094:     	movq	%rax, %rdx
140088097:     	movq	%r9, %rdi
14008809a:     	callq	*0x20(%r8)
14008809e:     	movq	%rdi, %r9
1400880a1:     	movq	%rsi, %rdx
1400880a4:     	movq	0xcc0(%rdx), %rax
1400880ab:     	incq	%rax
1400880ae:     	movq	$-0x1, %rcx
1400880b5:     	cmoveq	%rcx, %rax
1400880b9:     	movq	%rax, 0xcc0(%rdx)
1400880c0:     	movq	0x1338(%rdx), %rax
1400880c7:     	incq	%rax
1400880ca:     	cmoveq	%rcx, %rax
1400880ce:     	movq	%rdx, %rdi
1400880d1:     	movq	%rax, 0x1338(%rdx)
1400880d8:     	movq	%rbp, %rsi
1400880db:     	orq	$0x70, %rsi
1400880df:     	movq	$-0x1, 0xb0(%rsp)
1400880eb:     	movl	$0x80000b0d, %eax       # imm = 0x80000B0D
1400880f0:     	addq	$0x7ffff4f5, %rax       # imm = 0x7FFFF4F5
1400880f6:     	leaq	0x4b8(%rsp), %rcx
1400880fe:     	movq	%r9, %r14
140088101:     	movq	%r9, %rdx
140088104:     	movq	%rsi, %r8
140088107:     	movq	%rax, %r9
14008810a:     	callq	0x140095e40 <.text+0x94e40>
14008810f:     	movq	0x4b8(%rsp), %rcx
140088117:     	cmpq	$-0x1, %rcx
14008811b:     	je	0x140088160 <.text+0x87160>
14008811d:     	movq	0x4c0(%rsp), %rdx
140088125:     	movq	0x4c8(%rsp), %r8
14008812d:     	movl	$0x5, %r9d
140088133:     	movb	$0x20, %al
140088135:     	movb	%al, 0x8(%rbx)
140088138:     	movl	0x58(%rsp), %eax
14008813c:     	movl	0x5b(%rsp), %r11d
140088141:     	movl	%eax, 0x9(%rbx)
140088144:     	movl	%r11d, 0xc(%rbx)
140088148:     	movq	%rcx, 0x10(%rbx)
14008814c:     	movq	%rdx, 0x18(%rbx)
140088150:     	movq	%r8, 0x20(%rbx)
140088154:     	movq	%r10, 0x28(%rbx)
140088158:     	movl	%r9d, (%rbx)
14008815b:     	jmp	0x140087d8f <.text+0x86d8f>
140088160:     	movq	0x878(%r14), %rax
140088167:     	movq	0x880(%r14), %rcx
14008816e:     	movq	%r14, 0x4b8(%rsp)
140088176:     	movq	%rax, 0x4c0(%rsp)
14008817e:     	movq	%rcx, 0x4c8(%rsp)
140088186:     	movq	$0x8, 0x20(%rsp)
14008818f:     	leaq	0xb8(%rsp), %rcx
140088197:     	leaq	0x4b8(%rsp), %rdx
14008819f:     	leaq	0xb0(%rsp), %r9
1400881a7:     	movq	%rsi, %r8
1400881aa:     	callq	0x14007b890 <.text+0x7a890>
1400881af:     	movq	0xb8(%rsp), %rax
1400881b7:     	cmpq	$-0x1, %rax
1400881bb:     	je	0x1400881dd <.text+0x871dd>
1400881bd:     	movq	%rax, %rdx
1400881c0:     	subq	$0x1d, %rdx
1400881c4:     	movl	$0xb, %ecx
1400881c9:     	cmovaeq	%rdx, %rcx
1400881cd:     	cmpq	$0x3, %rcx
1400881d1:     	je	0x1400881dd <.text+0x871dd>
1400881d3:     	cmpq	$0x6, %rcx
1400881d7:     	jne	0x14008835f <.text+0x8735f>
1400881dd:     	movq	0x50(%rsp), %r15
1400881e2:     	movq	0xc0(%r15), %rcx
1400881e9:     	movq	%rbp, 0x5f8(%rcx)
1400881f0:     	movq	$0x400, 0x560(%rcx)     # imm = 0x400
1400881fb:     	movzbl	0x121(%r15), %eax
140088203:     	xorl	%edx, %edx
140088205:     	cmpb	$-0x1, %al
140088207:     	setne	%dl
14008820a:     	andl	$0x1fbf, 0x110(%r15,%rdx,8) # imm = 0x1FBF
140088216:     	movq	0x60(%rcx), %rdx
14008821a:     	testl	$0x2000000, %edx        # imm = 0x2000000
140088220:     	jne	0x14008831e <.text+0x8731e>
140088226:     	movb	$0x0, 0x13e9(%rdi)
14008822d:     	movl	0x8(%rcx), %r8d
140088231:     	movl	%r8d, %edx
140088234:     	orl	$0x2, %edx
140088237:     	cmpl	%r8d, %edx
14008823a:     	je	0x140088345 <.text+0x87345>
140088240:     	movl	%edx, 0x8(%rcx)
140088243:     	movl	$0x1ffe, %ecx           # imm = 0x1FFE
140088248:     	jmp	0x140088336 <.text+0x87336>
14008824d:     	cmpb	$0x0, 0xc0(%rsp)
140088255:     	je	0x140088352 <.text+0x87352>
14008825b:     	movq	0xc8(%rsp), %rax
140088263:     	movq	%rax, 0x48(%rsp)
140088268:     	movq	%rbp, %r13
14008826b:     	movq	0x50(%rsp), %r8
140088270:     	movq	%r12, %rdx
140088273:     	movq	%r15, %r9
140088276:     	movq	%rdx, %rcx
140088279:     	movq	%rdx, %r12
14008827c:     	movq	%r8, %rdx
14008827f:     	movq	%r9, 0xa0(%rsp)
140088287:     	movq	%r9, %r8
14008828a:     	movq	%rbp, %r9
14008828d:     	callq	0x140086350 <.text+0x85350>
140088292:     	movl	%eax, %r15d
140088295:     	movzbl	%al, %eax
140088298:     	leaq	(%rax,%rax,2), %rax
14008829c:     	shll	$0x7, %eax
14008829f:     	movq	$0x1, 0xf8(%r12,%rax)
1400882ab:     	movq	%r13, 0x100(%r12,%rax)
1400882b3:     	movq	0x48(%rsp), %r13
1400882b8:     	movq	%r13, 0x108(%r12,%rax)
1400882c0:     	movq	%rdi, 0x110(%r12,%rax)
1400882c8:     	leaq	0x4b8(%rsp), %rdi
1400882d0:     	movl	$0x400, %r8d            # imm = 0x400
1400882d6:     	movq	%rdi, %rcx
1400882d9:     	xorl	%edx, %edx
1400882db:     	callq	0x1400e8840 <.text+0xe7840>
1400882e0:     	addq	$0xfff, %rsi            # imm = 0xFFF
1400882e7:     	andq	%r13, %rsi
1400882ea:     	leaq	0x400(%rsi), %rcx
1400882f1:     	cmpq	0x678(%r12), %rcx
1400882f9:     	jbe	0x1400883a0 <.text+0x873a0>
1400882ff:     	movl	$0x8, (%rbx)
140088305:     	movq	$0x6, 0x8(%rbx)
14008830d:     	movq	%rsi, 0x10(%rbx)
140088311:     	movq	$0x400, 0x18(%rbx)      # imm = 0x400
140088319:     	jmp	0x140087d8f <.text+0x86d8f>
14008831e:     	testl	$0x200, %edx            # imm = 0x200
140088324:     	je	0x140088345 <.text+0x87345>
140088326:     	andq	$-0x201, %rdx           # imm = 0xFDFF
14008832d:     	movq	%rdx, 0x60(%rcx)
140088331:     	movl	$0x1ff7, %ecx           # imm = 0x1FF7
140088336:     	xorl	%edx, %edx
140088338:     	cmpb	$-0x1, %al
14008833a:     	setne	%dl
14008833d:     	andl	%ecx, 0x110(%r15,%rdx,8)
140088345:     	movq	$0x0, 0x8(%rbx)
14008834d:     	jmp	0x140087d89 <.text+0x86d89>
140088352:     	movb	$0x25, %cl
140088354:     	movq	%r12, %rdx
140088357:     	movq	%r15, %r9
14008835a:     	jmp	0x140087f59 <.text+0x86f59>
14008835f:     	movl	0xb9(%rsp), %ecx
140088366:     	movl	0xbc(%rsp), %edx
14008836d:     	movl	%edx, 0x5b(%rsp)
140088371:     	movl	%ecx, 0x58(%rsp)
140088375:     	movq	0xc0(%rsp), %rcx
14008837d:     	movq	0xc8(%rsp), %rdx
140088385:     	movq	0xd0(%rsp), %r8
14008838d:     	movl	$0x3, %r9d
140088393:     	movq	0xd8(%rsp), %r10
14008839b:     	jmp	0x140088135 <.text+0x87135>
1400883a0:     	movq	0x670(%r12), %rsi
1400883a8:     	addq	0x48(%rsp), %rsi
1400883ad:     	shlq	$0x10, %rsi
1400883b1:     	sarq	$0x10, %rsi
1400883b5:     	movl	$0x400, %ecx            # imm = 0x400
1400883ba:     	movq	%rdi, %rdx
1400883bd:     	rep		movsb	(%rsi), %es:(%rdi)
1400883bf:     	movzbl	0x514(%rsp), %ecx
1400883c7:     	movl	%ecx, %r9d
1400883ca:     	shll	$0x3, %ecx
1400883cd:     	movabsq	$0x701010103010100, %r8 # imm = 0x701010103010100
1400883d7:     	shrq	%cl, %r8
1400883da:     	cmpb	$0x8, %r9b
1400883de:     	movl	%r15d, %r13d
1400883e1:     	movl	$0x1, %r15d
1400883e7:     	cmovbl	%r8d, %r15d
1400883eb:     	leaq	0xb8(%rsp), %rsi
1400883f3:     	movl	$0x5c, %r8d
1400883f9:     	movq	%rsi, %rcx
1400883fc:     	callq	0x1400e8780 <.text+0xe7780>
140088401:     	movb	%r15b, 0x114(%rsp)
140088409:     	movl	%r13d, %r15d
14008840c:     	leaq	0x115(%rsp), %rcx
140088414:     	movl	$0x3a3, %r8d            # imm = 0x3A3
14008841a:     	leaq	0x515(%rsp), %rdx
140088422:     	callq	0x1400e8780 <.text+0xe7780>
140088427:     	movq	0x660(%r12), %rax
14008842f:     	movabsq	$-0xc4000001, %rcx      # imm = 0xFFFFFFFF3BFFFFFF
140088439:     	leaq	0x4000000(%rcx), %rdx
140088440:     	testl	$0x2000000, %eax        # imm = 0x2000000
140088445:     	cmoveq	%rcx, %rdx
140088449:     	andq	0x118(%rsp), %rdx
140088451:     	addq	$0x2000000, %rcx        # imm = 0x2000000
140088458:     	andq	%rdx, %rcx
14008845b:     	testl	$0x10000, %eax          # imm = 0x10000
140088460:     	cmovneq	%rdx, %rcx
140088464:     	movq	%rcx, 0x118(%rsp)
14008846c:     	movq	%rsi, 0x30(%rsp)
140088471:     	movq	0x48(%rsp), %rax
140088476:     	movq	%rax, 0x28(%rsp)
14008847b:     	movb	%r13b, 0x20(%rsp)
140088480:     	leaq	0x60(%rsp), %rcx
140088485:     	movq	%r12, %rdx
140088488:     	movq	0x50(%rsp), %r8
14008848d:     	movq	0xa0(%rsp), %r9
140088495:     	callq	0x140088f20 <.text+0x87f20>
14008849a:     	movl	0x60(%rsp), %eax
14008849e:     	cmpl	$-0x1, %eax
1400884a1:     	je	0x140088519 <.text+0x87519>
1400884a3:     	movl	0x64(%rsp), %ecx
1400884a7:     	movzbl	0x68(%rsp), %edx
1400884ac:     	movzwl	0x69(%rsp), %r8d
1400884b2:     	movzbl	0x6b(%rsp), %r9d
1400884b8:     	movl	0x6c(%rsp), %r10d
1400884bd:     	movq	0x70(%rsp), %r11
1400884c2:     	movq	0x90(%rsp), %rsi
1400884ca:     	movq	%rsi, 0x30(%rbx)
1400884ce:     	movq	0x88(%rsp), %rsi
1400884d6:     	movq	%rsi, 0x28(%rbx)
1400884da:     	movq	0x80(%rsp), %rsi
1400884e2:     	movq	%rsi, 0x20(%rbx)
1400884e6:     	movq	0x78(%rsp), %rsi
1400884eb:     	movq	%rsi, 0x18(%rbx)
1400884ef:     	movq	0x98(%rsp), %rsi
1400884f7:     	movq	%rsi, 0x38(%rbx)
1400884fb:     	movl	%eax, (%rbx)
1400884fd:     	movl	%ecx, 0x4(%rbx)
140088500:     	movb	%dl, 0x8(%rbx)
140088503:     	movb	%r9b, 0xb(%rbx)
140088507:     	movw	%r8w, 0x9(%rbx)
14008850c:     	movl	%r10d, 0xc(%rbx)
140088510:     	movq	%r11, 0x10(%rbx)
140088514:     	jmp	0x140087d8f <.text+0x86d8f>
140088519:     	movzbl	0x68(%rsp), %ecx
14008851e:     	movl	0x6c(%rsp), %eax
140088522:     	cmpb	$-0x1, %cl
140088525:     	je	0x140088576 <.text+0x87576>
140088527:     	movzbl	0x6b(%rsp), %edx
14008852c:     	shll	$0x10, %edx
14008852f:     	movzwl	0x69(%rsp), %r8d
140088535:     	orl	%edx, %r8d
140088538:     	movq	0x70(%rsp), %r10
14008853d:     	movq	%r12, %rdx
140088540:     	movq	0xa0(%rsp), %r9
140088548:     	jmp	0x140087f59 <.text+0x86f59>
14008854d:     	movq	%r8, %rsi
140088550:     	movq	%rdx, %r15
140088553:     	movq	%r9, %rdi
140088556:     	callq	0x1400fedd0 <.text+0xfddd0>
14008855b:     	movq	%rdi, %r9
14008855e:     	movq	%r15, %rdx
140088561:     	movq	%rsi, %r8
140088564:     	movq	%r14, %rax
140088567:     	shlq	$0x34, %rax
14008856b:     	jne	0x140087d78 <.text+0x86d78>
140088571:     	jmp	0x140087d66 <.text+0x86d66>
140088576:     	movq	0x928(%rsp), %rcx
14008857e:     	movq	%rcx, 0x40(%rsp)
140088583:     	movq	%r14, 0x38(%rsp)
140088588:     	movq	%rsi, 0x30(%rsp)
14008858d:     	movb	%r15b, 0x28(%rsp)
140088592:     	movl	%eax, 0x20(%rsp)
140088596:     	leaq	0x60(%rsp), %rcx
14008859b:     	movq	%r12, %rdx
14008859e:     	movq	0x50(%rsp), %r8
1400885a3:     	movq	0xa0(%rsp), %r9
1400885ab:     	callq	0x140089a50 <.text+0x88a50>
1400885b0:     	cmpl	$-0x1, 0x60(%rsp)
1400885b5:     	je	0x14008860f <.text+0x8760f>
1400885b7:     	movq	0x98(%rsp), %rax
1400885bf:     	movq	%rax, 0x38(%rbx)
1400885c3:     	movq	0x90(%rsp), %rax
1400885cb:     	movq	%rax, 0x30(%rbx)
1400885cf:     	movq	0x88(%rsp), %rax
1400885d7:     	movq	%rax, 0x28(%rbx)
1400885db:     	movq	0x80(%rsp), %rax
1400885e3:     	movq	%rax, 0x20(%rbx)
1400885e7:     	movq	0x78(%rsp), %rax
1400885ec:     	movq	%rax, 0x18(%rbx)
1400885f0:     	movq	0x70(%rsp), %rax
1400885f5:     	movq	%rax, 0x10(%rbx)
1400885f9:     	movq	0x60(%rsp), %rax
1400885fe:     	movq	0x68(%rsp), %rcx
140088603:     	movq	%rcx, 0x8(%rbx)
140088607:     	movq	%rax, (%rbx)
14008860a:     	jmp	0x140087d8f <.text+0x86d8f>
14008860f:     	movq	0xcb8(%r12), %rax
140088617:     	incq	%rax
14008861a:     	movq	$-0x1, %rcx
140088621:     	cmoveq	%rcx, %rax
140088625:     	movq	%rax, 0xcb8(%r12)
14008862d:     	movq	0x1330(%r12), %rax
140088635:     	incq	%rax
140088638:     	cmoveq	%rcx, %rax
14008863c:     	movq	%rax, 0x1330(%r12)
140088644:     	movq	$0x1, 0x8(%rbx)
14008864c:     	jmp	0x140087d89 <.text+0x86d89>
140088651:     	leaq	0x8e250(%rip), %r8      # 0x1401168a8
140088658:     	movl	$0x4, %edx
14008865d:     	callq	0x1400fc029 <.text+0xfb029>
140088662:     	ud2
