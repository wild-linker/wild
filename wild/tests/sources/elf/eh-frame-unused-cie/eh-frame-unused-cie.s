// Checks that CIEs that aren't referenced by any FDE that we keep are left out of the output, and
// that we don't load the sections that only such CIEs reference, e.g. their personality routine.
//#AbstractConfig:base
//#Arch:x86_64
//#ReferenceLinkers:bfd
//#LinkArgs:-no-pie --eh-frame-hdr

//#Config:gc:base
//#LinkArgs:--gc-sections
//#NoSym:dead
//#NoSym:dead_personality
//#ExpectSym:live_personality

//#Config:gc-size:gc
// Two CIEs (24 and 28 bytes), two FDEs (20 bytes each) and the terminator (4 bytes). BFD doesn't
// write the terminator, so we only check our own output.
//#ReferenceLinkers:
//#ExpectSection:.eh_frame size=96

//#Config:gc-emit-relocs:gc
//#LinkArgs:--emit-relocs
//#DiffEnabled:false

//#Config:gc-crel:gc
//#Compiler:clang
//#CompArgs:-Wa,--crel,--allow-experimental-crel
//#RequiresCompilerFlags:-Wa,--crel,--allow-experimental-crel
//#ReferenceLinkers:

//#Config:no-gc:base
//#LinkArgs:--no-gc-sections
//#ExpectSym:dead
//#ExpectSym:dead_personality
//#ExpectSym:live_personality

// The only FDE that uses this function's CIE is for a dead section.
.section .text.dead,"ax",@progbits
dead:
    .cfi_startproc
    .cfi_personality 0x3, dead_personality
    ret
    .cfi_endproc

// Shares the CIE without a personality with `_start`. The CIE needs to be kept even though this
// FDE isn't.
.section .text.dead_no_personality,"ax",@progbits
dead_no_personality:
    .cfi_startproc
    ret
    .cfi_endproc

.section .text.dead_personality,"ax",@progbits
dead_personality:
    ret

.section .text.live_personality,"ax",@progbits
live_personality:
    ret

.section .text.live_with_personality,"ax",@progbits
live_with_personality:
    .cfi_startproc
    .cfi_personality 0x3, live_personality
    ret
    .cfi_endproc

.section .text._start,"ax",@progbits
.globl _start
_start:
    .cfi_startproc
    call live_with_personality
    mov $60, %eax
    mov $42, %edi
    syscall
    .cfi_endproc

.section .note.GNU-stack,"",@progbits
