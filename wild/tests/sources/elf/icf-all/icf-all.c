//#Object:runtime.c
//#Object:icf-all-2.c
//#Object:icf-all-strings.s
// LLD does not fold cross-object sections with R_RISCV_RELAX or R_LARCH_RELAX.
//#ReferenceLinkers:
//#DiffEnabled:false
//#CompArgs:-fPIE -ffunction-sections -fdata-sections -O2 -fno-ipa-icf
//#LinkArgs:-no-pie --icf=all

#include <stdint.h>

#include "../common/runtime.h"

__attribute__((noinline)) static uintptr_t fn_addr(void* p) {
  void* volatile v = p;
  return (uintptr_t)v;
}

__attribute__((noinline)) int leaf1(int x) { return x + 7; }
__attribute__((noinline)) int leaf2(int x) { return x + 7; }
__attribute__((noinline)) int leaf3(int x) { return x + 9; }

__attribute__((noinline)) int rec_a1(int n);
__attribute__((noinline)) int rec_b1(int n);
__attribute__((noinline)) int rec_a2(int n);
__attribute__((noinline)) int rec_b2(int n);

__attribute__((noinline)) int rec_a1(int n) { return n <= 0 ? 1 : rec_b1(n - 1) + 1; }
__attribute__((noinline)) int rec_b1(int n) { return n <= 0 ? 2 : rec_a1(n - 1) + 2; }
__attribute__((noinline)) int rec_a2(int n) { return n <= 0 ? 1 : rec_b2(n - 1) + 1; }
__attribute__((noinline)) int rec_b2(int n) { return n <= 0 ? 2 : rec_a2(n - 1) + 2; }

extern __attribute__((visibility("hidden"))) const char icf_str_shared_1[];

__attribute__((noinline)) const char* str_from_file1(void) { return icf_str_shared_1; }
const char* str_from_file2(void);
const char* str_other_file2(void);

void _start(void) {
  runtime_init();

  if (fn_addr((void*)leaf1) != fn_addr((void*)leaf2)) {
    exit_syscall(10);
  }
  if (fn_addr((void*)leaf1) == fn_addr((void*)leaf3)) {
    exit_syscall(11);
  }
  if (fn_addr((void*)rec_a1) != fn_addr((void*)rec_a2)) {
    exit_syscall(12);
  }
  if (fn_addr((void*)rec_b1) != fn_addr((void*)rec_b2)) {
    exit_syscall(13);
  }
  if (fn_addr((void*)rec_a1) == fn_addr((void*)rec_b1)) {
    exit_syscall(14);
  }
  if (rec_a1(4) != 7 || rec_a2(4) != 7) {
    exit_syscall(15);
  }
  if (fn_addr((void*)str_from_file1) != fn_addr((void*)str_from_file2)) {
    exit_syscall(16);
  }
  if (fn_addr((void*)str_from_file1) == fn_addr((void*)str_other_file2)) {
    exit_syscall(17);
  }

  exit_syscall(42);
}
