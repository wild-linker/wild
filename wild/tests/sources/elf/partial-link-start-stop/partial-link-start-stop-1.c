extern int __start_custom[];
extern int __stop_custom[];

__attribute__((section("custom"), used)) const int obj1 = 42;

const int* start_address(void) { return __start_custom; }
const int* stop_address(void) { return __stop_custom; }
