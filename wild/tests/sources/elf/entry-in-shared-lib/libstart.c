#if VARIANT == 0
void _start(void) {}
#elif VARIANT == 1
static void real_start(void) {}
static void* resolve_start(void) { return real_start; }
void _start(void) __attribute__((ifunc("resolve_start")));
#endif
