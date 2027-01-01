extern int __start_custom[];
extern int __stop_custom[];

__attribute__((section("custom"), used)) const int obj2 = 100;

const int* start_address_2(void) { return __start_custom; }
const int* stop_address_2(void) { return __stop_custom; }
