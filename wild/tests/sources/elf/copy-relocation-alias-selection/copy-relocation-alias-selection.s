//#AbstractConfig:base
//#Arch:x86_64
//#Mode:dynamic
//#SoSingleLinker:ld
//#LinkArgs:-no-pie

//#Config:protected:base
//#RequiresGlibc:true
//#Shared:protected.s
// Have BFD mark the library so glibc rejects a COPY relocation against the protected alias.
//#LinkSoArgs:-z indirect-extern-access

//#Config:tls:base
//#Shared:tls.s
// Give small the same address as the TLS offset of unrelated. Only small is a COPY target.
//#LinkSoArgs:--section-start=.data=0x4000

//#Config:absolute:base
//#Shared:absolute.s
// Likewise, but with the value of an absolute symbol.
//#LinkSoArgs:--section-start=.data=0x4000

//#Config:unreferenced:base
//#Shared:unreferenced.s
// GNU ld and LLD both name `small` in the COPY relocation. Naming the larger alias, which nothing
// references, would stop the program from running with an older library that doesn't have it.

.text
.globl _start
_start:
  mov small, %edi
  mov $60, %eax
  syscall

.section .note.GNU-stack,"",@progbits
