//#AbstractConfig:default
//#CompArgs:-fPIE
//#RunEnabled:false
//#LinkArgs:-no-pie --no-gc-sections

//#Config:two-scripts:default
//#LinkerScript:text.ld
//#LinkerScript:data.ld
//#ExpectSym:data address=0x600000

//#AbstractConfig:insert:default
// The location counter must follow GNU ld's placement of the INSERT block.
//#ReferenceLinkers:bfd

//#Config:implicit-address:insert
//#LinkerScript:implicit.ld

//#Config:explicit-address:insert
//#LinkerScript:explicit.ld
//#ExpectSym:x address=0x600000

int data = 1;
__attribute__((section(".x"))) int x = 2;

void _start(void) {}
