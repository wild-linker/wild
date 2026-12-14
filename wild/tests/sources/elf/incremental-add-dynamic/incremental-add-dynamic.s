//#AbstractConfig:base
//#Arch:x86_64
//#Mode:dynamic
//#CompArgs:-fno-PIE
//#CompSoArgs:-fPIC
//#LinkArgs:-no-pie --strip-all --no-gc-sections --build-id=none
//#Object:../incremental-add/caller.S
//#Object:../incremental-add/provider.S
//#Shared:shared.s
//#DiffEnabled:false

//#Config:default:base
//#Incremental:../incremental-add/caller.S:-DADDED
//#Incremental:../incremental-add/provider.S:-DADDED
//#IncrementalExpectExit:48

//#Config:export-all:base
//#LinkArgs:--export-dynamic
//#Incremental:../incremental-add/provider.S:-DADDED
//#IncrementalExpectError:New global `helper` requires a dynamic export

//#Config:export-matching:base
//#LinkArgs:--export-dynamic-symbol=helper
//#Incremental:../incremental-add/provider.S:-DADDED
//#IncrementalExpectError:New global `helper` requires a dynamic export

//#Config:export-nonmatching:default
//#LinkArgs:--export-dynamic-symbol=unrelated

//#Config:shared-conflict:base
//#Incremental:../incremental-add/provider.S:-DADDED -Dhelper=shared
//#IncrementalExpectError:New global `shared` conflicts with a retained symbol

//#Config:init:base
//#LinkArgs:-init helper
//#Incremental:../incremental-add/provider.S:-DADDED
//#IncrementalExpectError:New global `helper` is used by the entry point, -init or -fini

//#Config:fini:base
//#LinkArgs:-fini helper
//#Incremental:../incremental-add/provider.S:-DADDED
//#IncrementalExpectError:New global `helper` is used by the entry point, -init or -fini

//#Config:import-conflict:base
//#Incremental:../incremental-add/provider.S:-DADDED -Dhelper=imported
//#IncrementalExpectError:New global `imported` conflicts with a retained undefined reference

//#Config:hidden:base
//#LinkArgs:--export-dynamic
//#Incremental:../incremental-add/provider.S:-DADDED -DHIDDEN

.section .text,"ax",@progbits
.globl _start
_start:
    call caller
    mov %eax, %edi
    mov $60, %eax
    syscall
.section .note.GNU-stack,"",@progbits
