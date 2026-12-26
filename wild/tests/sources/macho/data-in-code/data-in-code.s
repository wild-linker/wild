//#AbstractConfig:default
//#LinkerDriver:clang
//#Object:data-in-code-other.s
// Apple's ld writes an empty LC_DATA_IN_CODE table, while LLD keeps the input entries.
//#ReferenceLinkers:lld
// Kinds: 1 DATA, 2 JUMP_TABLE8, 3 JUMP_TABLE16, 4 JUMP_TABLE32.
//#ExpectDataInCode:_main+8 8 4, _main+20 2 3, _second_file+4 3 2, _other_function+4 4 1

//#Config:executable:default

//#Config:dylib:default
//#LinkArgs:-dynamiclib
//#RunDynSym:main

//#Config:reenabled:default
//#LinkArgs:-Wl,-no_data_in_code_info,-data_in_code_info

//#Config:disabled
//#LinkerDriver:clang
//#Object:data-in-code-other.s
//#LinkArgs:-Wl,-no_data_in_code_info
//#ExpectDataInCode:none

.text
.p2align 2
.globl _main
_main:
    mov w0, #42
    b 1f
.data_region jt32
    .long 0, 0
.end_data_region
1:
    b 2f
.data_region jt16
    .short 0
.end_data_region
.p2align 2
2:
    ret

// A second code section, placed after __text, so its entries must move with it.
.section __TEXT,__other,regular,pure_instructions
.p2align 2
.globl _other_function
_other_function:
    b 1f
.data_region
    .long 0
.end_data_region
1:
    ret

// Entries outside code sections are dropped, as LLD and ld64 do.
.data
.data_region jt32
    .long 0
.end_data_region
