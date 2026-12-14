  .globl unused_fn
unused_fn:
  .functype unused_fn () -> ()
  end_function

  .section .custom_section.producers,"",@
  .int8 1
  .int8 12
  .ascii "processed-by"
  .int8 1
  .int8 11
  .ascii "unused-tool"
  .int8 3
  .ascii "9.9"
