//#AbstractConfig:common
//#Mode:dynamic
//#Object:runtime.c
//#CompArgs:-fPIE
//#CompSoArgs:-fPIC
//#LinkArgs:-no-pie
//#DiffIgnore:.dynamic.DT_NEEDED
//#DiffIgnore:.dynamic.DT_RELA
//#DiffIgnore:.dynamic.DT_RELAENT

//#AbstractConfig:base:common
//#Shared:shlib-non-exported-lib.c

//#Config:exported:base
//#ExpectDynSym:need

//#Config:hidden:base
//#CompArgs:-DHIDDEN
//#ExpectError:need
//#ExpectErrorWild:non-exported symbol .*need.* referenced by DSO

//#Config:visibility-flag:base
//#CompArgs:-fvisibility=hidden
//#ExpectError:need

//#Config:version-script:base
//#LinkArgs:--version-script=./local.map
//#ExpectError:need

//#AbstractConfig:permitted:base
//#CompArgs:-DHIDDEN
//#RunEnabled:false
//#NoDynSym:need

//#Config:allow:permitted
//#ReferenceLinkers:lld
//#LinkArgs:--allow-shlib-undefined

//#Config:warn:permitted
//#ReferenceLinkers:
//#LinkArgs:--warn-unresolved-symbols
//#ExpectWarningWild:non-exported symbol .*need.* referenced by DSO

//#Config:ignore:permitted
//#ReferenceLinkers:
//#LinkArgs:--unresolved-symbols=ignore-in-shared-libs

//#Config:weak:base
//#CompArgs:-DHIDDEN
//#CompSoArgs:-DWEAK
//#NoDynSym:need

// An overridden DSO definition is not an undefined reference.
//#Config:defined:base
//#CompArgs:-DHIDDEN
//#CompSoArgs:-DDEFINED
//#NoDynSym:need

// A second DSO can satisfy the first DSO's undefined reference to need.
//#Config:other-dso:base
//#CompArgs:-DHIDDEN
//#Shared:shlib-non-exported-provider.c
//#NoDynSym:need

// A provider dropped by --as-needed cannot satisfy the reference.
//#Config:unused-provider:hidden
//#ReferenceLinkers:bfd
//#Shared:template(--push-state --as-needed $O --pop-state):shlib-non-exported-provider.c

// The provider is still needed by the caller even when --as-needed drops it
// from the executable's direct dependencies.
//#Config:transitive-provider:common
//#CompArgs:-DHIDDEN
//#Shared:shlib-non-exported-caller.c
//#Shared:template(--push-state --as-needed $O --pop-state):shlib-non-exported-provider.c
//#NoDynSym:need
//#DoesNotContain:shlib-non-exported-provider.c

// Neither dependency of the chain is needed directly by the executable.
//#Config:multi-hop:common
//#CompArgs:-DHIDDEN
//#Shared:shlib-non-exported-chain.c
//#Shared:template(--push-state --as-needed $O --pop-state):shlib-non-exported-middle.c
//#Shared:template(--push-state --as-needed $O --pop-state):shlib-non-exported-provider.c
//#NoDynSym:need
//#DoesNotContain:shlib-non-exported-middle.c
//#DoesNotContain:shlib-non-exported-provider.c

// An unused DSO's dependencies are not loaded either.
//#Config:unused-chain:hidden
//#ReferenceLinkers:bfd
//#Shared:template(--push-state --as-needed $O --pop-state):shlib-non-exported-middle.c
//#Shared:template(--push-state --as-needed $O --pop-state):shlib-non-exported-provider.c

// BFD can accept this case with the GCC LTO plugin.
//#Config:gcc-lto:hidden
//#Compiler:gcc
//#LinkerDriver:gcc
//#RequiresLinkerPlugin:true
//#ReferenceLinkers:
//#CompArgs:-flto -O2
//#LinkArgs:-flto -nostdlib

//#AbstractConfig:llvm:hidden
//#Compiler:clang
//#LinkerDriver:clang
//#RequiresLlvmLto:true
//#ReferenceLinkers:lld
//#LinkArgs:-nostdlib

//#Config:llvm-lto:llvm
//#CompArgs:-flto -O2

//#Config:llvm-thin-lto:llvm
//#CompArgs:-flto=thin -O2

#include "../common/runtime.h"

#ifdef HIDDEN
__attribute__((visibility("hidden")))
#endif
int need(void) {
  return 42;
}

int library_call(void);

void _start(void) {
  runtime_init();
  exit_syscall(library_call());
}
