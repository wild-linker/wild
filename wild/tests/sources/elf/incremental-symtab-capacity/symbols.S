#ifndef COUNT
#define COUNT 1
#endif
#if COUNT
.file "symbols.c"
#endif
.altmacro
.macro extra n
#ifdef LONG_NAME
.local extra_symbol_with_a_name_that_exceeds_the_original_string_table_capacity_\n
.set extra_symbol_with_a_name_that_exceeds_the_original_string_table_capacity_\n,\n
#else
.local extra_\n
.set extra_\n,\n
#endif
.endm
.set .Li,0
.rept COUNT
extra %.Li
.set .Li,.Li+1
.endr
#if COUNT
.globl extra_global
.set extra_global,COUNT
#endif
#ifdef GLOBALS
.macro global_extra n
.globl global_extra_\n
.set global_extra_\n,\n
.endm
.set .Li,0
.rept GLOBALS
global_extra %.Li
.set .Li,.Li+1
.endr
#endif
.section .note.GNU-stack,"",@progbits
