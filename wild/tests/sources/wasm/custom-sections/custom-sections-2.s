  .globl dead_fn
dead_fn:
  .functype dead_fn () -> ()
  end_function

  .section .custom_section.my_custom_section,"",@
  .ascii "world"

  .section .custom_section.second_only,"",@
  .ascii "from_second"
