// Compiled with -fcommon, so these are COMMON symbols.
int counter;
int overridden;
int unreferenced;

extern char arr[];

int use_commons(void) {
  arr[159] = 3;
  counter += 10;
  return arr[159] + counter + overridden;
}
