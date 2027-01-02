//#Object:runtime.c
//#Relocatable:partial-link-start-stop-1.c,partial-link-start-stop-2.c
//#CompArgs:-fPIE
//#LinkArgs:-no-pie

#include "../common/runtime.h"

extern const int obj1;
extern const int obj2;

const int* start_address(void);
const int* stop_address(void);
const int* start_address_2(void);
const int* stop_address_2(void);

void _start(void) {
  runtime_init();

  if (start_address() != &obj1) {
    exit_syscall(1);
  }
  if (stop_address() != &obj2 + 1) {
    exit_syscall(2);
  }
  if (start_address_2() != start_address() || stop_address_2() != stop_address()) {
    exit_syscall(3);
  }
  if (*start_address() != 42) {
    exit_syscall(4);
  }
  exit_syscall(42);
}
