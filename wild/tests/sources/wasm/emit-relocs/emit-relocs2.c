typedef int (*Callback)(int);

int numbers[4] = {1, 2, 3, 4};
int* second_number = &numbers[1];

static int add_two(int value) { return value + 2; }

__attribute__((weak)) int add_three(int value) { return value + 3; }

Callback callbacks[2] = {add_three, add_two};

int unused_function(void) { return numbers[0]; }

int sum(const int* values, int count) {
  int total = 0;
  for (int i = 0; i < count; ++i) {
    total += values[i];
  }
  return total;
}
