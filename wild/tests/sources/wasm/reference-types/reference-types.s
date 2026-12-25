//#CompArgs: -mreference-types -mexception-handling
//#Object: reference-types2.s
//#NoSection: Import

    .functype identity (funcref) -> (funcref)
    .globaltype saved, externref

    .tagtype tag i32
tag:

answer:
    .functype answer () -> (i32)
    i32.const 42
    end_function

    .globl _start
_start:
    .functype _start () -> ()
    .local funcref, exnref

// An externref global defined in another object.
    global.get saved
    ref.is_null
    i32.eqz
    if
      unreachable
    end_if

// A funcref passed to and returned from a function in another object. Store it in the unused slot 0
// to call it.
    i32.const answer
    table.get __indirect_function_table
    call identity
    local.set 0
    i32.const 0
    local.get 0
    table.set __indirect_function_table
    i32.const 0
    call_indirect () -> (i32)
    i32.const 42
    i32.ne
    if
      unreachable
    end_if

// Multi-value block types are emitted in the type section.
    block () -> (i32, exnref)
      try_table (catch_ref tag 0)
        i32.const 42
        throw tag
      end_try_table
      unreachable
    end_block
    local.set 1
    i32.const 42
    i32.ne
    if
      unreachable
    end_if
    end_function
