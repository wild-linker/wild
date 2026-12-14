//#Arch:x86_64
//#CompArgs:-fno-pie
//#ReferenceLinkers:lld
//#Object:linker-script-exclude-file-2.c
//#LinkArgs:--script=./linker-script-exclude-file.ld --gc-sections -no-pie -e main
//#RunEnabled:false
//#ExpectSection:.custom_out
//#ExpectSym:included_fn
//#ExpectSym:excluded_fn

__attribute__((section(".custom_in"))) int included_fn(void) { return 1; }

int main(void) { return 0; }
