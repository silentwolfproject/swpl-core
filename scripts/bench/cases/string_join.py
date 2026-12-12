# Benchmark: build 800KB string via join, checksum sampled chars.
parts = []
for _ in range(200000):
    parts.append("abcd")
text = "".join(parts)
total = 0
for i in range(0, len(text), 997):
    total += ord(text[i])
print(f"{len(text)}:{total}")
