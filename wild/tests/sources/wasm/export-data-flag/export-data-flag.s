//#LinkArgs:--stack-first --no-entry
//#RunEnabled:false
//#ExpectSym:value address=65536

    .section .data.value,"",@
    .globl value
    .export_name value, value
value:
    .int32 42
    .size value, 4
