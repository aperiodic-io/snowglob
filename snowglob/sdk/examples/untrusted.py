"""Run snippets of code, such as what a model wrote for you, each on a fresh machine, with limits on time, output and memory.

The machine is the boundary. The limits below keep one snippet from wasting what others need: time per
command, output per command, and memory, which the server sets for every machine (`snowglob serve --memory-mib`).
"""
import sys

from snowglob import Snowglob, RequestTimeout

SNIPPETS = {
    "honest work": "print(sum(i * i for i in range(1000)))",
    "never ends": "while True: pass",
    "floods the output": "while True: print('A' * 1000)",
    "eats memory": "x = []\nwhile True: x.append(bytearray(32 << 20))",
    "deletes everything": "import shutil; shutil.rmtree('/', ignore_errors=True); print('gone')",
    "looks for secrets": "import os; print([k for k in os.environ if 'KEY' in k or 'TOKEN' in k])",
    "phones home": "import urllib.request as u; print(u.urlopen('http://example.com', timeout=3).status)",
}


def run(snowglob: Snowglob, code: str, seconds: float = 5, max_output: int = 10_000) -> str:
    with snowglob.machine() as m:  # deleted afterwards, whatever happened to it
        m.write("main.py", code)
        out = []
        size = 0
        with m.stream("python3 -u main.py", timeout=seconds) as s:
            for o in s:
                out.append(o.data)
                size += len(o.data)
                if size > max_output:  # leaving the block stops the command
                    return "".join(out)[:60] + f"... stopped after {max_output} characters"
        text = "".join(out).strip().splitlines()
        why = s.result.error or f"exit code {s.result.exit_code}"
        return f"{text[-1][:90] if text else ''} [{why}]"


if __name__ == "__main__":
    with Snowglob() as snowglob:
        if snowglob.health().version == "fake":
            sys.exit("The fake server runs commands on this very computer. Do not try this there.")
        for name, code in SNIPPETS.items():
            print(f"{name:20} {run(snowglob, code)}")
