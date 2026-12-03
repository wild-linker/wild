//#Arch:x86_64
//#Object:runtime.c
//#Object:icf-alignment-fns.s
//#ReferenceLinkers:lld
//#DiffIgnore:rel.different-opt.R_X86_64_REX_GOTPCRELX.RexMovIndirectToAbsolute(3).MovIndirectToLea.static-non-pie
//#CompArgs:-fPIE
//#LinkArgs:-no-pie --icf=all

#include <stdint.h>

#include "../common/runtime.h"

void pre_func(void);
void unaligned_fn(void);
void aligned_fn(void);

__attribute__((noinline)) static uintptr_t fn_addr(void* p) {
  void* volatile v = p;
  return (uintptr_t)v;
}

void _start(void) {
  runtime_init();

  pre_func();
  uintptr_t a = fn_addr((void*)unaligned_fn);
  uintptr_t b = fn_addr((void*)aligned_fn);
  if (a != b) {
    exit_syscall(10);
  }
  if ((a & 15) != 0) {
    exit_syscall(11);
  }

  exit_syscall(42);
}
