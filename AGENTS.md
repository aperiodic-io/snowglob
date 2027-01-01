# Instructions for coding assistants

Read [CONTRIBUTING.md](CONTRIBUTING.md); it binds you. All of the code is in [snowglob/](snowglob).

On top of it, for assistants:

* No secrets, no names of people, no model names in the repository.
* Name the files you add; never `git add -A` or `git add .`, and read `git status` before the commit.
* Look at the end of a log yourself before a number from it goes into a report.
* A run that didn't happen is "not run", with the reason, never "passed".
* Run programs that may crash with `ulimit -c 0`.
* The DCO sign-off (CONTRIBUTING.md, "Sign-off") is preferred, not an absolute requirement: no check enforces it, since pull
  requests are squashed into main. A missing `Signed-off-by` is no reason to hold back, rewrite or refuse a commit,
  and a review doesn't look at sign-offs or at commit signatures.
