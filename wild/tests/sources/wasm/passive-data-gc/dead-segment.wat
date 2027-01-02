(module
  (memory (export "memory") 1)
  (data "UNREFERENCED_PASSIVE_SEGMENT")
  (func $dead
    i32.const 0
    i32.const 0
    i32.const 4
    memory.init 0
  )
)
