//#Object:runtime.c
//#ReferenceLinkers:lld
//#DiffEnabled:false
//#CompArgs:-fPIE -ffunction-sections -O2 -fno-ipa-icf
//#LinkArgs:-no-pie --icf=all --icf=none

#include <stdint.h>

#include "../common/runtime.h"

__attribute__((noinline)) static uintptr_t fn_addr(void* p) {
  void* volatile v = p;
  return (uintptr_t)v;
}

__attribute__((noinline)) int f1(int x) { return x + 3; }
__attribute__((noinline)) int f2(int x) { return x + 3; }

void _start(void) {
  runtime_init();

  if (fn_addr((void*)f1) == fn_addr((void*)f2)) {
    exit_syscall(10);
  }
  if (f1(1) + f2(2) != 9) {
    exit_syscall(11);
  }

  exit_syscall(42);
}
