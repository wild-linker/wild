//#AbstractConfig:base
//#Object:producers-2.s
//#Archive:producers-archive-unused.s

//#Config:default:base
//#ExpectSection:producers
//#Contains:first-sdk
//#Contains:first-tool
//#Contains:kept-version
//#Contains:second-lang
//#Contains:second-tool
//#DoesNotContain:dropped-version
//#DoesNotContain:unused-tool

//#Config:strip-debug:base
//#LinkArgs:--strip-debug
//#ExpectSection:producers

//#Config:strip-all:base
//#LinkArgs:--strip-all
//#NoSection:producers

//#Config:keep:base
//#LinkArgs:--strip-all --keep-section=producers
//#ExpectSection:producers
//#NoSection:name

  .globl _start
_start:
  .functype _start () -> ()
  end_function

  .section .custom_section.producers,"",@
  .int8 2
  .int8 3
  .ascii "sdk"
  .int8 1
  .int8 9
  .ascii "first-sdk"
  .int8 1
  .ascii "1"
  .int8 12
  .ascii "processed-by"
  .int8 2
  .int8 10
  .ascii "first-tool"
  .int8 3
  .ascii "1.0"
  .int8 11
  .ascii "shared-tool"
  .int8 12
  .ascii "kept-version"
