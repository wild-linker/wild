extern char __dso_handle __attribute__((visibility("hidden")));

const void* dso_handle_address(void) { return &__dso_handle; }
