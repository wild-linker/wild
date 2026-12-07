//#Config:default
//#Mode:dynamic
//#LinkerDriver:clang
//#Compiler:clang
//#RequiresLinkerPlugin:true
//#CompArgs:-fPIC -flto
//#CompSoArgs:-fPIC
//#LinkArgs:-flto -shared -Wl,--no-gc-sections
//#ReferenceLinkers:lld
//#RunEnabled:false
//#Shared:dso-import-binding-lto-provider.c
// We're linking a differently-named .so for each linker, so this is expected.
//#DiffIgnore:.dynamic.DT_NEEDED
//#DiffIgnore:section.eh_frame_hdr
//#DiffIgnore:section.eh_frame.alignment
//#DiffIgnore:eh_frame*
//#DiffIgnore:segment.GNU_EH_FRAME*
//#ExpectDynSym:sym_lto_strong_ref binding=global
//#ExpectDynSym:sym_lto_weak_ref binding=weak
// TODO: divergence unrelated to import bindings: when inputs have no
// FDEs, wild omits .eh_frame_hdr and aligns .eh_frame to 8 while lld writes an
// empty header aligned to 4. To be fixed separately.

// The binding of an import written to .dynsym has to come from the referencing
// objects, and the references here go through LTO: they're resolved from the
// IR before code generation, so the reference-strength flags need to be
// recorded on that path too. A strong IR reference to a weakly-defined symbol
// in a shared object must produce a GLOBAL import, while a weak IR reference
// (an undefined weak symbol in the IR) must produce a WEAK one, matching
// ld.lld.

extern void sym_lto_strong_ref(void);
extern void sym_lto_weak_ref(void) __attribute__((weak));

void lto_caller(void) {
  sym_lto_strong_ref();
  if (sym_lto_weak_ref) {
    sym_lto_weak_ref();
  }
}
