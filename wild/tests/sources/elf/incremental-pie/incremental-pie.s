//#AbstractConfig:base
//#Arch:x86_64
//#Mode:dynamic
//#CompArgs:-fPIE
//#CompSoArgs:-fPIC
//#LinkArgs:-pie --strip-all --no-gc-sections --no-relax --build-id=none
//#Object:provider.S
//#Shared:shared.c
//#DiffEnabled:false

//#Config:updates:base
//#Incremental:provider.S
//#IncrementalBatch:move
//#Incremental:provider.S:-DMOVE -DVALUE=43
//#IncrementalExpectExit:43
//#IncrementalBatch:new-got
//#Incremental:provider.S:-DNEW_GOT -DVALUE=44
//#IncrementalExpectExit:44
//#IncrementalBatch:move-got
//#Incremental:provider.S:-DNEW_GOT -DMOVE -DVALUE=45
//#IncrementalExpectExit:45
//#IncrementalBatch:remove-relocation
//#Incremental:provider.S:-DDIRECT -DVALUE=46
//#IncrementalExpectExit:46
//#IncrementalBatch:add-relocation
//#Incremental:provider.S:-DEXTRA
//#IncrementalBatch:restore
//#Incremental:provider.S

//#Config:add-remove:base
//#Incremental:provider.S:-DNEW_GOT -DADDED -DVALUE=43
//#IncrementalExpectExit:43
//#IncrementalBatch:remove
//#Incremental:provider.S
//#IncrementalBatch:readd
//#Incremental:provider.S:-DNEW_GOT -DADDED -DVALUE=44
//#IncrementalExpectExit:44

//#Config:symtab:updates
//#LinkArgs:--strip-debug

//#Config:relaxed:updates
//#LinkArgs:--relax

.text
.globl _start
_start:
    call answer
    mov pointer(%rip), %rcx
    cmp (%rcx), %eax
    jne .Lbad
    mov value@GOTPCREL(%rip), %rcx
    cmp (%rcx), %eax
    jne .Lbad
    mov %eax, %edi
    jmp .Lexit
.Lbad:
    mov $1, %edi
.Lexit:
    mov $60, %eax
    syscall
.data
.p2align 3
pointer:
    .quad value
.section .note.GNU-stack,"",@progbits
