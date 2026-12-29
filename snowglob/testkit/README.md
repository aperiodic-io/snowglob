# snowglob testkit

Every test gets its own copy of a seeded Postgres, under a normal `DATABASE_URL`. Tests can commit, run migrations, drop tables and run in
parallel. The seed is built once for each version of your schema and then copied, by one of two backends:

| backend | needs | copies |
|---|---|---|
| `template` | `TESTKIT_PG_URL`, any Postgres from 13 on, with a user that may create databases | one database, with `CREATE DATABASE ... TEMPLATE` |
| `snowglob` | `SNOWGLOB_URL` and `SNOWGLOB_API_KEY` | the whole running server: roles, settings and extensions too |

With both set, `snowglob` is used; `TESTKIT_BACKEND` or the setting `backend` decides otherwise. **Which one?** A local Postgres with `fsync = off` is
faster for databases up to some 15 MB, snowglob for larger ones, unless the queries themselves are heavy. See [Measured](#measured).

## Settings

Three lines, in `snowglob-testkit.json`, in `pyproject.toml` (`[tool.snowglob-testkit]`, for Python and `with-fork`) or in `package.json` (`"snowglob-testkit"`, for
Node). A repository that uses both languages should take the first, which all of them read. They then share seeds.

```json
{
  "seed": "alembic upgrade head && python -m app.seed",
  "inputs": ["migrations/**", "app/seed.py"]
}
```

| setting | default | |
|---|---|---|
| `seed` | nothing: an empty database | Shell command, run in the directory of the file. It finds the database in the same variables as the tests |
| `inputs` | | Files that the seed depends on: names, directories, or patterns with `*`, `?`, `**`. If one changes, a new seed is built; going back finds the old one. **What is not listed goes unnoticed** |
| `scope` | `"test"` | pytest only, see below |
| `url` | `"postgresql://{user}:{password}@{host}:{port}/{database}"` | Format of the address, such as `postgresql+asyncpg://...` or with `?schema=public` |
| `env` | `["DATABASE_URL"]` | Variables that get it. `PGHOST`, `PGPORT`, `PGUSER`, `PGPASSWORD` and `PGDATABASE` are set as well |
| `project` | name of the directory | Seeds of one project count against `keep_seeds` |
| `keep_seeds` | 5 | Older seeds are deleted when a new one is built, unless used within the hour |
| `backend` | `"auto"` | |
| `image` | `"postgres:17-alpine"` | snowglob only |

## pytest

```sh
pip install -e 'snowglob/testkit/python[template]'        # nothing is published yet; for snowglob also: pip install -e snowglob/sdk/python
```

```python
def test_order(database_url):                          # a database for this test; DATABASE_URL names it as long as the test runs
    engine = create_engine(database_url)
```

| fixture | |
|---|---|
| `database_url` | the address |
| `db_fork` | the same database as an object: `url`, `host`, `port`, `user`, `password`, `database`, `format("postgresql+asyncpg://...")` |
| `worker_db_fork` | one database for the whole process, or for each worker of pytest-xdist |

**Applications that connect when they are imported** need `scope = "worker"`: each worker gets one database, and `DATABASE_URL` is set before
conftest.py is read. Tests of one worker then see each other's changes. In projects with settings, `DATABASE_URL` otherwise leads nowhere until a test asks for a
database, so a forgotten fixture cannot reach the database that your shell happens to name.

`--keep-db` keeps the databases of failed tests and prints their addresses. `--reseed-db` builds the seed again.

**Django** with pytest-django: put `from snowglob_testkit.django import django_db_setup, forked_db` into conftest.py. `django_db` works as always, on one fork per
worker and without running migrations. `forked_db` is a database for one test, with real commits. For `manage.py test`, also with `--parallel`, set
`TEST_RUNNER = "snowglob_testkit.django.ForkRunner"`. Only the default database is forked.

## Vitest and Jest

```sh
npm install --save-dev --install-links snowglob/testkit/js pg    # for snowglob also: npm run build in snowglob/sdk/typescript, and install it
```

```js
// vitest.config.js: a database for each test file, in DATABASE_URL before the file and its imports run
export default { test: { globalSetup: "snowglob-testkit/setup", setupFiles: "snowglob-testkit/vitest-file" } };

// or one for each test that asks, also for test.concurrent. Needs only globalSetup
import { test } from "snowglob-testkit/vitest";
test("order", async ({ db }) => { connect(db.url); });
```

```js
// jest.config.js: a database for each test file, in DATABASE_URL before the file and its imports run
module.exports = { globalSetup: "snowglob-testkit/setup", globalTeardown: "snowglob-testkit/teardown", testEnvironment: "snowglob-testkit/jest" };

// or one for each test, there before its beforeEach hooks: read DATABASE_URL inside the test
testEnvironmentOptions: { scope: "test" }              // for one file: /** @jest-environment-options {"scope": "test"} */
```

On top of another environment: `import { withFork } from "snowglob-testkit/jest"`, then `export default withFork(JsdomEnvironment)`. For other test runners,
`useFork({ beforeAll, beforeEach, afterEach, afterAll })` gives each test a database, and `Testkit.open()` is the same without a runner. The packages are ES
modules.

## Everything else: with-fork

```sh
with-fork -- go test ./...
with-fork --seed 'psql -f schema.sql' --inputs schema.sql -- cargo test
```

It comes with the Python package. The command gets one database, deleted when it ends. Its exit status is passed on (128 + number if a signal ended it; 125 if with-fork
itself failed), and signals are passed to it. `--keep` keeps the database. `--clean` deletes this project's seeds, all kept databases, and leftovers.

## When things go wrong

- **Seeds are published in one step**, by renaming or forking. A run killed while seeding leaves nothing that looks finished. Parallel workers build a
  seed once; the others wait.
- **Ctrl-C** and failures delete databases as usual. What a crash or `kill -9` leaves behind goes with the end of the run or the start of the next one. Databases of
  runs that are still going are recognized and left alone: on plain Postgres by a lock that each process holds, on any computer; on snowglob by process number and
  start time, and for other computers by a day without use.
- **A failing seed command** is shown once with the end of its output, not once for each test.
- Names: `tks_` seeds, `tkf_` forks, `tkb_` seeds being built, `tkk_` kept. Nothing else is ever deleted.

## Limits

- `template` copies one database. Roles, server settings and other databases are shared by all tests; settings from `ALTER DATABASE ... SET` and rights on
  the database itself are not copied.
- `template` seeds belong to the user in `TESTKIT_PG_URL`; other users build their own. Session advisory locks do not work through a pooler in transaction mode.
- On snowglob, Postgres runs without `fsync` and without JIT compilation of queries, on one virtual CPU.
- Without `globalSetup`, Node workers on snowglob may build the same seed several times; the first one wins.
- Tested on Linux with Python 3.13, Node 22, Postgres 16 and 17. The code for macOS (`ps` instead of `/proc`) has not been run.

## Measured

`bench.py`: fork, connect, one `UPDATE` with commit, drop. Median (90th percentile) in ms on a 4-core cloud VM, December 2026, one run. Plain Postgres 16 has its files
on a RAM disk and `fsync` off, the best case for it. Snowglob runs the stock image. "4 at once" is per copy, with four processes doing the same.

| | fork | connect | update | drop | all |
|---|--:|--:|--:|--:|--:|
| 10,000 rows, template (seed 0.1 s) | 7.8 (8.7) | 2.9 (3.2) | 1.9 (2.4) | 3.1 (3.5) | **16.0** (17.6) |
| the same, 4 at once | 8.9 (11.8) | 2.9 (4.4) | 1.7 (2.3) | 6.1 (15.6) | **21.5** (30.1) |
| 10,000 rows, snowglob (seed 0.6 s) | 1.5 (2.0) | 12.3 (13.1) | 8.4 (9.8) | 1.5 (1.8) | **24.0** (26.0) |
| the same, 4 at once | 1.4 (2.1) | 24.5 (36.4) | 18.5 (30.7) | 1.1 (1.8) | **47.0** (61.8) |
| 1,000,000 rows, template (seed 1.8 s) | 47.4 (55.0) | 3.8 (4.1) | 2.2 (2.8) | 8.8 (11.2) | **62.2** (71.0) |
| the same, 4 at once | 55.8 (63.2) | 3.5 (5.9) | 2.0 (3.5) | 15.8 (37.6) | **80.2** (106.3) |
| 1,000,000 rows, snowglob (seed 23.7 s) | 1.4 (1.6) | 11.9 (13.9) | 7.7 (9.1) | 1.2 (1.4) | **22.1** (25.9) |
| the same, 4 at once | 1.4 (2.3) | 26.8 (36.8) | 16.5 (24.3) | 1.1 (1.7) | **46.0** (59.7) |

- **A copy on snowglob costs the same whatever the size of the database**; a template costs more with every megabyte. The million rows are 87 MB. Interpolated, the two meet at
  about 15 MB, or 35 to 40 MB with four at once.
- **Queries and seeding are slower on snowglob**, a bulk load 13 times here. Tests that compute much lose what forking gains.
- **Turn `fsync` off on a Postgres that is only for tests**, and see the testkit switch to `STRATEGY FILE_COPY`. With `fsync` on and files on the VM's disk, the same steps took 39 ms for
  10,000 rows and 207 ms for a million; with four at once 96 and 800 ms.

## Files

`python/`, `js/` the packages · `examples/` SQLAlchemy with Alembic, Django, Prisma · `check.sh` all tests, on plain Postgres and a fake snowglob, or a real one ·
`devserver/` those servers · [API_NEEDS.md](API_NEEDS.md) what snowglob's API and SDKs should offer for this
