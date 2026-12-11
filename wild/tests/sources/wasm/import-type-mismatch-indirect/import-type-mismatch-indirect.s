// A function that is only referenced by address may be declared with a placeholder signature, so
// its type is not checked against the definition. Clang does this for unprototyped C functions and
// for C++ functions whose signature uses incomplete types.

//#Object:import-type-mismatch-indirect-def.s

    .functype foo () -> ()

    .globl _start
_start:
    .functype _start () -> ()
    i32.const 1
    i32.const 0
    i32.load foo_ptr
    call_indirect (i32) -> (i32)
    i32.const 2
    i32.ne
    if
    unreachable
    end_if
    end_function

    .section .data.foo_ptr,"",@
foo_ptr:
    .int32 foo
    .size foo_ptr, 4
