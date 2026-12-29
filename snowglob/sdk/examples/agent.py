"""An agent loop: a model asks for tools, the tools run in a machine, bad steps are undone.

The model here is a stub that follows a script, so this runs without an account anywhere. Replace
`stub_model` with a call to a real one; it gets the conversation and answers with text or tool calls.
"""
from snowglob import Machine, Snowglob

TOOLS = {
    "bash": lambda m, command: show(m.exec(command, timeout=20)),
    "write_file": lambda m, path, text: f"wrote {m.write(path, text)} bytes",
    "undo": lambda m: "undone" if m.undo().reverted else "nothing to undo",
}


def show(r) -> str:
    note = r.error or (f"exit code {r.exit_code}" if r.exit_code else "")
    text = r.output if len(r.output) < 4000 else r.output[:2000] + "\n[...]\n" + r.output[-2000:]
    return f"{text}[{note}]" if note else text


def stub_model(messages):
    """Fixes a bug: looks, breaks something, sees that, undoes it, does it right."""
    script = [
        ("bash", {"command": "cat median.py; python3 -m unittest -q test_median 2>&1 | tail -3"}),
        ("bash", {"command": "sed -i 's/xs = .*/xs = xs.sort()/' median.py; python3 -m unittest -q test_median 2>&1 | tail -3"}),
        ("undo", {}),
        ("write_file", {"path": "median.py", "text": "def median(xs):\n    xs = sorted(xs)\n    n = len(xs)\n"
                        "    return (xs[(n - 1) // 2] + xs[n // 2]) / 2\n"}),
        ("bash", {"command": "python3 -m unittest -q test_median 2>&1 | tail -3"}),
    ]
    step = sum(m["role"] == "tool" for m in messages)
    if step < len(script):
        name, args = script[step]
        return {"role": "assistant", "tool": name, "args": args}
    return {"role": "assistant", "text": "median() ignored the order of its input. It is fixed and the tests pass."}


def agent(m: Machine, task: str, model=stub_model, max_steps: int = 20) -> str:
    messages = [{"role": "user", "text": task}]
    for _ in range(max_steps):
        reply = model(messages)
        messages.append(reply)
        if "tool" not in reply:
            return reply["text"]
        try:
            result = TOOLS[reply["tool"]](m, **reply["args"])
        except Exception as e:  # the model should hear about its mistakes
            result = f"error: {e}"
        print(f"> {reply['tool']} {reply['args']}\n{result.rstrip()}\n")
        messages.append({"role": "tool", "text": result})
    raise RuntimeError("the agent did not finish")


if __name__ == "__main__":
    with Snowglob() as snowglob, snowglob.machine() as m:
        m.write("median.py", "def median(xs):\n    xs = xs\n    n = len(xs)\n    return xs[n // 2]\n")
        m.write("test_median.py", "import unittest\nfrom median import median\n\n\nclass T(unittest.TestCase):\n    def test(self):\n"
                                  "        self.assertEqual(median([3, 1, 2]), 2)\n        self.assertEqual(median([4, 1, 3, 2]), 2.5)\n")
        print(agent(m, "The tests fail. Fix median.py."))
        assert m.exec("python3 -m unittest -q test_median").success
