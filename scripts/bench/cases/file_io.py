# Benchmark: write 200k lines to argv[1], read back, checksum lengths.
import sys

path = sys.argv[1]
lines = [f"line-{i}-value-{i * 7 % 100000}" for i in range(200000)]
with open(path, "w") as f:
    f.write("\n".join(lines))
with open(path) as f:
    parts = f.read().split("\n")
print(f"{len(parts)}:{sum(len(p) for p in parts)}")
