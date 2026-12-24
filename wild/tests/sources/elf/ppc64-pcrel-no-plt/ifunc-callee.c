static long add_one_ifunc_impl(long value) { return value + 1; }

static void* resolve_add_one_ifunc(void) { return add_one_ifunc_impl; }

long add_one_ifunc(long value) __attribute__((ifunc("resolve_add_one_ifunc")));
