//#AbstractConfig:default
//#ReferenceLinkers:bfd,lld
//#Object:runtime.c
//#CompArgs:-fPIE
//#LinkArgs:-no-pie

//#Config:defined:default
//#Archive:weak.c
//#Object:strong.c
//#Object:caller.c
//#CompArgs:-DEXPECT_FOO=2 -DEXPECT_ARCHIVE=0

//#Config:fallback:default
//#Object:caller.c
//#Archive:weak.c
//#Archive:strong.c
//#CompArgs:-DEXPECT_FOO=1 -DEXPECT_ARCHIVE=1

//#Config:weak-alt:default
//#Object:caller.c
//#Archive:weak.c
//#Object:weak-alt.c
//#CompArgs:-DEXPECT_FOO=1 -DEXPECT_ARCHIVE=1

//#Config:discarded-comdat:default
//#Arch:x86_64
//#Object:caller.c
//#Archive:weak.c
//#Object:comdat-win.s
//#Object:comdat-lose.s
//#CompArgs:-DEXPECT_FOO=1 -DEXPECT_ARCHIVE=1

#include "../common/runtime.h"

int call_foo(void);

__attribute__((weak)) int is_archive_loaded(void) { return 0; }

void _start(void) {
  runtime_init();

  if (call_foo() != EXPECT_FOO) {
    exit_syscall(101);
  }
  if (is_archive_loaded() != EXPECT_ARCHIVE) {
    exit_syscall(102);
  }
  exit_syscall(42);
}
