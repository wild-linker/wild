//#ReferenceLinkers:lld
//#DiffEnabled:false
//#CompArgs:-fPIC -ffunction-sections -O2 -fno-ipa-icf
//#LinkArgs:-shared --icf=all
//#RunDynSym:check_icf

#include <stdint.h>

__attribute__((noinline)) static uintptr_t fn_addr(void* p) {
  void* volatile v = p;
  return (uintptr_t)v;
}

__attribute__((noinline)) void global_callee(void) {}
__attribute__((noinline, visibility("hidden"))) void hidden_callee(void) {}

__attribute__((noinline)) void caller_global(void) { global_callee(); }
__attribute__((noinline)) void caller_hidden1(void) { hidden_callee(); }
__attribute__((noinline)) void caller_hidden2(void) { hidden_callee(); }

int check_icf(void) {
  if (fn_addr((void*)caller_global) == fn_addr((void*)caller_hidden1)) {
    return 10;
  }
  if (fn_addr((void*)caller_hidden1) != fn_addr((void*)caller_hidden2)) {
    return 11;
  }
  return 42;
}
