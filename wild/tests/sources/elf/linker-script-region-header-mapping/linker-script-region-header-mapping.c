//#Arch:x86_64
//#Object:runtime.c
//#CompArgs:-fno-pie -fno-asynchronous-unwind-tables -fno-unwind-tables
//#LinkArgs:-no-pie -e _start
//#LinkerScript:memory.ld
//#MaxFileSize:3000

#include "../common/runtime.h"

extern const unsigned char __ehdr_start[] __attribute__((weak));

void _start(void) {
  runtime_init();

  // Unmapped headers may leave this symbol undefined or defined at zero.
  if (__ehdr_start != 0 && (__ehdr_start[0] != 0x7f || __ehdr_start[1] != 'E' ||
                            __ehdr_start[2] != 'L' || __ehdr_start[3] != 'F')) {
    exit_syscall(1);
  }

  exit_syscall(42);
}
