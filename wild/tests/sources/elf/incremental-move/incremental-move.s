//#AbstractConfig:base
//#Arch:x86_64
//#IncrementalReserve:0:0
//#CompArgs:-fno-PIE
//#LinkArgs:--strip-all --no-gc-sections --build-id=none
//#Object:caller.S
//#Object:provider.S
//#Archive:retained.s
//#DiffEnabled:false

//#AbstractConfig:updates:base
//#LinkArgs:-static
//#Incremental:provider.S:-DPADDING=8 -DNOPS=2
//#IncrementalExpectExit:44

//#IncrementalBatch:size-only
//#Incremental:provider.S:-DPADDING=8 -DNOPS=3
//#IncrementalExpectExit:45

//#IncrementalBatch:caller
//#Incremental:caller.S:-DEXTRA=3
//#IncrementalExpectExit:48

//#IncrementalBatch:latest-caller
//#Incremental:provider.S:-DPADDING=16 -DNOPS=4
//#IncrementalExpectExit:49

//#IncrementalBatch:two-objects
//#Incremental:caller.S:-DSHIFT=8 -DADJUSTMENT=1 -DEXTRA=5
//#Incremental:provider.S:-DPADDING=4 -DNOPS=1
//#IncrementalExpectExit:50

//#IncrementalBatch:reset-provider
//#Incremental:provider.S
//#IncrementalExpectExit:49

//#IncrementalBatch:reset-caller
//#Incremental:caller.S

//#IncrementalBatch:caller-again
//#Incremental:caller.S:-DEXTRA=3
//#IncrementalExpectExit:45

//#IncrementalBatch:reset-caller-again
//#Incremental:caller.S

//#IncrementalBatch:entry
//#Incremental:incremental-move.s:-Wa,--defsym,ENTRY_PADDING=16

//#IncrementalBatch:after-entry
//#Incremental:provider.S:-DPADDING=8 -DNOPS=2
//#IncrementalExpectExit:44

//#IncrementalBatch:reset
//#Incremental:incremental-move.s
//#Incremental:provider.S

//#Config:no-relax:updates
//#LinkArgs:--no-relax
//#WildExtraLinkArgs:--threads=1

//#Config:relaxed:updates

//#Config:crel:updates
//#Compiler:clang
//#CompArgs:-Wa,--crel,--allow-experimental-crel
//#RequiresCompilerFlags:-Wa,--crel,--allow-experimental-crel
//#ReferenceLinkers:lld

//#Config:unsupported-dependent:base
//#LinkArgs:-static
//#Object:unsupported.s
//#IncrementalBatch:rejected-update
//#Incremental:provider.S:-DPADDING=8 -DNOPS=2
//#IncrementalExpectError:Unsupported dependent section

//#Config:exported:base
//#Mode:dynamic
//#LinkArgs:-no-pie --export-dynamic
//#Shared:exports.s
//#IncrementalBatch:rejected-update
//#Incremental:provider.S:-DPADDING=8 -DNOPS=2
//#IncrementalExpectError:unsupported generated references

//#Config:updates-relocation-failure:updates
//#IncrementalBatch:relocation-failure
//#Incremental:provider.S:-DPADDING=24 -DNOPS=6 -DBAD_RELOCATION
//#IncrementalExpectError:outside of bounds

//#Config:symtab:updates
//#LinkArgs:--strip-debug
//#ExpectSym:archived binding=global
//#ExpectSym:answer binding=global,type=func
//#ExpectSym:caller binding=global,type=func

.ifndef ENTRY_PADDING
.set ENTRY_PADDING,0
.endif
.section .text.start,"ax",@progbits
.Lstart:
    .space ENTRY_PADDING
.globl _start
.type _start,@function
_start:
    call caller
    mov %eax, %ebx
    call archived
    add %ebx, %eax
    mov $answer@SIZE, %ecx
    add %ecx, %eax
    mov %eax, %edi
    mov $60, %eax
    syscall
.size _start,.-_start
    .space 128-(.-.Lstart)
.section .note.GNU-stack,"",@progbits
