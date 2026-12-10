#ifndef EXTRA
#define EXTRA 0
#endif
#ifndef DUPLICATE
#define DUPLICATE 0
#endif
#ifndef COMDAT
#define COMDAT 0
#endif
#ifndef RETAINED_FRAMES
#define RETAINED_FRAMES 1
#endif

.text
.space EXTRA * 4, 0x90
.globl expected_frames
.type expected_frames,@function
expected_frames:
#ifndef NO_FRAMES
.cfi_startproc
#endif
#ifdef NO_FRAMES
    mov $RETAINED_FRAMES, %eax
#else
    mov $(1 + RETAINED_FRAMES + EXTRA + COMDAT + DUPLICATE), %eax
#endif
    ret
#ifndef NO_FRAMES
#ifdef PAD
.cfi_escape 0, 0, 0, 0, 0, 0, 0, 0
#endif
#ifdef PAD_LARGE
.rept 128
.cfi_escape 0
.endr
#endif
.cfi_endproc
#endif
.size expected_frames, .-expected_frames

#if EXTRA >= 1
.type helper,@function
helper:
.cfi_startproc
    ret
.cfi_endproc
.size helper, .-helper
#endif

#if EXTRA >= 2
.type another_helper,@function
another_helper:
.cfi_startproc
    ret
.cfi_endproc
.size another_helper, .-another_helper
#endif

.p2align 5
.section .note.GNU-stack,"",@progbits
