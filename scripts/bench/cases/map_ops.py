# Benchmark: 400k string-key dict inserts + lookups.
m = {}
for i in range(400000):
    m["key" + str(i)] = i * 2
total = 0
for i in range(400000):
    total += m.get("key" + str(i), 0)
print(total)
