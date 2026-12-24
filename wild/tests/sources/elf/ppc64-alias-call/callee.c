long one = 1;

// Reading a global needs r2, so this function has a global and a local entry point.
long add_one(long value) { return value + one; }

// This one doesn't use r2, so it has a single entry point.
long add_one_leaf(long value) { return value + 1; }
