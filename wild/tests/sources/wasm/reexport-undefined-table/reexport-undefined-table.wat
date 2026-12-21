;;#Config:default
;;#NoSection:Table
;;#NoSym:mytable

;;#Config:export-table
;;#LinkArgs:--export-table
;;#ExpectSym:__indirect_function_table
;;#NoSym:mytable

(module
  (import "env" "mytable" (table $t 1 funcref))
  (export "mytable" (table $t))
  (func $start (export "_start"))
)
