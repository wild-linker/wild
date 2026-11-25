//#AbstractConfig:base
//#Arch:x86_64
//#Mode:dynamic
//#CompArgs:-fno-PIE
//#CompSoArgs:-fPIC
//#LinkArgs:-no-pie --strip-all --no-gc-sections --build-id=none
//#Object:../incremental-remove/caller.S
//#Object:../incremental-remove/provider.S
//#Shared:shared.S
//#DiffEnabled:false

//#Config:default:base
//#Incremental:../incremental-remove/caller.S:-DCALL=0
//#Incremental:../incremental-remove/provider.S:-DREMOVE

//#IncrementalBatch:readd
//#Incremental:../incremental-remove/caller.S
//#Incremental:../incremental-remove/provider.S:-DVALUE=25
//#IncrementalExpectExit:43

//#Config:exported:base
//#LinkArgs:--export-dynamic-symbol=helper
//#Incremental:../incremental-remove/provider.S:-DREMOVE
//#Incremental:../incremental-remove/caller.S:-DCALL=0
//#IncrementalExpectError:Cannot change `helper`: symbol has unsupported generated references

//#Config:init:base
//#LinkArgs:-init helper
//#Incremental:../incremental-remove/provider.S:-DREMOVE
//#Incremental:../incremental-remove/caller.S:-DCALL=0
//#IncrementalExpectError:Cannot change `helper`: symbol is used by -init or -fini

//#Config:fini:base
//#LinkArgs:-fini helper
//#Incremental:../incremental-remove/provider.S:-DREMOVE
//#Incremental:../incremental-remove/caller.S:-DCALL=0
//#IncrementalExpectError:Cannot change `helper`: symbol is used by -init or -fini

//#Config:shared-reference:base
//#CompSoArgs:-DREFERENCE
//#Incremental:../incremental-remove/provider.S:-DREMOVE
//#Incremental:../incremental-remove/caller.S:-DCALL=0
//#IncrementalExpectError:Cannot change `helper`: symbol has unsupported generated references

.section .text,"ax",@progbits
.globl _start
_start:
    call caller
    mov %eax, %edi
    mov $60, %eax
    syscall
.section .note.GNU-stack,"",@progbits
