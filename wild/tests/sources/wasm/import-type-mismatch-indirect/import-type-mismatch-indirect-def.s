    .globl foo
foo:
    .functype foo (i32) -> (i32)
    local.get 0
    i32.const 1
    i32.add
    end_function
