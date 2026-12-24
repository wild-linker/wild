#ifdef DEFINED
int need(void) { return 42; }
#elif defined(WEAK)
__attribute__((weak)) int need(void);
#else
int need(void);
#endif

int library_call(void) {
#ifdef WEAK
  return need ? 1 : 42;
#else
  return need();
#endif
}
