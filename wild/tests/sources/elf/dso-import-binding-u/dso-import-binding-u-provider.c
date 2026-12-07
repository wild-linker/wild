// Shared object defining the symbol under test weakly. A reference created by
// -u/--undefined is strong, so the import must be GLOBAL despite this weak
// definition.

__attribute__((weak)) void sym_u_forced_weak_def(void) {}
