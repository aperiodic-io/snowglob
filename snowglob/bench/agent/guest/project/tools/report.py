"""Revenue per customer from the CSV file: the kind of one-off script an agent writes."""
import collections
import csv
import json
import statistics

by = collections.defaultdict(list)
with open("data/orders.csv", newline="") as f:
    for r in csv.DictReader(f):
        if r["status"] != "cancelled":
            by[r["customer"]].append(int(r["cents"]))
top = sorted(by.items(), key=lambda kv: (-sum(kv[1]), kv[0]))[:5]
print(json.dumps([{"customer": c, "orders": len(v), "cents": sum(v), "median": statistics.median(v)} for c, v in top]))
