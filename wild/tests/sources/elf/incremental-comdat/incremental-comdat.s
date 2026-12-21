//#AbstractConfig:base
//#Arch:x86_64
//#CompArgs:-fno-PIE
//#LinkArgs:-static --strip-all --no-gc-sections --no-relax --build-id=none
//#Object:winner.S
//#Object:loser.S
//#DiffEnabled:false

//#Config:updates:base
//#Incremental:winner.S:-DVALUE=30 -DMOVE
//#IncrementalExpectExit:62
//#IncrementalBatch:loser
//#Incremental:loser.S:-DVALUE=99 -DADJUST=4
//#IncrementalExpectExit:64
//#IncrementalBatch:both
//#Incremental:winner.S:-DVALUE=40
//#Incremental:loser.S
//#IncrementalExpectExit:82
//#IncrementalBatch:restore
//#Incremental:winner.S
//#IncrementalExpectExit:42

//#Config:unwind:updates
//#CompArgs:-DUNWIND
//#LinkArgs:--eh-frame-hdr

//#Config:symtab:updates
//#LinkArgs:-static --strip-debug --no-gc-sections --no-relax --build-id=none
//#ExpectSym:answer
//#ExpectSym:other

//#Config:remove-winner:base
//#Incremental:winner.S:-DOMIT
//#IncrementalExpectError:COMDAT signatures cannot be removed

//#Config:remove-loser:base
//#Incremental:loser.S:-DOMIT
//#IncrementalExpectError:COMDAT signatures cannot be removed

//#Config:add-group:base
//#Incremental:winner.S:-DADD
//#IncrementalExpectError:COMDAT signature `extra` was added or duplicated

.text
.globl _start
_start:
    call answer
    mov %eax, %ebx
    call other
    add %ebx, %eax
    mov %eax, %edi
    mov $60, %eax
    syscall
.section .note.GNU-stack,"",@progbits
