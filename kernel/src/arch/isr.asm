; Interrupt entry stubs and the task context switch.
;
; Every stub pushes the same frame (error code, vector number, registers)
; so one Rust function, isr_dispatch, can handle all of them. The layout
; must match `Frame` in src/arch/idt.rs.

[bits 32]
section .text
extern isr_dispatch

%macro ISR_NOERR 1
isr%1:
    push dword 0
    push dword %1
    jmp isr_common
%endmacro

%macro ISR_ERR 1
isr%1:
    push dword %1                   ; the CPU already pushed an error code
    jmp isr_common
%endmacro

%assign i 0
%rep 48
%if i == 8 || i == 10 || i == 11 || i == 12 || i == 13 || i == 14 || i == 17 || i == 21
    ISR_ERR i
%else
    ISR_NOERR i
%endif
%assign i i+1
%endrep
ISR_NOERR 128

isr_common:
    pushad
    push ds
    push es
    push fs
    push gs
    mov ax, 0x10
    mov ds, ax
    mov es, ax
    mov fs, ax
    mov gs, ax
    cld
    push esp                        ; &mut Frame
    call isr_dispatch
    add esp, 4
isr_return:
    pop gs
    pop fs
    pop es
    pop ds
    popad
    add esp, 8                      ; vector number and error code
    iretd

; void switch_context(u32 *save_esp, u32 next_esp)
;
; Saves the callee-saved registers, EFLAGS and the x87 FPU state of the
; current task on its own stack, stores the stack pointer, then loads the
; next task's stack and returns into it. A new task's stack is prepared by
; the scheduler so that this `ret` lands in task_start.
;
; The kernel never uses floating point, but user programs do, and a
; switch can happen in the middle of their arithmetic. fnsave writes the
; 108-byte FPU image and resets the FPU; frstor loads the next one.
global switch_context
switch_context:
    mov eax, [esp + 4]
    mov edx, [esp + 8]
    push ebp
    push ebx
    push esi
    push edi
    pushfd
    sub esp, 108
    fnsave [esp]
    mov [eax], esp
    mov esp, edx
    frstor [esp]
    add esp, 108
    popfd
    pop edi
    pop esi
    pop ebx
    pop ebp
    ret

; void resume_user(const Frame *frame)
;
; Returns to ring 3 with every register taken from a saved interrupt
; frame, followed by the user ESP and SS. A forked child starts this way,
; from a copy of its parent's system call frame.
global resume_user
resume_user:
    mov esp, [esp + 4]
    jmp isr_return

section .rodata
global isr_table
isr_table:
%assign i 0
%rep 48
    dd isr %+ i
%assign i i+1
%endrep
    dd isr128

section .text
; void enter_user(u32 entry, u32 user_esp)
;
; Drops to ring 3 by building the frame an interrupt from user mode would
; have left (SS, ESP, EFLAGS, CS, EIP) and executing iret.
global enter_user
enter_user:
    mov ecx, [esp + 4]              ; entry point
    mov edx, [esp + 8]              ; user stack
    mov ax, 0x23                    ; user data selector, RPL 3
    mov ds, ax
    mov es, ax
    mov fs, ax
    mov gs, ax
    push 0x23                       ; SS
    push edx                        ; ESP
    push 0x202                      ; EFLAGS: interrupts on
    push 0x1B                       ; CS: user code, RPL 3
    push ecx                        ; EIP
    iretd
