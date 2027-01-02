//#AbstractConfig:base
//#Object:emit-relocs2.c
//#DiffEnabled:false
//#ExpectSection:linking
//#ExpectWasmReloc:CODE FunctionIndexLeb sum
//#ExpectWasmReloc:CODE GlobalIndexLeb __stack_pointer
//#ExpectWasmReloc:CODE TypeIndexLeb
//#ExpectWasmReloc:CODE MemoryAddrLeb zeroed
//#ExpectWasmReloc:CODE MemoryAddrLeb zeroed+4
//#ExpectWasmReloc:CODE MemoryAddrSleb __data_end
//#ExpectWasmReloc:CODE TableIndexSleb add_one
//#ExpectWasmReloc:DATA MemoryAddrI32 numbers+4
//#ExpectWasmReloc:DATA TableIndexI32 add_two

//#Config:strip-all:base
//#LinkArgs:--emit-relocs --strip-all
//#NoSection:name
//#NoSection:target_features
//#DoesNotContain:unused_function

//#Config:not-stripped:base
//#LinkArgs:--emit-relocs
//#ExpectSection:name

//#Config:custom-section-first:base
//#Object:custom-section.s
//#LinkArgs:--emit-relocs --strip-all
//#ExpectSection:.custom_section

//#Config:debug-info:base
//#CompArgs:-g
//#LinkArgs:--emit-relocs
//#ExpectWasmReloc:.debug_info FunctionOffsetI32 sum
//#ExpectWasmReloc:.debug_info MemoryAddrI32 numbers

//#Config:shared-memory
//#LinkArgs:--emit-relocs --shared-memory --no-check-features
//#ReferenceLinkers:
//#ExpectError:--emit-relocs doesn't support --shared-memory yet

typedef int (*Callback)(int);

extern int numbers[4];
extern int* second_number;
extern Callback callbacks[2];
extern char __data_end;

int sum(const int* values, int count);

int zeroed[4];

static int add_one(int value) { return value + 1; }

__attribute__((noinline)) static int call(Callback callback, int value) { return callback(value); }

void _start(void) {
  volatile int copy[4];
  for (int i = 0; i < 4; ++i) {
    copy[i] = numbers[i];
  }
  if (sum((const int*)copy, 4) != 10 || *second_number != 2) {
    __builtin_trap();
  }
  if (zeroed[0] != 0 || zeroed[1] != 0) {
    __builtin_trap();
  }
  if (call(add_one, 1) != 2 || call(callbacks[1], 1) != 3) {
    __builtin_trap();
  }
  if ((char*)&zeroed[4] > &__data_end) {
    __builtin_trap();
  }
}
