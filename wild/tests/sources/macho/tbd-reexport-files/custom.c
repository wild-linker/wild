int top(void);
int mid(void);
int leaf(void);
int hidden(void);
int restricted(void);

int foo(void) { return top() + mid() + leaf() + hidden() + restricted(); }
