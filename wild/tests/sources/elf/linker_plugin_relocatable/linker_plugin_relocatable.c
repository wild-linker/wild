//#Config:default
//#RequiresLinkerPlugin:true
//#LinkerDriver:gcc
//#CompArgs:-O2 -flto -ffat-lto-objects -fPIE
//#LinkArgs:-flto -nostdlib -r
//#ReferenceLinkers:
//#ExpectErrorWild:Linker plugins are not supported with relocatable \(-r\) links
int retained_value(void) { return 42; }
