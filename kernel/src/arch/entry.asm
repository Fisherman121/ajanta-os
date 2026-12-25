; Kernel entry. The bootloader jumps here in 32-bit protected mode with
; EBX pointing at the boot info block.

[bits 32]
section .text.boot
global _start
extern kmain
extern __bss_start
extern __bss_end

_start:
    cli
    mov esp, boot_stack_top
    mov esi, ebx                    ; keep boot info pointer

    ; The flat image does not contain .bss, so clear it here.
    mov edi, __bss_start
    mov ecx, __bss_end
    sub ecx, edi
    shr ecx, 2
    xor eax, eax
    rep stosd

    fninit                          ; x87 is the only FPU state we use
    push esi
    call kmain
.hang:
    cli
    hlt
    jmp .hang

section .bss
align 16
global boot_stack_top
boot_stack_bottom:
    resb 65536
boot_stack_top:
