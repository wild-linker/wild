//#Config:default
//#CompArgs:-g -fPIE
//#LinkArgs:-no-pie
//#Object:runtime.c
//#Object:test-func.c
//#ExpectSym:test_func line=11
//#ExpectSym:_start line=110
//#ExpectDwarf:test_func address-symbol=test_func

#include "../common/runtime.h"

int test_func(void);

#line 110
void _start(void) {
  runtime_init();

  if (test_func() != 10) {
    exit_syscall(11);
  }

  exit_syscall(42);
}
