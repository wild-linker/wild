extern __attribute__((weak)) int missing(void);

int weak_read(void) { return missing ? missing() : 0; }
