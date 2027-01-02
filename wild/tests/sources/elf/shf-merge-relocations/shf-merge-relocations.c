//#Object:runtime.c
//#Object:table.s
//#CompArgs:-fPIE
//#LinkArgs:-no-pie

#include "../common/runtime.h"

extern const int* const merge_table[2];
extern const int val_a;
extern const int val_b;

void _start(void) {
  runtime_init();

  if (merge_table[0] != &val_a) {
    exit_syscall(1);
  }
  if (merge_table[1] != &val_b) {
    exit_syscall(2);
  }
  exit_syscall(*merge_table[0] + *merge_table[1]);
}
