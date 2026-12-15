  .globl second_fn
second_fn:
  .functype second_fn () -> ()
  end_function

  .section .custom_section.producers,"",@
  .int8 2
  .int8 8
  .ascii "language"
  .int8 1
  .int8 11
  .ascii "second-lang"
  .int8 0
  .int8 12
  .ascii "processed-by"
  .int8 2
  .int8 11
  .ascii "shared-tool"
  .int8 15
  .ascii "dropped-version"
  .int8 11
  .ascii "second-tool"
  .int8 3
  .ascii "2.0"
