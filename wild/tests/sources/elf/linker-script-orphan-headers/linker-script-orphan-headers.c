//#AbstractConfig:default
//#Arch:x86_64
//#LinkerScript:orphan-headers.ld
//#CompArgs:-fno-pie
//#LinkArgs:-no-pie
//#DiffEnabled:false

//#Config:static:default
//#Object:runtime.c
//#MaxFileSize:4096

//#Config:dynamic:default
//#LinkerDriver:gcc
// With --gc-sections, BFD produces an executable that segfaults at startup.
//#LinkArgs:-Wl,--no-gc-sections
//#CompArgs:-DDYNAMIC
// LLD maps the writable segment over the page containing .text.
//#ReferenceLinkers:bfd

#ifdef DYNAMIC
int main(void) { return 42; }
#else
#include "../common/runtime.h"

static const int value = 42;

void _start(void) {
  runtime_init();
  const volatile int* ptr = &value;
  exit_syscall(*ptr);
}
#endif
