// A definition of the alias by an object. Whether it has a local entry point is the opposite of the
// function that the link assigns to the alias.
#ifndef ALIAS_ADDS
#define ALIAS_ADDS 2
#endif

#ifdef TOC_ALIAS
long alias_adds = ALIAS_ADDS;

long add_one_alias(long value) { return value + alias_adds; }
#else
long add_one_alias(long value) { return value + ALIAS_ADDS; }
#endif
