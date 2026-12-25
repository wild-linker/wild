//#Object:debug-external-function-2.cc
//#CompArgs:-g -O0
//#LinkArgs:--no-entry --export=call_both --allow-undefined
//#RunEnabled:false
//#ExpectDwarf:Defined address-symbol=target
//#ExpectDwarf:Imported address=0xffffffff

extern "C" int target(int value);
extern "C" int imported(int value);

template <int (*Defined)(int)>
struct CallsDefined {};

template <int (*Imported)(int)>
struct CallsImported {};

CallsDefined<&target> calls_defined;
CallsImported<&imported> calls_imported;

extern "C" int call_both(int value) { return target(value) + imported(value); }
