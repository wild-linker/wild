//#AbstractConfig:default
//#CompArgs:-fPIE
//#LinkArgs:-no-pie
//#Object:runtime.c

//#Config:forward:default
//#ReferenceLinkers:lld
//#LinkerScript:forward.ld

//#Config:forward-dot:default
//#ReferenceLinkers:
//#LinkerScript:marker.ld
//#LinkerScript:forward.ld
//#CompArgs:-DFORWARD_DOT

//#Config:script-only:default
//#ReferenceLinkers:
//#LinkerScript:script-only.ld
//#CompArgs:-DSCRIPT_ONLY
//#ExpectSection:.a type=8,size=8
//#ExpectSection:.b type=8,size=8

#include <stdint.h>

#include "../common/runtime.h"

int data = 1;

#ifdef SCRIPT_ONLY
extern char a[], b[];

void _start(void) {
  runtime_init();
  if ((uintptr_t)b < (uintptr_t)(&data + 1) || (uintptr_t)a != (uintptr_t)b + 8) {
    exit_syscall(1);
  }
  exit_syscall(42);
}
#else
__attribute__((section(".data.first"))) int first = 2;
__attribute__((section(".data.second"))) int second = 3;
__attribute__((section(".data.third"))) int third = 4;

void _start(void) {
  runtime_init();
  if ((uintptr_t)&data >= (uintptr_t)&first || (uintptr_t)&first >= (uintptr_t)&third ||
      (uintptr_t)&third >= (uintptr_t)&second) {
    exit_syscall(1);
  }
#ifdef FORWARD_DOT
  extern char marker[], after[];
  if ((uintptr_t)marker != (uintptr_t)(&first + 1) || (uintptr_t)after != (uintptr_t)marker + 8) {
    exit_syscall(2);
  }
#endif
  exit_syscall(42);
}
#endif
