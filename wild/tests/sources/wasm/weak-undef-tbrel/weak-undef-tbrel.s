//#DoesNotContain: env
// Wild names the stub for an undefined weak function after the symbol, `wasm-ld`
// `undefined_weak:{symbol}`.
//#DiffIgnore:wasm.name.function.extra.optional
//#DiffIgnore:wasm.name.function.missing.undefined_weak:optional

    .functype    optional () -> ()
    .weak    optional

    .globl    _start
_start:
    .functype    _start () -> ()
    i32.const    optional@TBREL
    i32.const    0
    i32.ne
    if
      unreachable
    end_if
    end_function
