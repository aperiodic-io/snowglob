#!/usr/bin/env bash
# Opt in to two hooks in this clone: `scripts/check.sh fast` before every git push, and the commit convention of AGENTS.md
# (`scripts/commit-msg.py`) for every commit message.
#   scripts/install-hooks.sh [--remove]        (skip one once with: git push --no-verify, git commit --no-verify)
set -euo pipefail
. "$(dirname "$0")/lib.sh"
hooks=$(git -C "$SNOWGLOB" rev-parse --path-format=absolute --git-path hooks)
mark="# installed by snowglob/scripts/install-hooks.sh"
for h in pre-push commit-msg; do
    if [ -e "$hooks/$h" ] && ! grep -qF "$mark" "$hooks/$h"; then
        echo "install-hooks: $hooks/$h exists and is not ours; add this line to it yourself:" >&2
        case $h in
            pre-push) echo "  \"\$(git rev-parse --show-toplevel)/snowglob/scripts/check.sh\" fast" >&2 ;;
            commit-msg) echo "  python3 -I \"\$(git rev-parse --show-toplevel)/snowglob/scripts/commit-msg.py\" \"\$1\"" >&2 ;;
        esac
        exit 1
    fi
done
if [ "${1:-}" = --remove ]; then
    rm -f "$hooks/pre-push" "$hooks/commit-msg"
    echo "removed $hooks/pre-push and $hooks/commit-msg"
    exit
fi
mkdir -p "$hooks"
cat > "$hooks/pre-push" << 'EOF'
#!/bin/sh
# installed by snowglob/scripts/install-hooks.sh
# git sets these for hooks, which would confuse git commands run by the tests.
top=$(git rev-parse --show-toplevel)
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_PREFIX
[ -x "$top/snowglob/scripts/check.sh" ] || exit 0
# The check covers the working tree, which may differ from the commits being pushed.
exec "$top/snowglob/scripts/check.sh" fast < /dev/null
EOF
cat > "$hooks/commit-msg" << 'EOF'
#!/bin/sh
# installed by snowglob/scripts/install-hooks.sh
top=$(git rev-parse --show-toplevel)
[ -f "$top/snowglob/scripts/commit-msg.py" ] || exit 0
exec python3 -I "$top/snowglob/scripts/commit-msg.py" "$1"
EOF
chmod +x "$hooks/pre-push" "$hooks/commit-msg"
echo "installed $hooks/pre-push and $hooks/commit-msg"
