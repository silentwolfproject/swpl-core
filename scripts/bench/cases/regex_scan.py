# Benchmark: regex findall over fixture text (argv[1]), sum lengths.
import re
import sys

with open(sys.argv[1]) as f:
    text = f.read()
hits = re.findall(r"[0-9]+", text)
print(f"{len(hits)}:{sum(len(h) for h in hits)}")
