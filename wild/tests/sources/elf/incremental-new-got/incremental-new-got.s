//#AbstractConfig:base
//#Arch:x86_64
//#CompArgs:-fno-PIE
//#LinkArgs:-static --strip-all --no-gc-sections --no-relax --build-id=none
//#Object:provider.S
//#DiffEnabled:false
//#IncrementalReserve:0:8

//#Config:updates:base
//#Incremental:provider.S:-DGOT -DVALUE=43
//#IncrementalExpectExit:43
//#IncrementalBatch:move
//#Incremental:provider.S:-DGOT -DVALUE=44 -DMOVE
//#IncrementalExpectExit:44
//#IncrementalBatch:direct
//#Incremental:provider.S
//#IncrementalBatch:reuse
//#Incremental:provider.S:-DGOT -DVALUE=45
//#IncrementalExpectExit:45

//#Config:add-remove:base
//#Incremental:provider.S:-DGOT -DADDED -DVALUE=43
//#IncrementalExpectExit:43
//#IncrementalBatch:remove
//#Incremental:provider.S
//#IncrementalBatch:readd
//#Incremental:provider.S:-DGOT -DADDED -DVALUE=44
//#IncrementalExpectExit:44

//#Config:symtab:updates
//#LinkArgs:--strip-debug

//#Config:exhausted:base
//#IncrementalReserve:0:0
//#Incremental:provider.S:-DGOT
//#IncrementalExpectError:GOT capacity exhausted

.text
.globl _start
_start:
    mov seed@GOTPCREL(%rip), %rax
    call answer
    mov %eax, %edi
    mov $60, %eax
    syscall
.data
.globl seed
seed:
    .long 0
.section .note.GNU-stack,"",@progbits
