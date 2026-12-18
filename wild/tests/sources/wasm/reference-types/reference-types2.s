    .globl identity
identity:
    .functype identity (funcref) -> (funcref)
    local.get 0
    end_function

    .globl saved
    .globaltype saved, externref
saved:
