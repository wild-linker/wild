//#Config:ignore-all-function
//#LinkArgs: --unresolved-symbols=ignore-all
//#RunEnabled: false
//#ExpectFuncImportCount: 0
//#Contains: undefined_stub

//#Config:ignore-all-data
//#CompArgs: -DTEST_DATA
//#LinkArgs: --unresolved-symbols=ignore-all
//#RunEnabled: false
//#ExpectFuncImportCount: 0

//#Config:report-all-function
//#LinkArgs: --unresolved-symbols=report-all
//#ExpectError: undefined symbol: missing_host_fn

//#Config:report-all-data
//#CompArgs: -DTEST_DATA
//#LinkArgs: --unresolved-symbols=report-all
//#ExpectError: undefined symbol: missing_data

//#Config:report-all-warn-function
//#LinkArgs: --unresolved-symbols=report-all --warn-unresolved-symbols
//#RunEnabled: false
//#ExpectWarning: undefined symbol: missing_host_fn
//#ExpectFuncImportCount: 0
//#Contains: undefined_stub

//#Config:report-all-warn-data
//#CompArgs: -DTEST_DATA
//#LinkArgs: --unresolved-symbols=report-all --warn-unresolved-symbols
//#RunEnabled: false
//#ExpectWarning: undefined symbol: missing_data

//#Config:report-all-warn-then-error
//#LinkArgs: --unresolved-symbols=report-all --warn-unresolved-symbols --error-unresolved-symbols
//#ExpectError: undefined symbol: missing_host_fn

//#Config:ignore-all-then-error
//#LinkArgs: --unresolved-symbols=ignore-all --error-unresolved-symbols
//#RunEnabled: false
//#ExpectFuncImportCount: 0
//#Contains: undefined_stub

//#Config:ignore-all-then-warn
//#LinkArgs: --unresolved-symbols=ignore-all --warn-unresolved-symbols
//#RunEnabled: false
//#ExpectFuncImportCount: 0
//#Contains: undefined_stub

//#Config:allow-then-report-all-function
//#LinkArgs: --allow-undefined --unresolved-symbols=report-all
//#RunEnabled: false
//#ExpectFuncImport: env/missing_host_fn=1
//#ExpectFuncImportCount: 1

//#Config:report-all-then-allow-function
//#LinkArgs: --unresolved-symbols=report-all --allow-undefined
//#RunEnabled: false
//#ExpectFuncImport: env/missing_host_fn=1
//#ExpectFuncImportCount: 1

//#Config:allow-then-report-all-data
//#CompArgs: -DTEST_DATA
//#LinkArgs: --allow-undefined --unresolved-symbols=report-all
//#RunEnabled: false
//#ExpectFuncImportCount: 0

//#Config:report-all-then-allow-data
//#CompArgs: -DTEST_DATA
//#LinkArgs: --unresolved-symbols=report-all --allow-undefined
//#RunEnabled: false
//#ExpectFuncImportCount: 0

//#Config:ignore-all-then-report-all
//#LinkArgs: --unresolved-symbols=ignore-all --unresolved-symbols=report-all
//#ExpectError: undefined symbol: missing_host_fn

//#Config:report-all-then-ignore-all
//#LinkArgs: --unresolved-symbols=report-all --unresolved-symbols=ignore-all
//#RunEnabled: false
//#ExpectFuncImportCount: 0
//#Contains: undefined_stub

//#Config:import-undefined-ignore-all-function
//#LinkArgs: --import-undefined --unresolved-symbols=ignore-all
//#RunEnabled: false
//#ExpectFuncImport: env/missing_host_fn=1
//#ExpectFuncImportCount: 1

//#Config:import-undefined-ignore-all-data
//#CompArgs: -DTEST_DATA
//#LinkArgs: --import-undefined --unresolved-symbols=ignore-all
//#RunEnabled: false
//#ExpectFuncImportCount: 0

//#Config:import-undefined-report-all-data
//#CompArgs: -DTEST_DATA
//#LinkArgs: --import-undefined --unresolved-symbols=report-all
//#ExpectError: undefined symbol: missing_data

//#Config:import-dynamic-function
//#LinkArgs: --unresolved-symbols=import-dynamic
//#RunEnabled: false
//#ExpectFuncImport: env/missing_host_fn=1
//#ExpectFuncImportCount: 1
//#DiffIgnore: wasm.custom.dylink.0

//#Config:import-dynamic-data
//#CompArgs: -DTEST_DATA
//#LinkArgs: --unresolved-symbols=import-dynamic
//#ExpectError: missing_data

//#Config:invalid-value
//#LinkArgs: --unresolved-symbols=bogus
//#ExpectError: unknown --unresolved-symbols value: bogus

//#Config:invalid-elf-value
//#LinkArgs: --unresolved-symbols=ignore-in-object-files
//#ExpectError: unknown --unresolved-symbols value: ignore-in-object-files

#ifdef TEST_DATA
extern int missing_data;

void _start(void) { missing_data = 1; }
#else
void missing_host_fn(void);

void _start(void) { missing_host_fn(); }
#endif
