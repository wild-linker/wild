//#Arch:ppc64le
//#LinkerDriver:gcc
//#DiffEnabled:false
//#Object:take-address.s
//#Shared:lib.c
//#CompArgs:-fno-pie
//#CompSoArgs:-fPIC
//#LinkArgs:-no-pie
// GNU ld and lld reject a reference like this to a function in a shared object.
//#ReferenceLinkers:

// `take_address` refers to a function in a shared object directly from code, so the function's
// address has to be that of its PLT stub in this executable. The shared object then reaches the
// stub too, with its own TOC pointer in r2, both when it calls the function by name and when it
// calls the pointer that we pass it.

typedef long (*Function)(long value);

extern Function take_address(void);
extern long twice_two_ways(Function function, long value);

int main(void) {
  Function function = take_address();
  return twice_two_ways(function, 10) + function(1);
}
