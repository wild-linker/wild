#if EXTRA >= 1
static void helper() { throw 42; }
#endif

#if EXTRA >= 2
static void another_helper() { helper(); }
#endif

extern "C" void thrower() {
  try {
#if EXTRA >= 2
    another_helper();
#elif EXTRA >= 1
    helper();
#else
    throw 42;
#endif
  } catch (int value) {
    throw value;
  }
}
