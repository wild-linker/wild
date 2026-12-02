//#AbstractConfig:base
//#Object:custom-sections-2.s
//#Archive:custom-sections-archive-used.s,custom-sections-archive-unused.s
//#ExpectSection:my_custom_section
//#ExpectSection:other_custom
//#ExpectSection:second_only
//#ExpectSection:from_used_archive
//#NoSection:empty_custom
//#NoSection:from_unused_archive
//#NoSection:.llvmbc
//#NoSection:.llvmcmd
//#Contains:hello_world_archive
//#Contains:only_one
//#Contains:from_second
//#DoesNotContain:unused_payload

//#Config:default:base
//#LinkArgs:--export=archive_exported
//#ExpectSection:name

//#Config:strip-all:base
//#LinkArgs:--export=archive_exported --strip-all
//#NoSection:name

//#Config:strip-debug:base
//#LinkArgs:--export=archive_exported --strip-debug
//#ExpectSection:name

//#Config:no-gc:base
//#LinkArgs:--export=archive_exported --no-gc-sections --keep-section=my_custom_section
//#ExpectSection:name

  .globl _start
_start:
  .functype _start () -> ()
  end_function

  .section .custom_section.my_custom_section,"",@
  .ascii "hello_"

  .section .custom_section.other_custom,"",@
  .ascii "only_one"

  .section .custom_section.empty_custom,"",@

  .section .custom_section..llvmbc,"",@
  .ascii "bitcode"

  .section .custom_section..llvmcmd,"",@
  .ascii "cmd"
