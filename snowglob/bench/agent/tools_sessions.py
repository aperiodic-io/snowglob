"""The set `tools`: is the score of `real` a matter of Python and busybox? The same kind of work with other programs, kept apart from the frozen set.
There are no rewinds here: only running programs is compared."""
GO = "export GOROOT=/usr/lib/go GOTOOLCHAIN=local GOTELEMETRY=off GOFLAGS=-mod=mod GOPROXY=off; cd /go; "
PATTERNS = ["def render", "def clean", "def get_queryset", "class .*Field\\(", "raise ValidationError"]


def grep(s):
    """22 searches in Django, half with GNU grep and half with ripgrep."""
    for p in PATTERNS:
        s.x("gnu grep", f"/bin/grep -IrnE '{p}' django | sort | head -20")
        s.x("ripgrep", f"rg -n '{p}' django | sort | head -20")
    for p in ["assertRaises", "TestCase", "slugify"]:
        s.x("gnu grep", f"/bin/grep -Irl '{p}' tests | wc -l")
        s.x("ripgrep", f"rg -l '{p}' tests | wc -l")
        s.x("git grep", f"git grep -l '{p}' | wc -l")
    s.x("ripgrep", "rg --files -g '*.py' | wc -l")
    s.x("gnu grep", "/bin/grep -Irn --include='*.txt' 'slugify' docs | sort | head -12")
    s.x("ripgrep", "rg -n -C 3 'def slugify' django | wc -l")


def web(s):
    """Install, compile, a failing test, the fix, compile and test again."""
    s.x("npm", "cd /web && npm ci --offline --cache /srv/npm --no-audit --no-fund 2>&1 | grep -c '^added'")
    s.x("git", "cd /web && git status --short | wc -l")
    s.x("tsc", "cd /web && npx tsc --version && npm run -s build; echo $?")
    t = "cd /web && npm run -s test 2>&1 | grep -E '^(Tests|Test Suites):'"
    s.x("jest", t)
    s.x("read", "cd /web && sed -n '1,9p' src/price.ts")
    s.x("edit", "cd /web && sed -i 's/units > x.from/units >= x.from/' src/price.ts && git diff --stat | tail -1")
    for _ in range(2):
        s.x("tsc", "cd /web && npm run -s build; echo $?")
        s.x("jest", t)
    s.x("node", "cd /web && node -e 'let s=0;for(let i=0;i<3e8;i++)s+=i%7;console.log(s)'")
    s.x("node", "cd /web && node -e 'const o=require(\"./dist/src/order\");console.log(o.best([{id:1,customer:\"x\",lines:[{sku:\"a\",units:2,cents:3}]}],1))'")


def go(s):
    """First build with an empty cache, a failing test, the fix, tests again, one with the program run."""
    s.x("go build", GO + "go build -o /tmp/app ./cmd/app; echo $?")
    t = GO + "go test ./... 2>&1 | grep -oE '^(ok|FAIL|---.*FAIL: [A-Za-z]+)' | sort | uniq"
    s.x("go test", t)
    s.x("read", "cd /go && sed -n '33,52p' store/store.go")
    s.x("edit", "cd /go && sed -i 's/return sum\\[names\\[i\\]\\] > sum\\[names\\[j\\]\\]/a, b := sum[names[i]], sum[names[j]]; return a > b || a == b \\&\\& names[i] < names[j]/' store/store.go && git diff --stat | tail -1")
    s.x("go build", GO + "gofmt -w store && go vet ./... && go build -o /tmp/app ./cmd/app; echo $?")
    s.x("go test", t)
    s.x("go run", "/tmp/app")
    s.x("go test", GO + "go test -count=1 ./store > /dev/null; echo $?")


WEIGHTS = {"grep": 1 / 3, "web": 1 / 3, "go": 1 / 3}
FULL = QUICK = {"grep": grep, "web": web, "go": go}
