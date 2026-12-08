// Undefined function/global symbols whose type differs from the definition in another object.
// Note that wasm-ld only warns about function signature mismatches.

//#Config:function
//#Object:import-type-mismatch-func.s
//#ReferenceLinkers:
//#ExpectError:Function type mismatch for symbol foo, defined by

//#Config:global-valtype
//#Object:import-type-mismatch-global-i64.s
//#ExpectErrorWild:Global type mismatch for symbol g, defined by
//#ExpectError:type mismatch

//#Config:global-mutability
//#Object:import-type-mismatch-global-const.s
//#ExpectErrorWild:Global type mismatch for symbol g, defined by
//#ExpectError:type mismatch

    .functype foo (i32) -> (i32)
    .globaltype g, i32

    .globl _start
_start:
    .functype _start () -> ()
    i32.const 1
    call foo
    drop
    global.get g
    drop
    end_function
