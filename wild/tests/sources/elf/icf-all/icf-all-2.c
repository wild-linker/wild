extern __attribute__((visibility("hidden"))) const char icf_str_shared_2[];
extern __attribute__((visibility("hidden"))) const char icf_str_other_2[];

__attribute__((noinline)) const char* str_from_file2(void) { return icf_str_shared_2; }
__attribute__((noinline)) const char* str_other_file2(void) { return icf_str_other_2; }
