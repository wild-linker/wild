//#LinkerDriver:clang
//#LinkArgs:-lobjc -framework CoreFoundation
//#ExpectLoadDylib:/usr/lib/libobjc.A.dylib
//#ExpectLoadDylib:/System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation

// TBD files list Objective-C classes, exception types and instance variables by name
// (objc-classes, objc-eh-types and objc-ivars). Code refers to them through the symbols derived
// from these names.

#include <objc/runtime.h>

extern char nsobject_class __asm__("_OBJC_CLASS_$_NSObject");
extern char nsobject_metaclass __asm__("_OBJC_METACLASS_$_NSObject");
extern char nsexception_class __asm__("_OBJC_CLASS_$_NSException");
extern char nsexception_ehtype __asm__("_OBJC_EHTYPE_$_NSException");
extern char nsobject_isa_ivar __asm__("_OBJC_IVAR_$_NSObject.isa");

int main(void) {
  if ((void*)objc_getClass("NSObject") != &nsobject_class) {
    return 1;
  }
  if ((void*)objc_getMetaClass("NSObject") != &nsobject_metaclass) {
    return 2;
  }
  if ((void*)objc_getClass("NSException") != &nsexception_class) {
    return 3;
  }
  void* volatile ehtype = &nsexception_ehtype;
  void* volatile ivar = &nsobject_isa_ivar;
  if (ehtype == 0 || ivar == 0) {
    return 4;
  }
  return 42;
}
