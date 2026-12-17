//#CompArgs: -mreference-types
//#Object: externref2.c
//#WasmPreload: env=externref-host.wat
//#ExpectFuncImport: env/get=1
//#ExpectFuncImport: env/check=1
//#ExpectFuncImportCount: 2
//#ExpectFuncTypeCount: 4

__attribute__((import_module("env"), import_name("get"))) __externref_t get(void);
__attribute__((import_module("env"), import_name("check"))) int check(__externref_t value);

__externref_t identity(__externref_t value);

void _start(void) {
  if (check(identity(get())) != 42) {
    __builtin_trap();
  }
}
