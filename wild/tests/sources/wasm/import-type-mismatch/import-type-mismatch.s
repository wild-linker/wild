// Undefined function/global symbols whose type differs from the definition in another object.
// Note that wasm-ld only warns about function signature mismatches.

//#Config:function
//#Object:import-type-mismatch-func.s
//#ReferenceLinkers:
//#ExpectError:Function type mismatch for symbol foo, defined by\n.* as \(func\)\nused by\n.* as \(func \(param i32\) \(result i32\)\)

//#Config:global-valtype
//#Object:import-type-mismatch-global-i64.s
//#ExpectErrorWild:Global type mismatch for symbol g, defined by\n.* as \(global \(mut i64\)\)\nused by\n.* as \(global \(mut i32\)\)
//#ExpectError:type mismatch

//#Config:global-mutability
//#Object:import-type-mismatch-global-const.s
//#ExpectErrorWild:Global type mismatch for symbol g, defined by\n.* as \(global i32\)\nused by\n.* as \(global \(mut i32\)\)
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
