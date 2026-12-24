//#AbstractConfig:default
//#Arch:ppc64le
//#LinkerDriver:gcc
//#DiffEnabled:false
//#Object:pcrel-user.c:-mcpu=power10 -O2
// lld's output crashes in the no-pie and static cases.
//#ReferenceLinkers:bfd

//#Config:no-pie:default
//#CompArgs:-fno-pie
//#LinkArgs:-no-pie

//#Config:static:default
//#CompArgs:-fno-pie
//#LinkArgs:-static

//#Config:pie:default
//#CompArgs:-fPIE
//#LinkArgs:-pie

// Code for POWER10 doesn't maintain the TOC pointer, so the address that it gets for an ifunc has
// to be callable without one. It also has to equal the address that a data relocation produces.

extern int call_through_address(int value);

// `call_through_address` doesn't preserve r2, which a direct call from here would rely on.
int (*volatile entry)(int value) = call_through_address;

int main(void) { return entry(1) == 1011 ? 42 : 1; }
