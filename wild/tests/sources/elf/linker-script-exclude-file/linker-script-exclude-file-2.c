__attribute__((section(".custom_in"))) int excluded_fn(void) { return 2; }

__attribute__((section(".discard_in"))) int protected_fn(void) { return 3; }
