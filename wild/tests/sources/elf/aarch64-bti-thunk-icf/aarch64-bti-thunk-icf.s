//#Arch:aarch64
//#Compiler:clang
//#Object:padding1.s
//#Object:padding2.s
//#Object:target.s
//#ReferenceLinkers:
//#RunEnabled:false
//#DiffEnabled:false
//#LinkArgs:-shared -z force-bti --icf=all
//#ExpectWarning:.*: -z force-bti: file does not have .*BTI property
// A thunk that targets a function that was folded needs its own landing pad.
//#ExpectInstructions:.text 0x8000028 bti c
//#ExpectInstructions:.text 0x8000030 bti c

.text
.p2align 2

.globl caller
.type caller, %function
caller:
    bl far_f
    bl far_g
    ret
