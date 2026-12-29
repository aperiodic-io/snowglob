#!/bin/sh
# docs-only.sh: `docs=yes` for $GITHUB_OUTPUT when every path that BASE..HEAD changes is docs alone, else `docs=no`.
# Docs alone: a Markdown file outside snowglob/crates/, snowglob/tests/ and snowglob/verify/, where tests read some
# (tests/native/parts.py runs the book's set for verify/book/README.md). A run by hand, or BASE unknown (a new branch), is `docs=no`.
#   docs-only.sh --self-test   checks the rule on made-up paths.
set -e
docs() { # paths on stdin: yes if all are docs alone and there is at least one
    awk '{ n++ } !/\.md$/ || /^snowglob\/(crates|tests|verify)\// { bad = 1 } END { print (n && !bad) ? "yes" : "no" }'
}
if [ "${1:-}" = --self-test ]; then
    bad=0
    check() { # WANT PATH...
        want=$1; shift; got=$(printf '%s\n' "$@" | docs)
        if [ "$got" = "$want" ]; then echo "ok    $*: $got"; else echo "WRONG $*: $got, wanted $want"; bad=1; fi
    }
    check yes snowglob/docs/ROADMAP.md
    check yes snowglob/docs/ROADMAP.md README.md snowglob/bench/agent/WORKLOAD.md
    check no snowglob/docs/ROADMAP.md snowglob/crates/pk/src/main.rs
    check no snowglob/docs/perf/baseline.json
    check no snowglob/verify/book/README.md
    check no snowglob/tests/upstream/README.md
    check no snowglob/crates/storage/README.md
    check no .github/workflows/ci.yml
    [ $bad = 0 ] && echo "docs-only.sh: ALL AS EXPECTED"; exit $bad
fi
# A pull request's run checks out GitHub's merge of it into its base (fetch-depth 2): the merge's first parent is the base as it
# is now, so HEAD^1..HEAD is the pull request's change alone, however far main has moved. A push: BASE..HEAD, BASE being the
# commit main was at before.
case ${EVENT:-} in
    pull_request) paths=$(git diff --name-only HEAD^1 HEAD) || { echo docs=no; exit 0; } ;;
    push)
        case ${BASE:-} in ""|0000000000000000000000000000000000000000) echo docs=no; exit 0 ;; esac
        git fetch -q --no-tags --depth=1 origin "$BASE" 2> /dev/null || { echo docs=no; exit 0; }
        paths=$(git diff --name-only "$BASE" HEAD) ;;
    *) echo docs=no; exit 0 ;;
esac
d=$(printf '%s\n' "$paths" | grep . | docs)
echo "docs alone: $d" >&2
echo "docs=$d"
