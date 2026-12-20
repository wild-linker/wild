//#Mode:static
//#CompArgs:-fcommon -fno-pie
//#LinkArgs:-no-pie
//#Object:runtime.c
//#ReferenceLinkers:bfd,lld
// We don't allocate COMMON symbols that are only referenced by no-op relocations, whereas other
// linkers do.
//#DiffEnabled:false
//#ExpectSym:used_common size=8

// A relocation that needs nothing from its symbol must not affect how much space we reserve for a
// COMMON symbol, whether or not something else also refers to that symbol.

#include "../common/runtime.h"

int used_common[2];
int unused_common[2];

void _start(void) {
  runtime_init();

  // Only referenced by a no-op relocation.
  __asm__(".reloc ., BFD_RELOC_NONE, unused_common\n\tnop");

  // Referenced by two no-op relocations, then for real. Each is on its own instruction so that
  // they come before the relocations for the code below.
  __asm__(".reloc ., BFD_RELOC_NONE, used_common\n\tnop");
  __asm__(".reloc ., BFD_RELOC_NONE, used_common\n\tnop");

  used_common[0] = 42;
  exit_syscall(used_common[0]);
}
