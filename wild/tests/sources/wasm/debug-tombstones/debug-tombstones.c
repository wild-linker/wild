//#CompArgs:-g -O0 -gdwarf-4
//#LinkArgs:--no-entry --gc-sections --export=live_func
//#RunEnabled:false
//#ExpectSection:.debug_info
//#ExpectSection:.debug_ranges
//#ExpectDwarf:dead_func address=0xffffffff
//#ExpectDwarf:dead_global address=0xffffffff
//#ExpectSectionBytes:.debug_ranges=0xfefffffffeffffff 0..8

// dead_func is the first function in this object and is garbage collected, so
// the first `.debug_ranges` entry is its tombstoned range pair (-2, -2).
int dead_global = 1;

__attribute__((noinline)) int dead_func(void) { return dead_global; }

__attribute__((noinline)) int live_func(void) { return 2; }
