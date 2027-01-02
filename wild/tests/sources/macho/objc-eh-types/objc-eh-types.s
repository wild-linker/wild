//#LinkerDriver:clang
//#LinkArgs:-dynamiclib ./libexception.tbd
//#RunEnabled:false
//#ExpectLoadDylib:@rpath/libexception.dylib

// An objc-eh-types entry also exports the class and metaclass without an objc-classes entry.
.data
.p2align 3
.globl _refs
_refs:
    .quad _OBJC_CLASS_$_TestException
    .quad _OBJC_METACLASS_$_TestException
    .quad _OBJC_EHTYPE_$_TestException
