//#AbstractConfig:default
//#LinkerDriver:clang

// A library in a TBD file can be reexported by another child library in the same file.
//#Config:accelerate:default
//#Object:template(-framework Accelerate $O):accelerate.c
//#ExpectLoadDylib:/System/Library/Frameworks/Accelerate.framework/Versions/A/Accelerate

//#Config:custom:default
//#LinkerWorkingDirectory:$OUT_DIR
//#Copy:nested.tbd:libnested.tbd
//#Object:template(-L. -lnested $O):custom.c
//#RunEnabled:false
//#ExpectLoadDylib:@rpath/libnested.dylib
