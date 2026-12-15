// Checks that we write a single copy of identical CIEs from different objects, like GNU ld and lld
// do. CIEs are identical if they have the same bytes and relocations that refer to the same
// symbols. FDEs from all objects then point at that copy.
//#AbstractConfig:base
//#Arch:x86_64
//#Object:second.s
//#Object:third.s
//#ReferenceLinkers:bfd

//#Config:no-pie:base
//#LinkArgs:-no-pie --eh-frame-hdr --gc-sections

//#Config:pie:base
//#LinkArgs:-pie --no-dynamic-linker --eh-frame-hdr --gc-sections
// BFD creates a .got here, even though nothing uses it.
//#DiffIgnore:section.got

//#Config:no-gc:base
//#LinkArgs:-no-pie --eh-frame-hdr --no-gc-sections

//#Config:one-group:no-pie
//#WildExtraLinkArgs:--no-threads

//#Config:two-files-per-group:one-group
//#Env:WILD_FILES_PER_GROUP=2

//#Config:size:no-pie
// Four CIEs: no personality (24 bytes), `DW.ref.pers` (28 bytes) and one for each of the two
// `local_pers` (28 bytes each). Six FDEs (20 bytes without a personality, 24 with one), plus the
// terminator (4 bytes). Without deduplication, there'd be two more CIEs of 24 and 28 bytes. BFD
// doesn't write the terminator, so we only check our own output.
//#ReferenceLinkers:
//#ExpectSection:.eh_frame size=240

//#Config:emit-relocs:no-pie
//#LinkArgs:--emit-relocs
//#DiffEnabled:false

//#Config:crel:no-pie
//#Compiler:clang
//#CompArgs:-Wa,--crel,--allow-experimental-crel
//#RequiresCompilerFlags:-Wa,--crel,--allow-experimental-crel
//#ReferenceLinkers:

// The CIE that this FDE uses is the first copy of its kind in the output, but the FDE is dead, so
// we don't keep the CIE. The copy in second.s is the one that we write.
.section .text.dead_with_personality,"ax",@progbits
dead_with_personality:
    .cfi_startproc
    .cfi_personality 0x9b, DW.ref.pers
    ret
    .cfi_endproc

.section .text.pers,"ax",@progbits
.globl pers
.type pers, @function
pers:
    ret

// This is how compilers refer to a personality routine such as __gxx_personality_v0. Each object
// has its own copy of `DW.ref.pers`, in a COMDAT group, so all CIEs that use it end up referring
// to the same symbol.
.hidden DW.ref.pers
.weak DW.ref.pers
.section .data.rel.local.DW.ref.pers,"awG",@progbits,DW.ref.pers,comdat
.align 8
.type DW.ref.pers, @object
.size DW.ref.pers, 8
DW.ref.pers:
    .quad pers

// Uses the CIE without a personality. Objects that come later in the output use this copy.
.section .text._start,"ax",@progbits
.globl _start
_start:
    .cfi_startproc
    call second_no_personality
    call second_with_personality
    call second_with_local_personality
    call third_with_personality
    call third_with_local_personality
    mov $60, %eax
    mov $42, %edi
    syscall
    .cfi_endproc

.section .note.GNU-stack,"",@progbits
