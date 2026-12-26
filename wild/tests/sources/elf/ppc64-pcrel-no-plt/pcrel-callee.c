long pcrel_one = 1;

// Built for POWER10 like the caller, so this finds `pcrel_one` relative to its own address.
long add_one_pcrel(long value) { return value + pcrel_one; }
