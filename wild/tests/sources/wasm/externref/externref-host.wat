(module
  (func (export "get") (result externref)
    i32.const 42
    ref.i31
    extern.convert_any
  )
  (func (export "check") (param externref) (result i32)
    local.get 0
    any.convert_extern
    ref.cast (ref i31)
    i31.get_s
  )
)
