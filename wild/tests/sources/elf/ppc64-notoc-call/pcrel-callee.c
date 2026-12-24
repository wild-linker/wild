long one = 1;

// Reading a global makes this use a PC-relative access, so that the function is marked as not
// preserving r2.
long add_one(long value) { return value + one; }
