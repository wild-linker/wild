// Checks that a relocatable object keeps its COMMON symbols as COMMON, like GNU ld and lld do.

//#AbstractConfig:base
//#CompArgs:-fPIE

//#Config:run:base
//#Object:runtime.c
//#Relocatable:tentative.c:-fcommon,large.s,strict.s
//#LinkArgs:-no-pie

//#AbstractConfig:partial:base
//#Object:tentative.c:-fcommon
//#Object:large.s
//#Object:strict.s
//#Object:tls.c
//#RunEnabled:false
//#DiffEnabled:false
// `arr` gets its size from its largest declaration and its alignment from its strictest one.
//#ExpectSym:arr is_common=true,size=160,alignment=64
//#ExpectSym:counter is_common=true,size=4,alignment=4
//#ExpectSym:tls_common is_common=true,type=tls,size=4,alignment=4
//#ExpectSym:overridden is_common=false

//#Config:keep-all:partial
//#LinkArgs:-r
//#ExpectSym:unreferenced is_common=true

// -x flags the symbols that relocations refer to, which used to give `counter` an address.
//#Config:discard-all:partial
//#LinkArgs:-r -x
//#ExpectSym:unreferenced is_common=true

// GNU ld doesn't always drop an unreferenced COMMON symbol when garbage collecting.
//#Config:gc:partial
//#ReferenceLinkers:lld
//#LinkArgs:-r --gc-sections -u _start -u use_tls
//#NoSym:unreferenced

#include <stdint.h>

#include "../common/runtime.h"

extern char arr[];

int use_commons(void);

// tentative.c declares this as COMMON.
int overridden = 9;

void _start(void) {
  runtime_init();

  if ((uintptr_t)arr % 64 != 0) {
    exit_syscall(1);
  }
  if (use_commons() != 22) {
    exit_syscall(2);
  }
  exit_syscall(42);
}
