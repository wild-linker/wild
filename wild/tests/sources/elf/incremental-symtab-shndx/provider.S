.file "provider.c"
.section last,"a",@progbits
.local local_value
local_value:
.globl value
value:
    .long 42
#ifdef EXTRA
.local extra_local
.set extra_local,value
#endif
.section .note.GNU-stack,"",@progbits
