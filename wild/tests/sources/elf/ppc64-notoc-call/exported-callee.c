// Exported, so the call from `add_one` could be interposed and has to go through the PLT.
long identity(long value) { return value; }

long add_one(long value) { return identity(value) + 1; }
