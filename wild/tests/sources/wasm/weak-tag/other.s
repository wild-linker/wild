    .tagtype answer i32
    .weak answer
answer:

    .globl other
other:
    .functype other () -> ()
    block i32
      try_table (catch answer 0)
        i32.const 7
        throw answer
      end_try_table
      unreachable
    end_block
    drop
    end_function
