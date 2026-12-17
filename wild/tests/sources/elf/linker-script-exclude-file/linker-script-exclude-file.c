//#AbstractConfig:default
//#Arch:x86_64
//#CompArgs:-fno-pie
//#LinkArgs:--gc-sections -no-pie -e main
//#RunEnabled:false
//#ExpectSection:.custom_out
//#ExpectSym:included_fn section=".custom_out"
//#ExpectSym:excluded_fn section=".custom_rest"

//#Config:plain:default
//#Object:linker-script-exclude-file-2.c
//#LinkerScript:linker-script-exclude-file.ld

//#Config:quoted:default
//#LinkerWorkingDirectory:$OUT_DIR
//#Object:as(excluded file.o),noadd:linker-script-exclude-file-2.c
//#LinkerScript:quoted.ld

__attribute__((section(".custom_in"))) int included_fn(void) { return 1; }

int main(void) { return 0; }
