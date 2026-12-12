# Benchmark: generate 1M LCG ints, sort, weighted checksum.
xs = []
x = 123456789
for _ in range(1000000):
    x = (x * 1103515245 + 12345) % 2147483648
    xs.append(x)
xs = sorted(xs)
total = 0
for i, v in enumerate(xs):
    total += v * (i % 1009)
print(total)
