// The binding of an import in .dynsym must come from the referencing
// objects, not from the definition in the shared object. This mirrors the
// assembly from the original bug report: a global `caller` branching to
// `graph_target`, which the shared object defines weakly. The import must
// be GLOBAL (a missing global symbol fails loudly at load time), matching
// ld.lld and GNU ld, rather than inheriting the definition's WEAK binding.
//
//#AbstractConfig:default
//#Arch:aarch64
//#Compiler:clang
//#Mode:dynamic
//#LinkArgs:-shared --no-gc-sections
//#ReferenceLinkers:lld
//#RunEnabled:false
//#Shared:dso-import-binding-aarch64-provider.s
// We're linking a differently-named .so for each linker, so this is expected.
//#DiffIgnore:.dynamic.DT_NEEDED
// We put a GLOB_DAT in .rela.dyn, other linkers use a JUMP_SLOT in .rela.plt.
//#DiffIgnore:.dynamic.DT_RELA
//#DiffIgnore:.dynamic.DT_RELAENT
//#ExpectDynSym:graph_target binding=global

//#Config:strong-ref:default

.text
.globl caller
caller:
    b graph_target
