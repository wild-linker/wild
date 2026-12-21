//#Config:default
//#LinkerScript:linker-script-insert-after.ld
//#LinkerScript:linker-script-insert-before.ld
//#Object:runtime.c
//#CompArgs:-fPIE -ffunction-sections -fdata-sections
//#LinkArgs:-no-pie --gc-sections

#include <stdint.h>

#include "../common/runtime.h"

int regular_data = 10;
int regular_bss = 0;

__attribute__((section(".data.before_data"), used)) static uint64_t before_val = 7;

__attribute__((section(".data.hare_init_array"), used)) static uint64_t init_vals[2] = {11, 22};

__attribute__((section(".data.hare_fini_array"), used)) static uint64_t fini_val = 9;

extern const uint64_t __before_data_start[];
extern const uint64_t __before_data_end[];
extern const uint64_t __hare_init_array_start[];
extern const uint64_t __hare_init_array_end[];
extern const uint64_t __hare_fini_array_start[];
extern const uint64_t __hare_fini_array_end[];
extern const uint64_t __hare_test_array_start[];
extern const uint64_t __hare_test_array_end[];

void _start(void) {
  runtime_init();

  if (regular_data != 10 || regular_bss != 0) {
    exit_syscall(1);
  }

  if ((uintptr_t)__before_data_end - (uintptr_t)__before_data_start != sizeof(uint64_t)) {
    exit_syscall(2);
  }
  if (__before_data_start[0] != 7) {
    exit_syscall(3);
  }

  if ((uintptr_t)__hare_init_array_end - (uintptr_t)__hare_init_array_start !=
      2 * sizeof(uint64_t)) {
    exit_syscall(4);
  }
  if (__hare_init_array_start[0] != 11 || __hare_init_array_start[1] != 22) {
    exit_syscall(5);
  }

  if ((uintptr_t)__hare_fini_array_end - (uintptr_t)__hare_fini_array_start != sizeof(uint64_t)) {
    exit_syscall(6);
  }
  if (__hare_fini_array_start[0] != 9) {
    exit_syscall(7);
  }

  if ((uintptr_t)__hare_test_array_start != (uintptr_t)__hare_test_array_end) {
    exit_syscall(8);
  }
  if ((uintptr_t)__hare_test_array_start == 0 ||
      (uintptr_t)__hare_test_array_start < (uintptr_t)__hare_fini_array_end ||
      (uintptr_t)__hare_test_array_end > (uintptr_t)&regular_bss) {
    exit_syscall(9);
  }

  if ((uintptr_t)__before_data_start >= (uintptr_t)&regular_data) {
    exit_syscall(10);
  }
  if ((uintptr_t)&regular_data >= (uintptr_t)__hare_init_array_start) {
    exit_syscall(11);
  }
  if ((uintptr_t)__hare_init_array_start >= (uintptr_t)__hare_fini_array_start) {
    exit_syscall(12);
  }

  exit_syscall(42);
}
