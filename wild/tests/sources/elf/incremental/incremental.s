//#AbstractConfig:base
//#Arch:x86_64
//#IncrementalReserve:0:0
//#CompArgs:-fno-PIE
//#LinkArgs:-static --strip-all --no-gc-sections --no-relax --build-id=none
//#Object:replacement.S
//#Object:other.S
//#Archive:archive.s
// Retained archive selection and fixed capacities can differ from a fresh link.
//#DiffEnabled:false
//#Incremental:replacement.S
//#Incremental:other.S

//#IncrementalBatch:private-symbols
//#Incremental:replacement.S:-DVARIANT=1
//#IncrementalExpectExit:72

//#IncrementalBatch:moved-global
//#Incremental:replacement.S:-DFAIL=1

//#IncrementalBatch:restore-private-symbols
//#Incremental:replacement.S:-DVARIANT=1
//#IncrementalExpectExit:72

//#IncrementalBatch:debug-section
//#Incremental:replacement.S:-DVARIANT=1 -DFAIL=6
//#IncrementalExpectExit:72

//#IncrementalBatch:other-object
//#Incremental:other.S:-DADJUSTMENT=3
//#IncrementalExpectExit:75

//#IncrementalBatch:two-objects
//#Incremental:replacement.S:-DVARIANT=2
//#Incremental:other.S:-DADJUSTMENT=4
//#IncrementalExpectExit:26

//#IncrementalBatch:reset-flags
//#Incremental:replacement.S
//#Incremental:other.S

//#IncrementalBatch:second-variant
//#Incremental:replacement.S:-DVARIANT=2
//#IncrementalExpectExit:22

//#Config:default:base

//#Config:crel:base
//#Compiler:clang
//#CompArgs:-Wa,--crel,--allow-experimental-crel
//#RequiresCompilerFlags:-Wa,--crel,--allow-experimental-crel
// BFD does not support CREL inputs.
//#ReferenceLinkers:lld

//#Config:base-section-growth:base
//#IncrementalBatch:section-growth
//#Incremental:replacement.S:-DFAIL=2
//#IncrementalExpectError:No compatible free range
//#IncrementalExpectError:incremental_data

//#Config:base-new-got-entry:base
//#IncrementalBatch:new-got-entry
//#Incremental:replacement.S:-DFAIL=3
//#IncrementalExpectError:Missing retained allocation

//#Config:base-new-undefined:base
//#IncrementalBatch:new-undefined
//#Incremental:replacement.S:-DFAIL=4
//#IncrementalExpectError:No retained resolution

//#Config:base-new-global:base
//#IncrementalBatch:new-global
//#Incremental:replacement.S:-DFAIL=5

//#Config:base-rejected-batch:base
//#IncrementalBatch:rejected-batch
//#Incremental:replacement.S:-DVARIANT=2
//#Incremental:other.S:-DADJUSTMENT=3 -DGROW
//#IncrementalExpectError:No compatible free range

//#Config:base-relocation-overflow:base
//#IncrementalBatch:relocation-overflow
//#Incremental:replacement.S:-DFAIL=7
//#IncrementalExpectError:outside of bounds

.section .text,"ax",@progbits
.globl _start
_start:
    call answer
    add adjustment(%rip), %eax
    mov %eax, %edi
    mov $60, %eax
    syscall
.section .note.GNU-stack,"",@progbits
