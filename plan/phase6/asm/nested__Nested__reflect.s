
target/asm/x86_64-unknown-uefi/release/hv-core.efi:	file format coff-x86-64

Disassembly of section .text:

0000000140001000 <.text>:
140085d40:     	pushq	%r14
140085d42:     	pushq	%rsi
140085d43:     	pushq	%rdi
140085d44:     	pushq	%rbp
140085d45:     	pushq	%rbx
140085d46:     	subq	$0x60, %rsp
140085d4a:     	movzbl	0xb0(%rsp), %eax
140085d52:     	leaq	(%rax,%rax,2), %rax
140085d56:     	shll	$0x7, %eax
140085d59:     	leaq	(%rdx,%rax), %rsi
140085d5d:     	cmpq	$0x1, 0xf8(%rdx,%rax)
140085d66:     	jne	0x1400861fc <.text+0x851fc>
140085d6c:     	movq	0x100(%rdx,%rax), %rax
140085d74:     	movq	0x108(%rsi), %r10
140085d7b:     	movq	0x810(%r9), %r11
140085d82:     	cmpq	%r11, 0x110(%rsi)
140085d89:     	jne	0x140085db9 <.text+0x84db9>
140085d8b:     	movq	%r10, %rax
140085d8e:     	shlq	$0x34, %rax
140085d92:     	movl	$0x7, %r9d
140085d98:     	je	0x140085e5b <.text+0x84e5b>
140085d9e:     	movl	$0x8, (%rcx)
140085da4:     	movq	%r9, 0x8(%rcx)
140085da8:     	movq	%r10, 0x10(%rcx)
140085dac:     	movq	$0x1000, 0x18(%rcx)     # imm = 0x1000
140085db4:     	jmp	0x140086345 <.text+0x85345>
140085db9:     	movq	%rdx, %rbx
140085dbc:     	movq	%r8, %r14
140085dbf:     	movq	%rcx, %rdi
140085dc2:     	movq	0x810(%r9), %rcx
140085dc9:     	leaq	0x20(%rsp), %rcx
140085dce:     	movq	%r9, %rdx
140085dd1:     	movq	%rax, %r8
140085dd4:     	callq	0x140080930 <.text+0x7f930>
140085dd9:     	movl	0x20(%rsp), %eax
140085ddd:     	cmpl	$-0x1, %eax
140085de0:     	je	0x140085e2f <.text+0x84e2f>
140085de2:     	movl	0x24(%rsp), %ecx
140085de6:     	movq	0x28(%rsp), %rdx
140085deb:     	movq	0x30(%rsp), %r8
140085df0:     	movq	0x38(%rsp), %r9
140085df5:     	movq	0x40(%rsp), %r10
140085dfa:     	movq	0x58(%rsp), %r11
140085dff:     	movq	%r11, 0x38(%rdi)
140085e03:     	movq	0x50(%rsp), %r11
140085e08:     	movq	%r11, 0x30(%rdi)
140085e0c:     	movq	0x48(%rsp), %r11
140085e11:     	movq	%r11, 0x28(%rdi)
140085e15:     	movl	%eax, (%rdi)
140085e17:     	movl	%ecx, 0x4(%rdi)
140085e1a:     	movq	%rdx, 0x8(%rdi)
140085e1e:     	movq	%r8, 0x10(%rdi)
140085e22:     	movq	%r9, 0x18(%rdi)
140085e26:     	movq	%r10, 0x20(%rdi)
140085e2a:     	jmp	0x140086345 <.text+0x85345>
140085e2f:     	cmpl	$0x1, 0x28(%rsp)
140085e34:     	movq	%rdi, %rcx
140085e37:     	movq	%r14, %r8
140085e3a:     	movq	%rbx, %rdx
140085e3d:     	jne	0x1400861fc <.text+0x851fc>
140085e43:     	movq	0x30(%rsp), %r10
140085e48:     	movq	%r10, %rax
140085e4b:     	shlq	$0x34, %rax
140085e4f:     	movl	$0x7, %r9d
140085e55:     	jne	0x140085d9e <.text+0x84d9e>
140085e5b:     	movq	%r10, %rax
140085e5e:     	movl	$0x6, %r9d
140085e64:     	subq	$-0x1000, %rax          # imm = 0xF000
140085e6a:     	jae	0x140085d9e <.text+0x84d9e>
140085e70:     	movq	0x678(%rdx), %r11
140085e77:     	cmpq	%r11, %r10
140085e7a:     	jae	0x140085d9e <.text+0x84d9e>
140085e80:     	cmpq	%r11, %rax
140085e83:     	ja	0x140085d9e <.text+0x84d9e>
140085e89:     	movq	0x670(%rdx), %rax
140085e90:     	addq	%r10, %rax
140085e93:     	shlq	$0x10, %rax
140085e97:     	movl	$0x7, %r9d
140085e9d:     	je	0x140085d9e <.text+0x84d9e>
140085ea3:     	movq	0xc8(%r8), %r9
140085eaa:     	sarq	$0x10, %rax
140085eae:     	movq	0x400(%r9), %r10
140085eb5:     	movq	0x408(%r9), %r11
140085ebc:     	movq	%r11, 0x28(%rsp)
140085ec1:     	movq	%r10, 0x20(%rsp)
140085ec6:     	movq	0x28(%rsp), %r10
140085ecb:     	movq	%r10, 0x408(%rax)
140085ed2:     	movq	0x20(%rsp), %r10
140085ed7:     	movq	%r10, 0x400(%rax)
140085ede:     	movq	0x410(%r9), %r10
140085ee5:     	movq	0x418(%r9), %r11
140085eec:     	movq	%r11, 0x28(%rsp)
140085ef1:     	movq	%r10, 0x20(%rsp)
140085ef6:     	movq	0x28(%rsp), %r10
140085efb:     	movq	%r10, 0x418(%rax)
140085f02:     	movq	0x20(%rsp), %r10
140085f07:     	movq	%r10, 0x410(%rax)
140085f0e:     	movq	0x420(%r9), %r10
140085f15:     	movq	0x428(%r9), %r11
140085f1c:     	movq	%r11, 0x28(%rsp)
140085f21:     	movq	%r10, 0x20(%rsp)
140085f26:     	movq	0x28(%rsp), %r10
140085f2b:     	movq	%r10, 0x428(%rax)
140085f32:     	movq	0x20(%rsp), %r10
140085f37:     	movq	%r10, 0x420(%rax)
140085f3e:     	movq	0x430(%r9), %r10
140085f45:     	movq	0x438(%r9), %r11
140085f4c:     	movq	%r11, 0x28(%rsp)
140085f51:     	movq	%r10, 0x20(%rsp)
140085f56:     	movq	0x28(%rsp), %r10
140085f5b:     	movq	%r10, 0x438(%rax)
140085f62:     	movq	0x20(%rsp), %r10
140085f67:     	movq	%r10, 0x430(%rax)
140085f6e:     	movl	0x464(%r9), %r10d
140085f75:     	movl	%r10d, 0x464(%rax)
140085f7c:     	movq	0x468(%r9), %r10
140085f83:     	movq	%r10, 0x468(%rax)
140085f8a:     	movl	0x484(%r9), %r10d
140085f91:     	movl	%r10d, 0x484(%rax)
140085f98:     	movq	0x488(%r9), %r10
140085f9f:     	movq	%r10, 0x488(%rax)
140085fa6:     	movzbl	0x4cb(%r9), %r10d
140085fae:     	movb	%r10b, 0x4cb(%rax)
140085fb5:     	movq	$-0x1001, %r10          # imm = 0xEFFF
140085fbc:     	andq	0x4d0(%r9), %r10
140085fc3:     	movzbl	0x155(%rsi), %r11d
140085fcb:     	shll	$0xc, %r11d
140085fcf:     	orq	%r10, %r11
140085fd2:     	movq	%r11, 0x4d0(%rax)
140085fd9:     	movq	0x548(%r9), %r10
140085fe0:     	movq	%r10, 0x548(%rax)
140085fe7:     	movq	0x550(%r9), %r10
140085fee:     	movq	%r10, 0x550(%rax)
140085ff5:     	movq	0x558(%r9), %r10
140085ffc:     	movq	%r10, 0x558(%rax)
140086003:     	movq	0x560(%r9), %r10
14008600a:     	movq	%r10, 0x560(%rax)
140086011:     	movq	0x568(%r9), %r10
140086018:     	movq	%r10, 0x568(%rax)
14008601f:     	movq	0x570(%r9), %r10
140086026:     	movq	%r10, 0x570(%rax)
14008602d:     	movq	0x578(%r9), %r10
140086034:     	movq	%r10, 0x578(%rax)
14008603b:     	movq	0x5d8(%r9), %r10
140086042:     	movq	%r10, 0x5d8(%rax)
140086049:     	movq	0x5e0(%r9), %r10
140086050:     	movq	%r10, 0x5e0(%rax)
140086057:     	movq	0x5e8(%r9), %r10
14008605e:     	movq	%r10, 0x5e8(%rax)
140086065:     	movq	0x5f0(%r9), %r10
14008606c:     	movq	%r10, 0x5f0(%rax)
140086073:     	movq	0x5f8(%r9), %r10
14008607a:     	movq	%r10, 0x5f8(%rax)
140086081:     	movq	0x640(%r9), %r10
140086088:     	movq	%r10, 0x640(%rax)
14008608f:     	cmpb	$0x2, 0x8b(%rsi)
140086096:     	je	0x1400860a6 <.text+0x850a6>
140086098:     	movq	0x668(%r9), %r10
14008609f:     	movq	%r10, 0x668(%rax)
1400860a6:     	movl	0x14c(%rsi), %r10d
1400860ad:     	movq	0x60(%r9), %r11
1400860b1:     	movl	%r11d, %ebx
1400860b4:     	shrl	$0x8, %ebx
1400860b7:     	cmpb	$0x2, %r10b
1400860bb:     	cmovnel	%r10d, %ebx
1400860bf:     	movq	0xb8(%rsp), %r10
1400860c7:     	movl	%r11d, %edi
1400860ca:     	andl	$0xf, %edi
1400860cd:     	movq	$-0x110, %r14           # imm = 0xFEF0
1400860d4:     	andq	0x60(%rax), %r14
1400860d8:     	orq	%rdi, %r14
1400860db:     	andl	$0x1, %ebx
1400860de:     	shll	$0x8, %ebx
1400860e1:     	orq	%r14, %rbx
1400860e4:     	movzbl	0x151(%rsi), %ebp
1400860eb:     	movl	%r11d, %r14d
1400860ee:     	andl	$0x200, %r14d           # imm = 0x200
1400860f5:     	movq	%rbx, %rdi
1400860f8:     	andq	$-0x201, %rdi           # imm = 0xFDFF
1400860ff:     	orq	%r14, %rdi
140086102:     	testb	$0x1, %bpl
140086106:     	cmoveq	%rbx, %rdi
14008610a:     	testb	$0x2, %bpl
14008610e:     	je	0x14008613f <.text+0x8513f>
140086110:     	movl	$0x800, %ebx            # imm = 0x800
140086115:     	testl	$0x800, %r11d           # imm = 0x800
14008611c:     	jne	0x14008612b <.text+0x8512b>
14008611e:     	movzbl	0x153(%rsi), %ebx
140086125:     	andl	$0x1, %ebx
140086128:     	shll	$0xb, %ebx
14008612b:     	andq	$-0x1801, %rdi          # imm = 0xE7FF
140086132:     	orq	%rbx, %rdi
140086135:     	andl	$0x1000, %r11d          # imm = 0x1000
14008613c:     	orq	%r11, %rdi
14008613f:     	movq	%rdi, 0x60(%rax)
140086143:     	movq	0x68(%rax), %r11
140086147:     	movq	0x68(%r9), %r9
14008614b:     	andl	$0x1, %r9d
14008614f:     	andq	$-0x2, %r11
140086153:     	orq	%r9, %r11
140086156:     	movq	%r11, 0x68(%rax)
14008615a:     	movq	0x10(%r10), %r9
14008615e:     	movq	%r9, 0x70(%rax)
140086162:     	movq	0x18(%r10), %r9
140086166:     	movq	%r9, 0x78(%rax)
14008616a:     	movq	0x20(%r10), %r9
14008616e:     	movq	%r9, 0x80(%rax)
140086175:     	movq	0x28(%r10), %r9
140086179:     	movq	%r9, 0x88(%rax)
140086180:     	cmpl	$0x1, 0x138(%rsi)
140086187:     	jne	0x1400861a1 <.text+0x851a1>
140086189:     	movabsq	$-0x80000001, %r9       # imm = 0xFFFFFFFF7FFFFFFF
140086193:     	andq	0x140(%rsi), %r9
14008619a:     	movq	%r9, 0xa8(%rax)
1400861a1:     	movq	0x30(%r10), %r9
1400861a5:     	movq	%r9, 0xc8(%rax)
1400861ac:     	movzbl	(%r10), %r9d
1400861b0:     	movb	%r9b, 0xd0(%rax)
1400861b7:     	movq	0x1(%r10), %r9
1400861bb:     	movq	0x8(%r10), %r10
1400861bf:     	movq	%r10, 0x27(%rsp)
1400861c4:     	movq	%r9, 0x20(%rsp)
1400861c9:     	movzbl	0x2e(%rsp), %r9d
1400861cf:     	movb	%r9b, 0xdf(%rax)
1400861d6:     	movzwl	0x2c(%rsp), %r9d
1400861dc:     	movw	%r9w, 0xdd(%rax)
1400861e4:     	movl	0x28(%rsp), %r9d
1400861e9:     	movl	%r9d, 0xd9(%rax)
1400861f0:     	movq	0x20(%rsp), %r9
1400861f5:     	movq	%r9, 0xd1(%rax)
1400861fc:     	movq	$0x0, 0x138(%rsi)
140086207:     	movq	$0x2, 0xe0(%rsi)
140086212:     	movb	$0x2, 0x14c(%rsi)
140086219:     	movb	$0x0, 0x156(%rsi)
140086220:     	movq	0xc0(%r8), %rax
140086227:     	movq	0xd8(%r8), %r9
14008622e:     	movzbl	0x121(%r8), %r10d
140086236:     	cmpq	$0xff, %r10
14008623d:     	je	0x140086283 <.text+0x85283>
14008623f:     	movl	0x110(%r8), %r11d
140086246:     	movzbl	0x114(%r8), %ebx
14008624e:     	movl	%r11d, 0xf0(%r8,%r10,8)
140086256:     	movb	%bl, 0xf4(%r8,%r10,8)
14008625e:     	movl	0x118(%r8), %r10d
140086265:     	movzbl	0x11c(%r8), %r11d
14008626d:     	movl	%r10d, 0x110(%r8)
140086274:     	movb	%r11b, 0x114(%r8)
14008627b:     	movb	$-0x1, 0x121(%r8)
140086283:     	movq	%rax, 0xc8(%r8)
14008628a:     	movq	%r9, 0x78(%r8)
14008628e:     	movb	$-0x1, 0x140f(%rdx)
140086295:     	movq	0x13c8(%rdx), %r9
14008629c:     	movq	%r9, 0x578(%rax)
1400862a3:     	movq	0x13c0(%rdx), %r9
1400862aa:     	movq	%r9, 0x5f8(%rax)
1400862b1:     	movq	$0x400, 0x560(%rax)     # imm = 0x400
1400862bc:     	movzbl	0x13d0(%rdx), %r9d
1400862c4:     	shll	$0xe, %r9d
1400862c8:     	orq	%r9, 0x568(%rax)
1400862cf:     	andb	$-0x2, 0x572(%rax)
1400862d6:     	andb	$-0x2, 0x68(%rax)
1400862da:     	cmpb	$0x0, 0x140c(%rdx)
1400862e1:     	je	0x1400862e7 <.text+0x852e7>
1400862e3:     	movb	$0x2, 0x5d(%rax)
1400862e7:     	andl	$0x1dbf, 0x110(%r8)     # imm = 0x1DBF
1400862f2:     	movq	0x60(%rax), %r9
1400862f6:     	testl	$0x2000000, %r9d        # imm = 0x2000000
1400862fd:     	jne	0x14008631f <.text+0x8531f>
1400862ff:     	movb	$0x0, 0x13e9(%rdx)
140086306:     	movl	0x8(%rax), %r9d
14008630a:     	movl	%r9d, %edx
14008630d:     	orl	$0x2, %edx
140086310:     	cmpl	%r9d, %edx
140086313:     	je	0x14008633f <.text+0x8533f>
140086315:     	movl	%edx, 0x8(%rax)
140086318:     	movl	$0x1ffe, %eax           # imm = 0x1FFE
14008631d:     	jmp	0x140086338 <.text+0x85338>
14008631f:     	testl	$0x200, %r9d            # imm = 0x200
140086326:     	je	0x14008633f <.text+0x8533f>
140086328:     	andq	$-0x201, %r9            # imm = 0xFDFF
14008632f:     	movq	%r9, 0x60(%rax)
140086333:     	movl	$0x1ff7, %eax           # imm = 0x1FF7
140086338:     	andl	%eax, 0x110(%r8)
14008633f:     	movl	$0xffffffff, (%rcx)     # imm = 0xFFFFFFFF
140086345:     	addq	$0x60, %rsp
140086349:     	popq	%rbx
14008634a:     	popq	%rbp
14008634b:     	popq	%rdi
14008634c:     	popq	%rsi
14008634d:     	popq	%r14
14008634f:     	retq
