//#CompArgs: -mexception-handling
//#Object: other.s
//#ExpectSection: Tag
//#ExpectTagCount: 1
//#NoSection: Import

// Both objects define a weak `answer` tag (like C++'s `__cpp_exception`); only one
// should reach the output.
    .tagtype answer i32
    .weak answer
answer:

    .functype other () -> ()

    .globl _start
_start:
    .functype _start () -> ()
    call other
    block i32
      try_table (catch answer 0)
        i32.const 42
        throw answer
      end_try_table
      unreachable
    end_block
    i32.const 42
    i32.ne
    if
      unreachable
    end_if
    end_function
