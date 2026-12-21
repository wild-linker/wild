//#Config:default
//#Arch:x86_64
//#IncrementalReserve:0:0
//#Mode:dynamic
//#CompArgs:-fno-PIE
//#CompSoArgs:-fPIC -fcf-protection=none
//#LinkArgs:-no-pie --strip-all --no-gc-sections --no-relax --build-id=none
//#Object:answer.S
//#Object:retained.s
//#Shared:shared.c
//#DiffEnabled:false
//#Incremental:answer.S:-DVARIANT=1

//#IncrementalBatch:dynamic-data-got
//#Incremental:answer.S:-DVARIANT=2

//#IncrementalBatch:dynamic-plt
//#Incremental:answer.S:-DVARIANT=3

//#IncrementalBatch:dynamic-got
//#Incremental:answer.S:-DVARIANT=4

//#IncrementalBatch:canonical-got
//#Incremental:answer.S:-DVARIANT=5

//#IncrementalBatch:canonical-plt
//#Incremental:answer.S:-DVARIANT=6

//#IncrementalBatch:large-address-got
//#Incremental:answer.S:-DVARIANT=7

//#IncrementalBatch:reset
//#Incremental:answer.S

//#IncrementalBatch:reuse-again
//#Incremental:answer.S:-DVARIANT=5

//#Config:relaxed:default
//#LinkArgs:--relax

//#Config:crel-updates:default
//#Compiler:clang
//#RequiresCompilerFlags:-Wa,--crel,--allow-experimental-crel
// BFD does not support CREL inputs.
//#ReferenceLinkers:lld
//#IncrementalBatch:rela-to-crel
//#Incremental:answer.S:-DVARIANT=5 -Wa,--crel,--allow-experimental-crel

//#IncrementalBatch:crel-to-rela
//#Incremental:answer.S:-DVARIANT=1

//#Config:default-new-got:default
//#IncrementalReserve:10:256
//#IncrementalBatch:missing-got
//#Incremental:answer.S:-DFAIL=1
//#IncrementalExpectExit:42

//#Config:default-missing-canonical-address-got:default
//#IncrementalBatch:missing-canonical-address-got
//#Incremental:answer.S:-DFAIL=2
//#IncrementalExpectError:Missing retained allocation .*GOT_FOR_PLT_ENTRY.* for `canonical_without_got`

//#Config:default-runtime-relocation:default
//#IncrementalBatch:runtime-relocation
//#Incremental:answer.S:-DFAIL=3
//#IncrementalExpectError:runtime relocation capacity exhausted

//#Config:default-local-got:default
//#IncrementalBatch:local-got
//#Incremental:answer.S:-DFAIL=4
//#IncrementalExpectError:Missing retained allocation .*GOT

//#Config:default-hidden-dynamic-reference:default
//#IncrementalBatch:hidden-dynamic-reference
//#Incremental:answer.S:-DFAIL=5
//#IncrementalExpectError:Non-interposable references to dynamic symbol `shared_func`

//#Config:symtab:default
//#LinkArgs:--strip-debug
//#ExpectSym:answer binding=global
//#WildExtraLinkArgs:--got-plt-syms

.section .text,"ax",@progbits
.globl _start
_start:
    call answer
    mov %eax, %edi
    mov $60, %eax
    syscall
.section .note.GNU-stack,"",@progbits
