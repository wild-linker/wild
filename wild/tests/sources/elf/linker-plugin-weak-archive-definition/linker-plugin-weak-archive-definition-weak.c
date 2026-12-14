extern __attribute__((weak)) int target(void);

int weak_path(void) { return target ? target() : 7; }
