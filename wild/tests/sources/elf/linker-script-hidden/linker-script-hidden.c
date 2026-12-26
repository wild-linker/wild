//#Mode:dynamic
//#RunEnabled:false
//#LinkArgs:-shared -T ./hidden.ld
//#CompArgs:-fPIC
//#ExpectSym:top_hidden is_abs=true,address=0x42,binding=local
//#ExpectSym:from_script is_abs=true,address=0x43,binding=local
//#ExpectSym:from_script_rev is_abs=true,address=0x46,binding=local
//#ExpectSym:from_object address=0x44,binding=local
//#ExpectSym:from_weak_object address=0x47,binding=local
//#ExpectSym:data_start section=".data",binding=local
//#ExpectSym:data_end section=".data",binding=local
//#ExpectSym:inner_abs is_abs=true,address=0x30,binding=local
//#NoDynSym:top_hidden
//#NoDynSym:from_script
//#NoDynSym:from_script_rev
//#NoDynSym:from_object
//#NoDynSym:from_weak_object
//#NoDynSym:data_start
//#NoDynSym:data_end
//#NoDynSym:inner_abs
//#NoSym:unused_provide
//#ExpectDynSym:public_data

int public_data = 42;
int from_object = 1;
__attribute__((weak)) int from_weak_object = 2;
