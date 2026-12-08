// Declared strong here (weak/strong declarations of the same symbol can't
// coexist in one translation unit, hence a separate file). This function is
// never referenced and sits in its own section, so --gc-sections discards it
// (checked by NoSym:dead_fn in the gc config), yet its strong reference to
// sym_gc_ref still has to count for the import binding.
extern void sym_gc_ref(void);

__attribute__((used, noinline, section(".text.dead"))) static void dead_fn(void) { sym_gc_ref(); }
