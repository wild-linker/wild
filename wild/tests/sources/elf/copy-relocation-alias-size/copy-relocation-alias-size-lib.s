.data

// Two pairs of differently sized aliases. Each copy relocation must cover the larger alias.
.globl foo, bar
.type foo,@object
.size foo,16
.type bar,@object
.size bar,8
foo:
bar:
  .quad 1, 2

.globl baz, qux
.type baz,@object
.size baz,8
.type qux,@object
.size qux,16
baz:
qux:
  .quad 3, 4
