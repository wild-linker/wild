    .section .debug_str,"S",@
.Lwhole:
    .asciz "abc"
.Lduplicate:
    .asciz "z"

    .section .debug_str_offsets,"",@
    .int32 .Lwhole+1
    .int32 .Lduplicate
