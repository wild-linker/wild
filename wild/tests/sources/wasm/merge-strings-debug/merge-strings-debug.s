//#AbstractConfig:base
//#Object:other.s
//#LinkArgs:--no-entry
//#RunEnabled:false

// The merged table contains "z" and "abc". Both references to "bc" point inside "abc".
//#Config:default:base
//#ExpectSectionBytes:.debug_str=0x7a0061626300
//#ExpectSectionBytes:.debug_str_offsets=0x03000000000000000300000000000000
//#ExpectSectionBytes:.debug_line_str=0x61626300
//#ExpectSectionBytes:.debug_str.dwo=0x4100

//#Config:unoptimized:base
//#LinkArgs:-O0
//#ExpectSectionBytes:.debug_str=0x6263007a00616263007a00
//#ExpectSectionBytes:.debug_str_offsets=0x00000000030000000600000009000000
//#ExpectSectionBytes:.debug_line_str=0x61626300626300
//#ExpectSectionBytes:.debug_str.dwo=0x41004100

//#Config:large:base
//#Object:large.s
//#ExpectSectionBytes:.debug_str=0x7a007072656669783031323334353637383961626300
//#ExpectSectionBytes:.debug_str_offsets=0x130000000000000013000000000000000200000008000000

    .section .debug_str,"S",@
.Lsuffix:
    .asciz "bc"
.Lduplicate:
    .asciz "z"

    .section .debug_str_offsets,"",@
    .int32 .Lsuffix
    .int32 .Lduplicate

    .section .debug_line_str,"S",@
    .asciz "abc"
    .asciz "bc"

    .section .debug_str.dwo,"S",@
    .asciz "A"
    .asciz "A"
