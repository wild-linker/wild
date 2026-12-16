//#AbstractConfig:base
//#Compiler:clang
//#RequiresLlvmLto:true
//#Arch:x86_64
//#ReferenceLinkers:lld
//#CompArgs:-fno-pic
//#Object:runtime.c
//#LinkArgs:-no-pie

//#Config:full:base
//#Relocatable:address.c:-flto

//#Config:thin:base
//#Relocatable:address.c:-flto=thin

#include "../common/runtime.h"

int target = 21;
int get2(void);

void _start(void) {
  if (get2() != (int)(unsigned long)&target + target) {
    exit_syscall(1);
  }

  exit_syscall(42);
}
