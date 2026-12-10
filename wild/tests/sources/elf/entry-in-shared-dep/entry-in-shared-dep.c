//#AbstractConfig:default
//#Shared:libstart.c
//#CompArgs:-fPIC
//#CompSoArgs:-fPIC
//#RunEnabled:false
//#Variant:0
//#Mode:dynamic
//#ExpectEntry:0
//#DiffIgnore:.dynamic.DT_NEEDED
//#DiffIgnore:.dynamic.DT_RELA*

//#Config:dso:default
//#LinkArgs:-shared

//#Config:dso-ifunc:default
//#LinkArgs:-shared
//#Variant:1

//#Config:pie:default
//#PostLinkArgs:-pie

int foo(void) {}
