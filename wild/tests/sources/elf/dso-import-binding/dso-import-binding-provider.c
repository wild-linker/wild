// Shared object defining the symbols under test. Two are defined weakly and
// two strongly so that every combination of reference binding and definition
// binding is covered.

__attribute__((weak)) void sym_weak_def_strong_ref(void) {}
__attribute__((weak)) void sym_weak_def_mixed_ref(void) {}

void sym_strong_def_weak_ref(void) {}
void sym_strong_def_mixed_ref(void) {}
