//#Config:default
//#Mode:dynamic
//#CompArgs:-fPIC
//#CompSoArgs:-fPIC
//#LinkArgs:-shared -u sym_u_forced_weak_def
//#ReferenceLinkers:lld
//#RunEnabled:false
//#Shared:dso-import-binding-u-provider.c
// We're linking a differently-named .so for each linker, so this is expected.
//#DiffIgnore:.dynamic.DT_NEEDED
//#ExpectDynSym:sym_u_forced_weak_def binding=global

// -u/--undefined creates a strong reference to the symbol even though the only
// reference from our objects is a weak one. The import in .dynsym must
// therefore be GLOBAL, matching ld.lld and GNU ld. Without recording the
// reference strength of -u, wild wrote a WEAK import here (either only the weak
// object reference was seen, or the definition's binding was used as a
// fallback), which is the same class of bug as #3013.

__attribute__((weak)) extern void sym_u_forced_weak_def(void);

int main(void) {
  if (sym_u_forced_weak_def) {
    sym_u_forced_weak_def();
  }
  return 0;
}
