static long add_one_impl(long value) { return value + 1; }

static void* resolve_add_one(void) { return add_one_impl; }

long add_one(long value) __attribute__((ifunc("resolve_add_one")));
