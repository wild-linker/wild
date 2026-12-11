//#AbstractConfig:base
//#CompArgs: -mexception-handling

//#Config:resolved:base
//#Object: provider.s
//#LinkArgs: --export=answer
//#ExpectSection: Tag
//#NoSection: Import
//#ExpectSym: answer

//#Config:definition-mismatch:base
//#Object: wrong-definition.s
//#ReferenceLinkers:
//#ExpectError: Tag type mismatch for symbol answer

//#Config:import-mismatch:base
//#Object: wrong-import.wat
//#LinkArgs: --allow-undefined
//#ReferenceLinkers:
//#ExpectError: Wasm tag import type mismatch for env\.answer

    .tagtype answer i32

    .globl _start
_start:
    .functype _start () -> ()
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
