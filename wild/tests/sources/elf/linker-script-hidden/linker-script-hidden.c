//#Mode:dynamic
//#RunEnabled:false
//#LinkArgs:-shared -T ./hidden.ld
//#CompArgs:-fPIC
//#ExpectSym:top_hidden is_abs=true,address=0x42,binding=local
//#ExpectSym:from_script is_abs=true,address=0x43,binding=local
//#ExpectSym:from_script_rev is_abs=true,address=0x46,binding=local
//#ExpectSym:from_object is_abs=true,address=0x44,binding=local
//#ExpectSym:from_weak_object is_abs=true,address=0x47,binding=local
//#ExpectSym:plain_object is_abs=true,address=0x48
//#ExpectDynSym:plain_object is_abs=true,address=0x48
//#ExpectDynSym:aligned is_abs=false,alignment=16
//#ExpectSym:aligned_hidden is_abs=false,alignment=16,binding=local
//#ExpectReloc:.rela.dyn at=aligned_hidden_ptr,target=""
//#ExpectSym:section_object section=".other",binding=local
//#NoDynSym:section_object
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
//#ExpectSym:public_data section=".data"
//#ExpectDynSym:public_data section=".data"
//#ExpectDynSym:from_object_ptr
//#ExpectDynSym:section_object_ptr
//#ExpectReloc:.rela.dyn at=section_object_ptr,target=""

int public_data = 42;
int from_object = 1;
int* from_object_ptr = &from_object;
__attribute__((weak)) int from_weak_object = 2;
int plain_object = 3;
int aligned;
int aligned_hidden;
int* aligned_ptr = &aligned;
int* aligned_hidden_ptr = &aligned_hidden;
int section_object = 4;
int* section_object_ptr = &section_object;
__attribute__((section(".other"))) int other_data = 5;
