// Bind addends outside 0..=255 can't be stored in the fixup itself, so they need the
// DYLD_CHAINED_IMPORT_ADDEND import format.

//#LinkerDriver:clang
//#SoSingleLinker:lld
//#Shared:foo.c

extern int value;
extern const unsigned char bytes[1024];

int* volatile ptr = &value;
const unsigned char* volatile ptr255 = bytes + 255;
const unsigned char* volatile ptr256 = bytes + 256;
const unsigned char* volatile ptr1023 = bytes + 1023;
const unsigned char* volatile ptr1023_again = bytes + 1023;
const unsigned char* volatile ptr_negative = bytes - 8;

int main(void) {
  if (*ptr255 != 1) return 1;
  if (*ptr256 != 2) return 2;
  if (*ptr1023 != 3 || ptr1023_again != ptr1023) return 3;
  if (ptr_negative[8 + 255] != 1) return 4;
  return *ptr;
}
