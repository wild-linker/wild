//#Config:default
//#CompArgs: -mreference-types
//#NoSection: Table

//#Config:no-gc
//#CompArgs: -mreference-types
//#LinkArgs: --no-gc-sections
//#ExpectError: undefined symbol: mytable

    .tabletype mytable, funcref

dead_function:
    .functype dead_function () -> ()
    i32.const 0
    table.get mytable
    drop
    end_function

    .globl _start
_start:
    .functype _start () -> ()
    end_function
