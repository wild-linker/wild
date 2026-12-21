// A weak ref from an LTO object mustn't cause an archive entry to be extracted, so if the
// only def of the symbol is in an archive, the symbol is undef in the output and the
// ref must be null.
//
// We used to tell the linker plugin that such a symbol was resolved. The plugin then assumed that
// its address was non-null and replaced the null check with a direct address test. That reference
// is then satisfied by a PLT entry, so the check always passed and we called through an
// unresolved weak function.

//#AbstractConfig:default
//#RequiresLinkerPlugin:true
//#SkipArch:ppc64le
//#Compiler:clang
//#LinkerDriver:clang
//#Object:runtime.c
//#Object:linker-plugin-weak-archive-definition-weak.c:-flto
//#CompArgs:-fPIE
//#LinkArgs:-Wl,-znow -flto -nostdlib -O0 -pie
//#DiffIgnore:section.eh_frame.type

// The archive is only needed for the weak reference, so it isn't extracted.
//#Config:archive:default
//#Archive:linker-plugin-weak-archive-definition-def.c

//#Config:thin-archive:default
//#ThinArchive:linker-plugin-weak-archive-definition-def.c

// Control: a strong reference from an object that isn't part of the LTO module does cause the
// archive entry to be extracted, after which the weak reference must see the definition.
//#Config:strong-reference:default
//#CompArgs:-DSTRONG_REFERENCE
//#Object:linker-plugin-weak-archive-definition-strong.c
//#Archive:linker-plugin-weak-archive-definition-def.c

#include "../common/runtime.h"

int weak_path(void);

#ifdef STRONG_REFERENCE
int strong_path(void);
#endif

void _start(void) {
  runtime_init();

#ifdef STRONG_REFERENCE
  if (strong_path() != 42 || weak_path() != 42) {
    exit_syscall(1);
  }
#else
  if (weak_path() != 7) {
    exit_syscall(1);
  }
#endif

  exit_syscall(42);
}
