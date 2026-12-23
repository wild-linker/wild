//#Mode:dynamic
//#RunEnabled:false
//#LinkArgs:-shared -T ./hidden.ld
//#CompArgs:-fPIC
//#ExpectSym:top_hidden is_abs=true,address=0x42,binding=local
//#ExpectSym:data_start section=".data",binding=local
//#ExpectSym:data_end section=".data",binding=local
//#ExpectSym:inner_abs is_abs=true,address=0x30,binding=local
//#NoDynSym:top_hidden
//#NoDynSym:data_start
//#NoDynSym:data_end
//#NoDynSym:inner_abs
//#NoSym:unused_provide
//#ExpectDynSym:public_data

int public_data = 42;
