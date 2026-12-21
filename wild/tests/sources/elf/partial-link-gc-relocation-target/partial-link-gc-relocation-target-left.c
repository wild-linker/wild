extern int feature_leaf(void);
extern int feature_data;

static int __attribute__((noinline)) local_helper(void) { return 1; }

int feature_value(void) { return feature_leaf() + feature_data + local_helper(); }

int dead_feature(void) { return 99; }
