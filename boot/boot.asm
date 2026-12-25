; Ajanta bootloader.
;
; Sector 0 is the MBR that the BIOS loads at 0x7C00. It loads the three
; sectors after it (stage 2) to 0x7E00 and jumps there. Stage 2 loads the
; kernel image, collects the BIOS memory map and the VGA ROM font, enables
; the A20 line, switches to 32-bit protected mode, copies the kernel to 1 MiB
; and jumps into it with a pointer to the boot info block in EBX.
;
; Disk layout: LBA 0 MBR, LBA 1-3 stage 2, LBA 4.. kernel, LBA 2048.. file system.

[bits 16]
[org 0x7C00]

KERNEL_LBA      equ 4
LOAD_SEG        equ 0x1000          ; kernel is first loaded to 0x10000
BOOTINFO        equ 0x4F00          ; struct handed to the kernel
E820_BUF        equ 0x5000
FONT_BUF        equ 0x6000

mbr:
    cli
    xor ax, ax
    mov ds, ax
    mov es, ax
    mov ss, ax
    mov sp, 0x7C00
    sti
    mov [boot_drive], dl

    mov word [dap.count], 3
    mov word [dap.offset], 0x7E00
    mov word [dap.segment], 0
    mov dword [dap.lba], 1
    call read_disk
    jmp stage2

; Reads using the DAP below (INT 13h extensions, LBA addressing).
read_disk:
    mov si, dap
    mov ah, 0x42
    mov dl, [boot_drive]
    int 0x13
    jc .fail
    ret
.fail:
    mov si, msg_disk
    call print
    jmp halt16

print:                              ; DS:SI -> zero terminated string
    lodsb
    test al, al
    jz .done
    mov ah, 0x0E
    int 0x10
    jmp print
.done:
    ret

halt16:
    cli
    hlt
    jmp halt16

boot_drive: db 0
msg_disk:   db "disk read failed", 0

align 4
dap:
    db 0x10, 0
.count:   dw 0
.offset:  dw 0
.segment: dw 0
.lba:     dd 0, 0

times 0x1B4-($-$$) db 0
kernel_sectors: dd 0                ; patched by tools/mkimage
times 510-($-$$) db 0
dw 0xAA55

; ---------------------------------------------------------------- stage 2
stage2:
    mov si, msg_load
    call print

    ; Load the kernel in 64 sector (32 KiB) chunks to LOAD_SEG:0.
    mov dword [dap.lba], KERNEL_LBA
    mov word [dap.segment], LOAD_SEG
    mov word [dap.offset], 0
    mov ecx, [kernel_sectors]
.next_chunk:
    test ecx, ecx
    jz .loaded
    mov eax, 64
    cmp ecx, eax
    jae .full
    mov eax, ecx
.full:
    mov [dap.count], ax
    push ecx
    push eax
    call read_disk
    pop eax
    pop ecx
    sub ecx, eax
    add [dap.lba], eax
    shl ax, 5                       ; sectors * 512 / 16 = paragraphs
    add [dap.segment], ax
    jmp .next_chunk
.loaded:

    ; BIOS memory map (INT 15h, EAX=E820), 24 byte entries.
    xor ebx, ebx
    mov di, E820_BUF
    xor bp, bp
.e820:
    mov eax, 0xE820
    mov edx, 0x534D4150             ; 'SMAP'
    mov ecx, 24
    mov dword [di + 20], 1
    int 0x15
    jc .e820_done
    cmp eax, 0x534D4150
    jne .e820_done
    inc bp
    add di, 24
    cmp bp, 64
    je .e820_done
    test ebx, ebx
    jnz .e820
.e820_done:
    mov [BOOTINFO], bp

    ; Copy the 8x16 font out of the VGA BIOS (INT 10h, AX=1130h, BH=6).
    push ds
    mov ax, 0x1130
    mov bh, 6
    int 0x10                        ; ES:BP -> font
    push es
    pop ds
    mov si, bp
    xor ax, ax
    mov es, ax
    mov di, FONT_BUF
    mov cx, 4096
    rep movsb
    pop ds

    ; Fast A20 gate.
    in al, 0x92
    or al, 2
    and al, 0xFE
    out 0x92, al

    cli
    lgdt [gdt_desc]
    mov eax, cr0
    or eax, 1
    mov cr0, eax
    jmp 0x08:pmode

[bits 32]
pmode:
    mov ax, 0x10
    mov ds, ax
    mov es, ax
    mov fs, ax
    mov gs, ax
    mov ss, ax
    mov esp, 0x90000

    mov esi, LOAD_SEG * 16          ; copy kernel to 1 MiB
    mov edi, 0x100000
    mov ecx, [kernel_sectors]
    shl ecx, 7                      ; 128 dwords per sector
    rep movsd

    movzx eax, byte [boot_drive]
    mov [BOOTINFO + 4], eax
    mov eax, [kernel_sectors]
    mov [BOOTINFO + 8], eax
    mov dword [BOOTINFO + 12], E820_BUF
    mov dword [BOOTINFO + 16], FONT_BUF
    mov ebx, BOOTINFO
    jmp 0x100000

msg_load: db "Ajanta: loading kernel", 13, 10, 0

align 8
gdt:
    dq 0
    dq 0x00CF9A000000FFFF           ; 0x08 code, base 0, 4 GiB
    dq 0x00CF92000000FFFF           ; 0x10 data
gdt_desc:
    dw gdt_desc - gdt - 1
    dd gdt

times 2048-($-$$) db 0
