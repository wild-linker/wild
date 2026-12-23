    .section .debug_str,"S",@
    # Repeat across input groups, then reference a duplicate and a suffix in the last group.
    .rept 10000
    .asciz "prefix0123456789abc"
    .endr
.Lduplicate:
    .asciz "prefix0123456789abc"
.Lsuffix:
    .asciz "0123456789abc"

    .section .debug_str_offsets,"",@
    .int32 .Lduplicate
    .int32 .Lsuffix
