//#AbstractConfig:base
//#Object:other.s
//#LinkArgs:--stack-first --export=whole --export=suffix --export=duplicate --export=plain --export=aligned
//#DoesNotContain:discarded

//#Config:default:base
//#ExpectSym:whole address=65536
//#ExpectSym:middle address=65539
//#ExpectSym:suffix address=65539
//#ExpectSym:duplicate address=65536
//#ExpectSym:plain address=65543
//#ExpectSym:aligned address=65552

//#Config:shared:default
//#LinkArgs:--shared-memory --max-memory=131072 --features=atomics,bulk-memory
//#ExpectSharedMemory:true

//#Config:unoptimized:base
//#LinkArgs:-O0
//#ExpectSym:suffix address=65536
//#ExpectSym:whole address=65540
//#ExpectSym:middle address=65543
//#ExpectSym:plain address=65547
//#ExpectSym:duplicate address=65551
//#ExpectSym:aligned address=65564

// Merge the suffix within .rodata.a but keep .rodata.b separate.
//#Config:separate:base
//#LinkArgs:-O1 --no-merge-data-segments
//#ExpectSym:whole address=65536
//#ExpectSym:suffix address=65539
//#ExpectSym:plain address=65543
//#ExpectSym:duplicate address=65547
//#ExpectSym:aligned address=65560

    .globl _start
_start:
    .functype _start () -> ()
    # Data relocations use the relocated symbol address plus the signed addend.
    i32.const pointers
    i32.load 0
    i32.const middle
    i32.ne
    if
      unreachable
    end_if
    i32.const pointers
    i32.load 4
    i32.const whole
    i32.ne
    if
      unreachable
    end_if
    i32.const suffix
    i32.load 0
    i32.const 0x00726162
    i32.ne
    if
      unreachable
    end_if
    end_function

    .section .rodata.dead,"S",@
dead:
    .asciz "discarded"
    .size dead, 10

    .section .rodata.a,"S",@
    .globl suffix
suffix:
    .asciz "bar"
    .size suffix, 4
    .globl whole
whole:
    .ascii "foo"
    .size whole, 3
    .globl middle
    .export_name middle, middle
middle:
    .asciz "bar"
    .size middle, 4

    .section .rodata.plain,"",@
    .globl plain
plain:
    .asciz "bar"
    .size plain, 4
