// Compilers emit a hidden undefined reference to __dso_handle for global objects with destructors.
// When producing a relocatable object, we must keep that reference undefined so that the final link
// can resolve it. Otherwise the relocation would be left pointing at an absolute address.
//#Object:runtime.c
//#Relocatable:partial-link-dso-handle-1.c
//#ReferenceLinkers:bfd,lld
//#CompArgs:-fPIE
//#LinkArgs:-no-pie

#include "../common/runtime.h"

__attribute__((visibility("hidden"))) void* __dso_handle = 0;

const void* dso_handle_address(void);

void _start(void) {
  runtime_init();

  if (dso_handle_address() != &__dso_handle) {
    exit_syscall(1);
  }
  exit_syscall(42);
}
