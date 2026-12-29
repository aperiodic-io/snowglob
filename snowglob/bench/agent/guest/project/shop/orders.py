import csv
import subprocess


def query(sql):
    """Rows of a query as lists of strings."""
    r = subprocess.run(["psql", "-X", "-q", "-A", "-t", "-F", "\t", "-v", "ON_ERROR_STOP=1", "-c", sql],
                       capture_output=True, text=True, check=True)
    return [line.split("\t") for line in r.stdout.splitlines()]


def totals_by_status():
    return {s: int(n) for s, n in query("select status, sum(cents) from orders group by 1 order by 1")}


def load_csv(path):
    with open(path, newline="") as f:
        return [(int(r["id"]), r["customer"], int(r["cents"]), r["status"]) for r in csv.DictReader(f)]
