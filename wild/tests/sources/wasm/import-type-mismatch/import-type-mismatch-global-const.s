    .globl foo
foo:
    .functype foo (i32) -> (i32)
    local.get 0
    end_function

    .globl g
    .globaltype g, i32, immutable
g:
