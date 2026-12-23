long one = 1;

// Reading a global needs r2, so this function has a global and a local entry point.
long add_one(long value) { return value + one; }
