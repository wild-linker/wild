//#Shared:libstart.c
//#CompArgs:-fPIC
//#CompSoArgs:-fPIC
//#LinkArgs:-shared -z now
//#RunEnabled:false
//#Mode:dynamic
//#ExpectEntry:0
//#DiffIgnore:.dynamic.DT_NEEDED
//#DiffIgnore:.dynamic.DT_RELA*

int foo(void) {}
