__attribute__((section(".custom_in"))) int other_fn(void) { return 2; }

__attribute__((section(".discard_in"))) int other_protected_fn(void) { return 3; }
