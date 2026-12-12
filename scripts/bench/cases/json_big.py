# Benchmark: parse fixture JSON (argv[1]), sum id+value over records.
import json
import sys

with open(sys.argv[1]) as f:
    data = json.load(f)
total = sum(r["id"] + r["value"] for r in data["records"])
print(f"{len(data['records'])}:{total}")
