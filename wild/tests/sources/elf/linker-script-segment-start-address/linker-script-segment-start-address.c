//#AbstractConfig:base
//#Mode:static
//#CompArgs:-fno-pie
//#LinkArgs:-no-pie
//#Object:runtime.c
//#ReferenceLinkers:bfd,lld
//#DiffEnabled:false
//#SkipArch:riscv64,riscv32

//#AbstractConfig:common:base
//#ExpectSym:text_start address=0x404100

//#Config:default:common
//#LinkerScript:linker-script-segment-start-address.ld

// An empty section comes first in the segment, so it's that section, not the one with the explicit
// address, that determines where the segment starts.
//#Config:empty-first:common
//#LinkerScript:empty-first.ld
//#ExpectSym:empty_start address=0x4000b0

// A section that has no content, and so isn't emitted, comes first. The segment starts at the
// section with the explicit address.
//#Config:unused-first:common
//#LinkerScript:unused-first.ld
//#NoSection:.init

// The section's address is far above the location counter. The segment starts on the page after
// the headers in the file, rather than leaving a hole the size of the gap.
//#Config:far-above:base
//#LinkerScript:far-above.ld
//#ExpectSym:text_start address=0x1000100
//#MaxFileSize:1048576

// The linker script moves the location counter and then gives the first section of a load segment
// a different, explicit address. The segment's file offset needs to be congruent, modulo the page
// size, to the address that the section actually ends up at, otherwise the binary can't be loaded.

#include "../common/runtime.h"

int exit_code = 42;

void _start() {
  runtime_init();
  exit_syscall(exit_code);
}
