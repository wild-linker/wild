//#AbstractConfig:default
//#LinkerDriver:clang

// Like ld64, libraries that are reexported from other TBD files are linked directly when they're
// used.
//#Config:sdk:default
//#Object:template(-framework Foundation $O):sdk.c
//#ExpectLoadDylib:/System/Library/Frameworks/Foundation.framework/Versions/C/Foundation
//#ExpectLoadDylib:/System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation
//#ExpectLoadDylib:/usr/lib/libobjc.A.dylib

// libtop reexports libmid, which reexports libleaf.A. libmid and libleaf.A also reexport libraries
// that are already loaded. libunused isn't used, so it isn't linked. libhidden isn't in a public
// location and librestricted only allows some clients, so their symbols are imported from libmid.
//#AbstractConfig:custom-sdk:default
//#ReferenceLinkers:ld
//#LinkArgs:-nostdlib -dynamiclib
//#RunEnabled:false
//#Copy:top.tbd:sdk/usr/lib/libtop.tbd
//#Copy:mid.tbd:sdk/usr/lib/libmid.tbd
//#Copy:leaf.tbd:sdk/usr/lib/libleaf.A.tbd
//#Copy:hidden.tbd:sdk/usr/lib/private/libhidden.tbd
//#Copy:unused.tbd:sdk/usr/lib/libunused.tbd
//#Copy:restricted.tbd:sdk/usr/lib/librestricted.tbd
//#ExpectLoadDylib:/usr/lib/libtop.dylib
//#ExpectLoadDylib:/usr/lib/libmid.dylib
//#ExpectLoadDylib:/usr/lib/libleaf.A.dylib
// libtop, then libleaf.A and libmid in install name order.
//#ExpectLoadCommandSize:LC_LOAD_DYLIB 48,56,48
//#DoesNotContain:/usr/lib/libunused.dylib
//#DoesNotContain:/usr/lib/private/libhidden.dylib
//#DoesNotContain:/usr/lib/librestricted.dylib

//#Config:custom:custom-sdk
//#Object:template(-Wl,-syslibroot,$OUT_DIR/sdk -ltop $O):custom.c

//#Config:save-custom:custom
//#DriverMode:save-dir-response

// libleaf.A is also linked through another path.
//#Config:custom-duplicate:custom-sdk
//#Copy:leaf.tbd:sdk/usr/lib/libleafcopy.tbd
//#Object:template(-Wl,-syslibroot,$OUT_DIR/sdk -ltop -lleafcopy $O):custom.c

// A missing library that isn't used only gives a warning.
//#Config:custom-missing:custom-sdk
//#Copy:top-missing.tbd:sdk/usr/lib/libtopmissing.tbd
//#Object:template(-Wl,-syslibroot,$OUT_DIR/sdk -ltopmissing $O):custom.c
//#ExpectWarning:ignoring missing indirect library.*'/usr/lib/libmissing.dylib'
