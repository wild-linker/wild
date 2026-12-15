//#AbstractConfig:base
//#Arch:x86_64
//#CompArgs:-fno-pie
//#LinkArgs:--strip-all --no-gc-sections --no-relax --build-id=none -static
//#Object:../incremental-eh-frame/provider.S:-DNO_FRAMES
//#Incremental:../incremental-eh-frame/provider.S:-UNO_FRAMES
//#DiffEnabled:false

//#Config:header:base
//#Object:../incremental-eh-frame/terminator.s
//#LinkArgs:--eh-frame-hdr
//#IncrementalExpectError:Incremental .eh_frame_hdr capacity exhausted

//#Config:no-header:base
//#Object:../incremental-eh-frame/terminator.s
//#LinkArgs:--no-eh-frame-hdr

//#Config:absent:base
//#LinkArgs:--eh-frame-hdr
//#IncrementalExpectError:Incremental .eh_frame capacity exhausted

.text
.globl _start
_start:
    mov $42, %edi
    mov $60, %eax
    syscall

.section .note.GNU-stack,"",@progbits
