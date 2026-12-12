# Benchmark: explicit accumulation loop (30M iterations).
s = 0
for i in range(30000000):
    s += i
print(s)
