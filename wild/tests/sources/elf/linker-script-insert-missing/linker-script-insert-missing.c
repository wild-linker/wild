//#AbstractConfig:default
//#CompArgs:-fPIE
//#LinkArgs:-no-pie

//#Config:cycle:default
//#ReferenceLinkers:
//#LinkerScript:cycle.ld
//#ExpectErrorWild:target section not in output order

//#Config:missing-target:default
//#LinkerScript:linker-script-insert-missing.ld
//#ExpectError:.no_such_section

//#Config:phdrs-unsupported:default
//#ReferenceLinkers:
//#LinkerScript:linker-script-insert-phdrs.ld
//#ExpectErrorWild:Combining INSERT with custom SECTIONS or PHDRS is not yet supported

//#Config:mixed-multi-script-unsupported:default
// GNU ld and lld support combining INSERT with custom SECTIONS.
//#ReferenceLinkers:
//#LinkerScript:linker-script-insert-base.ld
//#LinkerScript:linker-script-insert-valid.ld
//#ExpectErrorWild:Combining INSERT with custom SECTIONS or PHDRS is not yet supported

int data_var = 1;
__attribute__((section(".data.custom"), used)) int custom_var = 2;

void _start(void) {}
