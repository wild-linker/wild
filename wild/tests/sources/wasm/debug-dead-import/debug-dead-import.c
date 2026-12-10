//#Object:debug-dead-import-live.c
//#CompArgs:-g -O0
//#LinkArgs:--gc-sections --export=live_stack_user
//#RunEnabled:false
//#ExpectDwarf:dead_caller frame-base-global=0

__attribute__((noinline)) int dead_helper(void) { return 1; }

// Must have no parameters: clang then expresses DW_AT_frame_base with the
// __stack_pointer global. This object's functions are all garbage collected, so
// its __stack_pointer import is dead locally even though the output has the
// linker-defined global for the live object.
__attribute__((noinline)) int dead_caller(void) { return dead_helper(); }
