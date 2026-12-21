;; A start section in an input object is ignored, as wasm-ld does.
;;#NoSection: Start
;;#DiffIgnore:wasm.name.function.missing.trap

(module
  (func $trap
    unreachable
  )
  (func $start (export "_start")
    nop
  )
  (start $trap)
)
