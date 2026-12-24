//#AbstractConfig:base
//#Arch:i386
//#Compiler:clang
//#Mode:dynamic

//#Config:got32:base
//#LinkArgs:-pie
//#ExpectError:R_386_GOT32

//#Config:got32x:base
//#LinkArgs:-pie
//#CompArgs:-Wa,-defsym,GOT32X=1
//#ExpectError:R_386_GOT32X

//#Config:tls-ie:base
// LLD emits a text relocation even with -z text.
//#ReferenceLinkers:bfd
//#LinkArgs:-shared -z text
//#CompArgs:-Wa,-defsym,TLS_IE=1
//#ExpectError:R_386_TLS_IE|read-only segment has dynamic relocations

.text
.globl _start
_start:
.ifdef TLS_IE
    movl target@indntpoff, %ecx
    .section .tdata,"awT",@progbits
.else
    .byte 0x8b, 0x0d  // movl disp32, %ecx
.ifdef GOT32X
    .reloc ., R_386_GOT32X, target
.else
    .reloc ., R_386_GOT32, target
.endif
    .long 0
    .data
.endif
.globl target
target:
    .long 42
