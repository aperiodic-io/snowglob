## What changed and why

One logical change per commit. Say what problem this solves and why this way.

## Which test failed first

The test you wrote before the change, and the reason it failed on the code before it. If none can (a pure refactor, a change for speed), say so and what covers it.

For a test of a wall or a race: where is the control — the planted fault that takes the protection away, with which the same test finds wrong data?

## What was measured

Numbers with the commands that produced them, both sides on the same machine. If the change can make something slower, say where and by how much.

## What was not tested

A test that could not run is "not run", with the reason — never "passed". List what the CI run does not cover: real images, proofs, crash tests, speed, hostile programs beyond the quick set.
