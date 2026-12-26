long twice(long value) { return value * 2; }

long twice_two_ways(long (*function)(long value), long value) {
  return function(value) + twice(value);
}
