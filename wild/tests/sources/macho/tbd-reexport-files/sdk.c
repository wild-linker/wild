#include <CoreFoundation/CoreFoundation.h>
#include <objc/runtime.h>

// Foundation reexports CoreFoundation and libobjc, which have their own TBD files.
int main(void) {
  CFStringRef string = CFStringCreateWithCString(NULL, "wild", kCFStringEncodingUTF8);
  CFIndex length = CFStringGetLength(string);
  CFRelease(string);
  if (length != 4) {
    return 1;
  }
  if (objc_getClass("NSObject") == NULL) {
    return 2;
  }
  return 42;
}
