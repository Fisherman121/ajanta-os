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
