# Whole CI jobs as forks of a prepared machine

Status: first round, 2026-12-24. Code: `mote/arch/cijob`, raw results in `mote/arch/cijob/results`. Lab code on a copy of the common base with five patches.
**All times are preliminary**: Xeon 2.1 GHz, 4 virtual CPUs shared with other work, 2 of them used. Each number is marked (m) measured here, (c) calculated or (s) from a source.

## The answer

**No, not as "your CI gets faster".** Set-up is a real part of CI jobs, but a prepared image already removes nearly all of it. What is left for a fork to win is small, and tests in mote run slower than natively.

1. **It loses on whole suites.** healthchecks, 1,806 tests: 56 s in a container of a prepared image, 70 s in a fork (m, n=6 each). 4 shards on 2 CPUs: 20 against 24 to 28 s (m, n=3). A quarter of Mastodon's suite in 4 shards: 105 against 121 to 191 s (m, n=4).
2. **It wins when few tests run in a program that starts slowly.** 78 Mastodon tests, commit changes only specs or JavaScript: 7.7 s from the image, **2.8 s** in a fork that already has the application loaded: 2.7x (m, n=6). 70 healthchecks tests: 4.7 against 3.2 s (m, n=20).
3. **That win is fragile.** If the commit changes the application's own code, only the packages can be loaded beforehand: 7.2 against 7.6 s, no gain (m, n=4). With a migration mote loses clearly: 16 against 26 s (m, n=2).
4. **Slow services help less than expected.** Elasticsearch takes 13 s to start natively. Mastodon's search job: 36 s from the image, 29 to 30 s in a fork, 17 to 19% less (m, n=6). The fork saves the start, but the tests then run slower. An Elasticsearch simply left running would do better still, at about 23 s (c).
5. **The clear win is data, not CI, and only against rivals without reflinks** (see step 4: Postgres 18 on XFS is as fast). A copy of a 1 GB Postgres database until the first answer: fork **0.10 s**; `create database ... template` with `file_copy` 0.62 s, by default 1.8 s; image 1.6 s; dump 12 s. The rivals write 1 GB per copy, the fork 3 MB (m).

**So:** do not build a CI product on this. Preview environments and tests that each need a large database of their own are the better use.

## Step 1: how much of a job is set-up?

Typically **15 to 45%**, so the idea did not die here. Long shards: 2 to 13%. Seconds from the start of the job to the first test, to the last test, and after; medians of n jobs, from public logs (s, read by `share.py`).

| Project, job | Set-up / tests / after | Set-up | n |
|---|--:|--:|--:|
| [mailman](https://gitlab.com/mailman/mailman) (Python), Postgres | 123 / 214 / 2 | 36% | 4 |
| mailman, MySQL | 123 / 381 / 1 | 25% | 4 |
| [hyperkitty](https://gitlab.com/mailman/hyperkitty) (Django) | 104 / 171 / 1 | 38% | 4 |
| [Alliance Auth](https://gitlab.com/allianceauth/allianceauth) (Django), core / MariaDB / all | 30/38/3, 44/473/8, 25/478/7 | 43%, 9%, 5% | 4 each |
| [OpenID conformance suite](https://gitlab.com/openid/conformance-suite) (Java), four jobs | 130/187/111 to 30/1393/2 | 30%, 18%, 13%, 2% | 4 each |
| [gitaly](https://gitlab.com/gitlab-org/gitaly) (Go) | 152 / 194 / 103 | 34% | 1 |
| [GitLab](https://gitlab.com/gitlab-org/gitlab) (Ruby), unit / integration / migration | 130/1397/6, 154/1297/9, 135/1676/6 | 8%, 11%, 7% | 1 each |
| GitLab, system / enterprise | 153/682/8, 145/199/7 | 30% (8 to 53), 41% (24 to 96) | 2, 6 |
| [Rails](https://buildkite.com/rails/rails/builds/140427), Active Record on Postgres / MySQL / SQLite | 31/149/2, 29/188/1, 13/72/1 | 15%, 13%, 18% | 4, 5, 3 |
| Rails, six other parts | 12 to 38 / 5 to 141 / 1 to 2 | 14 to 66% | 3 to 5 |

Two container-registry jobs (Go) and one GitLab job for jest (Node), read by hand: about 98% and 25% (s, single jobs). GitHub does not serve logs without login here, so there are **no timings from GitHub Actions**. For Mastodon and healthchecks only the definitions were read.

Much of this set-up is fetching images and caches. A warm runner saves that too, without mote.

## Step 2: two real projects

Same root file system, same Postgres 17 (`fsync=off`) on both sides. "Image": an overlay and fresh namespaces, so cheaper than Docker, which favours the rival. Time: from the request until the last job has ended, with the commit's changes applied. Median seconds (range), modes alternating.

| Job | From nothing, caches warm | Prepared image | mote, new process | mote, waiting process |
|---|--:|--:|--:|--:|
| healthchecks, 70 tests, 10 consecutive commits, n=20 | – | 4.7 (3.8 to 5.7) | 5.0 (4.1 to 7.1) | **3.2** (2.8 to 6.1) |
| healthchecks, all 1,796 or 1,806 tests, 3 commits, n=6 | 82 (72 to 96) ¹ | **56** (54 to 65) | 71 (64 to 75) | 70 (63 to 77) |
| the same in 4 shards, 1,113 tests ², n=3 | – | **20** (19 to 22) | 24 (23 to 24) | 28 (28 to 29) |
| Mastodon, 78 tests, 7 commits, n=14 | 14.0 (12.9 to 17.2) | 8.0 (6.7 to 17.7) | 9.8 (8.5 to 27.7) | **7.2** (2.6 to 26.4) |
| Mastodon, 1,869 tests in 4 shards, 2 commits, n=4 | – | **105** (98 to 121) | 121 (106 to 130) | 191 (145 to 204) |
| Mastodon, 17 search tests with Elasticsearch, 2 commits, n=6 | 40 (39 to 45), n=5 ³ | 36 (34 to 40) | 30 (28 to 32) | **29** (27 to 32) |

¹ From an earlier series, before patches 6 and 7; the image took 61 s in it. ² The shard list misses files that Django finds by itself. ³ From an earlier series; the image took 34.5 s in it.

By kind of commit, Mastodon, 78 tests, both rounds:

| The commit changes | Image | mote, waiting process |
|---|--:|--:|
| only specs, JavaScript, styles (3 commits) | 7.3 to 8.8 | **2.6 to 3.1**, application loaded |
| the application's Ruby code (2) | 6.7 to 8.3 | 7.0 to 8.1, only packages loaded |
| a migration (1) | **14.6, 17.6** | 26.4, 26.2 |
| one package (1) | **8.3, 9.0** | 12.3, 12.5: the waiting process is of no use |

**Results equal native ones** in every valid run: the same tests with the same outcomes, by digest. One Mastodon test in the 4 shards fails on both sides, because our image lacks video libraries.

**The other alternatives.**
* **Cache restore:** that is the column "from nothing". Unpacking Mastodon's packages takes 1.4 to 1.6 s, creating the database 4 to 5 s (m).
* **`docker compose` left running:** saves the start of the services, 0.11 s for Postgres and 0.02 s for Redis (m). So about the image's time for these two (c), and about 13 s less than the image with Elasticsearch (c), which would beat mote. It does not isolate jobs from each other. Not measured.
* **Native incremental work:** a waiting process also works natively. In one try it ran Mastodon specs as fast as a new one and saved the same loading time (m, n=1). It needs a fork server per language, and the database must be reset.

## Why there is so little to win

* In a prepared image, starting Postgres and Redis costs 0.13 s. The fork saves only that, and the loading of the program if a process waits.
* A fork takes 0.1 to 16 ms (m). It is never the bottleneck.
* The same tests take 15 to 25% longer in mote (m, compare "new process" with "image").

## What it costs

| | healthchecks | Mastodon | Mastodon and Elasticsearch |
|---|--:|--:|--:|
| Memory of the frozen machine | 1.1 GB | 2.4 GB | 2.8 to 3.1 GB |
| of it files of the image | 1.1 GB | 2.1 GB | most |
| Highest use | 1.6 GB | 3.9 GB, 4 shards | 4.2 GB, 1 job |
| Making it: load, start, freeze | about 5 s | 12 to 17 s | 28 to 45 s |

All (m). The whole image sits in memory; a container shares it through the page cache. **Two search jobs at once did not fit into the 5 GB allowed here**; two containers did, in 56 to 65 s. CPU time was not measured separately.

**How often it goes stale**, last 100 commits (s, `stale.sh`, public repositories): commits that change lock files or migrations.

| Mastodon | healthchecks | Discourse | Zulip | Saleor | Directus | Cal.com | Paperless-ngx | Gitea | Keycloak |
|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| 29 | 19 | 1 | 2 | 36 | 18 | 6 | 9 | 11 | 11 |

An image goes stale at the same commits. A process with the application loaded goes stale with nearly every change of code.

## Step 4: many copies of 1 GB

Postgres 17, pgbench, 7 million rows, 1,054 MB. Seconds from the request to the first answer, and to 100 changed rows. Answers equal everywhere (m).

| Way | First answer | Changed | Several at once, all done | Memory / disk each |
|---|--:|--:|--:|--:|
| **Fork**, n=10 | **0.10** (0.09 to 0.10) | 0.18 | 8 in 1.0 s | 3 MB / 0 |
| Template, `file_copy`, n=5 | 0.62 (0.55 to 0.89) | 0.64 | 3 in 2.0 s | – / 1,056 MB |
| Image, copied on write, n=5 | 1.6 (1.5 to 1.7) | 1.7 | 3 in 2.8 s | 52 / 1,074 MB |
| Template, default, n=5 | 1.8 (1.7 to 3.5) | 1.8 | 3 in 6.1 s | 87 / 1,050 MB |
| Dump, 2 jobs, n=3 | 12.1 (11.0 to 12.6) | 12.1 | 2 in 13.0 s | – / 1,100 MB |

The price: 2.1 GB of memory for the machine, 7 s to make it. The disk has no reflinks. With them (XFS, Btrfs, ZFS) the rivals should be much faster and share space; **measured afterwards, and the lead of a single database is gone:**

**Postgres 18 on XFS with reflinks** (`file_copy_method=clone`, `reflink.sh`, same machine, another run, all 4 CPUs, so compare roughly): first answer median **0.105 s** (0.089 to 0.77, n=10; two of ten waited for a checkpoint), 100 rows changed 0.16 s, 8 at once 0.78 s, about no disk space per copy.
So who has Postgres 18, such a file system and one server for all tests gets the same without us. What a fork still has: any version and any file system without root; the server itself is copied, so each test may change settings, roles, extensions or crash it; open connections and the application come along; the template may be in use.

## Defects found

| Patch | Without it | Test |
|---|---|---|
| 3-clock, 4-drift | from `arch/cicd`; a program in a fork lives 3 s in the past after 3 s | `test.sh`: 3,051 ms behind, with it 26; for 4-drift `arch/cicd/test.py` |
| 5-interfaces (new) | Java and Elasticsearch cannot ask for network interfaces | `test.sh`: 8 lines wrong, with it 0 |
| 6-holes (from `arch/density`, only the allocator) | freed memory is not used again: 4 Mastodon shards grew to 13.5 GB until the kernel ended the server | 255,999 pages touched for 4,000 in use, limit 16,000 |
| 7-room (new) | a long-lived process with scattered pages lost its whole map every half second: 47 s instead of 23 s for 220 tests | `room_for_scattered_pages` |

7-room matters to everyone who keeps warm processes in a machine: it should go into the common base, with 6-holes.

Still open:
* **4 waiting processes at once are slower than 4 new ones.** Part of the cause is known: they map about 12 times as many pages. Why is not understood.
* Java's native call-backs (JNA) crash in the machine. Not diagnosed; switched off on both sides.
* `db:migrate` takes far longer in the machine. Not looked into.

## Experiments

| # | Hypothesis | Result | Verdict |
|--:|---|---|---|
| 1 | Set-up is under 15% of CI jobs | 15 to 45% typically | wrong, went on |
| 2 | A fork beats a prepared image on whole suites | 56 against 70 s | no |
| 3 | Shards as forks beat containers | 20 against 24 to 28 s; 105 against 121 to 191 s | no |
| 4 | A waiting process makes small selections quick | 2.7x if the application did not change, else nothing | only then |
| 5 | A slow service is the big win | 17 to 19% | small |
| 6 | Several jobs with a slow service gain more | over 5 GB of memory | not answered |
| 7 | Dependency and migration commits are handled by applying them in the fork | correct, but slower than in the image | no gain |
| 8 | Many copies of large data | 6x the best rival tried, no disk | **yes** |

## Limits, and what was not tested

* Two projects, in Python and Ruby. No Node, Go or Java project was run, so nothing on warm compilers or build caches in memory, which may be a better case.
* Docker itself, `docker compose` and real CI runners were not measured. No quiet machine, no more than 2 CPUs, few rounds.
* A waiting process can quietly be wrong. Ours first ran the tests on SQLite, because it had started without the database settings, and all of them passed. Those numbers were thrown away, and the job now checks which database was used.
* My first image could not start Elasticsearch, because of lock files left in it. Fixed; those runs were thrown away too.
* The rows with 0.1 s in `results/es*.jsonl` are failed starts (no archive in the small root, or the memory limit), not results.

**Largest remaining risk:** the one clear win, data, may go away on a file system with reflinks. Test that first.

## Repeat

`mk.sh` builds, `test.sh WORK` checks the patches, `share.py` and `stale.sh` do step 1, `pull.py` and `links.sh` make a root, `bench.py` step 2, `copies.py` step 4. `prep` holds the scripts that start and freeze the machines (W: the work directory, H: this folder). The steps that filled the two roots were done by hand and are not kept.
