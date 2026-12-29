# Which popular programs do not run on the common base?

Report of worker **images** for [architecture.md](architecture.md). Code: `mote/arch/images/`; everything again with **`./all.sh`** there.
Numbers are **measured** unless marked. Host: 4 vCPUs of an Intel Xeon at 2.30 GHz (family 6, model 167), itself a VM, Linux 6.18, no KVM used. Ours and native alternate by round,
3 rounds each on 1 and 4 CPUs, medians. A job's slowest round is 1.12x its fastest (median), 1.4x for one job in ten, so differences below about 1.2x mean nothing.

## Answer

**Of 87 small real jobs in 24 popular images, 62 gave native's answer on the base as it was, and 84 do with eleven small patches and two steps of `ptrace`.** The jobs build, test and serve; the answer is exit code and output. One of the 84, httpd, differed once in 12 runs, by its own doing (see *Not quite as on Linux*).

1. **What failed was not rare**: Maven, Gradle, `python -m venv`, MongoDB, MariaDB, ASP.NET, `dotnet test`, a Java HTTP client, Jupyter, sshd, `apk add`, `go test -race`,
   AddressSanitizer, and simply `head` on Ubuntu 26.04. Almost all of it came from seven small differences to Linux, not from the design.
2. **Three jobs still fail**: gdb (`ptrace`), bubblewrap (namespaces), ThreadSanitizer for C (an address conflict).
   AddressSanitizer's leak check runs since the first step of [`ptrace`](arch-ptrace.md) and strace since the second; gdb is the third, namespaces come from the Chromium session.
3. **Speed: 1.27x native on 4 CPUs and 1.32x on 1 (medians); nine of ten jobs stay below 2.3x and 2.2x.** Above 2x are 9 jobs on 4 CPUs and 13 on 1.
   A system call costs about 2 us more than native and a page fault 15 to 19 us (*fitted*); together that explains most of it.
4. **A fork of the machine a job left behind, after the job ran again in it, holds 0.24 MB of its own** (median); 55 of 87 stay below 1 MB. The large ones write much: `npm ci` 351 MB, Gradle's daemon 241 MB.
5. **The same jobs run as an ordinary user** without any capability, under Docker's default seccomp profile (one round, 4 CPUs).

**State.** The eleven patches are in the common train since 7efc329, each with a check that fails without it. The table was measured on c27f094 (train 7) with them and the leak checks; the slow jobs again on f0463a5 (train 22), and strace only there.
Nothing in `mote/arch/base` or `mote/crates` was edited.

## The ten most important causes

Sorted by how much they matter for agent sandboxes and CI: how many people meet it, and whether the program stops or is only slower.

| # | Cause | Who meets it | State |
|---|---|---|---|
| 1 | **`/proc/self/exe` gave the newest name of a file, not the one that was started.** Ubuntu 26.04's coreutils are one file with 116 names, and each refuses to start under another's name | `head`, `tail` and most others on `ubuntu:26.04`, and with them the Maven and Gradle images, which are built on it | patched |
| 2 | **Addresses ended at 2^38**, Linux gives 2^47. Programs ask for places above that or reserve terabytes | MongoDB (tcmalloc), MariaDB (reserves 8 TiB), `go test -race`, AddressSanitizer | patched: layout as on Linux |
| 3 | **An IPv4 server saw an IPv6 address** when the client was a dual stack socket: `accept` wrote 28 bytes where 16 were expected | every ASP.NET server called by .NET's `HttpClient`, `dotnet test` | patched |
| 4 | **A non-blocking connect to a full queue gave `EAGAIN`.** Linux never says that for TCP | Java's `HttpClient` against a server with the usual queue of 50; any load test inside the sandbox | patched |
| 5 | **`listxattr` and its relatives had no amd64 number** | `python -m venv`, so nearly every Python project | patched |
| 6 | **inotify accepted watches and never sent an event** | `tail -f`, `inotifywait`, watch modes. Vite did not notice: it ran, but would not have reloaded | patched |
| 7 | **No way to ask for network interfaces**: neither netlink nor `SIOCGIFCONF` | Gradle, Jupyter, everything that calls `getifaddrs` | patched, read only |
| 8 | **No `ptrace`** | the leak check that AddressSanitizer does at every exit, so C and C++ test runs failed; gdb, strace, delve | **leak checks and strace patched** (`ptrace.patch`; not yet in the train); gdb and `strace -e inject=` open |
| 9 | **No namespaces** (`unshare`, `clone` with new ones, `setns`: EPERM) | bubblewrap; *argued, not run:* Bazel's sandbox, Docker inside, and coding agents that wrap their own commands in bubblewrap | **open** |
| 10 | **The price of a call, a fault and the one lock** | see *Slow* | open, known |

Smaller ones, patched: `linkat` of an `O_TMPFILE` file and a root that called itself tmpfs (`apk add`), `IP_OPTIONS` and `ttyname` of a new terminal (sshd).
Open and rarer: ThreadSanitizer for C and C++ needs the addresses 0x7200... and 0x7e80... to 0x8000..., where our stub and its control pages are.
Go's race detector uses others and works.

## Every job

*before*: the base without the patch, one round. *again*: the same work or a smaller part of it, on 4 CPUs, in a fork of the machine as the job left it; *fork MB*: what that fork wrote. Milliseconds.
*wrong*: ends like native but prints something else. Raw rounds: `mote/arch/images/results/rounds.csv`.

| image | job | before | result | native, 4 CPU | ours | x | native, 1 CPU | ours | x | again: native | ours | fork MB |
|---|---|---|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| alpine | apk_add | wrong | runs | 602 | 860 | 1.43 | 605 | 785 | 1.30 | 604 | 781 | 0.2 |
| alpine | musl_gcc | runs | runs | 374 | 729 | 1.95 | 315 | 684 | 2.17 | 332 | 754 | 0.9 |
| alpine | busybox | runs | runs | 487 | 610 | 1.25 | 462 | 592 | 1.28 | 2 | 4 | 0.0 |
| bun | bun_install | runs | runs | 194 | 85 | 0.44 | 122 | 87 | 0.71 | 70 | 127 | 0.2 |
| bun | bun_test | runs | runs | 27 | 24 | 0.90 | 13 | 22 | 1.69 | 11 | 25 | 0.0 |
| bun | bun_serve | runs | runs | 101 | 274 | 2.71 | 85 | 308 | 3.61 | 100 | 277 | 0.0 |
| debian | zlib_gcc | runs | runs | 1743 | 2481 | 1.42 | 4880 | 6275 | 1.29 | 682 | 787 | 1.5 |
| debian | lua_clang | runs | runs | 1602 | 1927 | 1.20 | 4193 | 5063 | 1.21 | 528 | 634 | 0.7 |
| debian | cmake_ninja | runs | runs | 5099 | 6470 | 1.27 | 15005 | 17187 | 1.15 | 3682 | 4098 | 5.4 |
| debian | git | runs | runs | 252 | 461 | 1.83 | 240 | 457 | 1.90 | 12 | 29 | 0.1 |
| debian | ripgrep | runs | runs | 292 | 773 | 2.64 | 673 | 1366 | 2.03 | 192 | 732 | 0.0 |
| debian | jq | runs | runs | 1410 | 1697 | 1.20 | 1418 | 1527 | 1.08 | 1400 | 1471 | 7.0 |
| debian | ffmpeg | runs | runs | 530 | 610 | 1.15 | 727 | 873 | 1.20 | 460 | 622 | 0.1 |
| debian | sqlite | runs | runs | 566 | 1653 | 2.92 | 587 | 1503 | 2.56 | 21 | 42 | 3.1 |
| debian | text | runs | runs | 3648 | 4575 | 1.25 | 8575 | 10664 | 1.24 | 3567 | 4631 | 58.0 |
| debian | apt_install | runs | runs | 3360 | 4611 | 1.37 | 3757 | 4808 | 1.28 | 1760 | 2372 | 0.0 |
| debian | watch | fails | runs | 1007 | 1015 | 1.01 | 1006 | 1016 | 1.01 | 1021 | 1017 | 0.0 |
| debian | tail_follow | fails | runs | 2005 | 2011 | 1.00 | 2004 | 2013 | 1.00 | 2005 | 2011 | 0.0 |
| debian | tls_curl | runs | runs | 388 | 439 | 1.13 | 418 | 475 | 1.14 | 17 | 30 | 0.8 |
| debian | ssh | fails | runs | 366 | 356 | 0.97 | 398 | 306 | 0.77 | 102 | 88 | 2.0 |
| debian | gdb | wrong | wrong | 81 | 74 | 0.91 | 65 | 73 | 1.11 | 62 | 82 | 0.0 |
| debian | strace | fails | runs | 14 | 18 | 1.22 | 7 | 15 | 2.29 | 13 | 17 | 0.0 |
| debian | tmux | runs | runs | 524 | 550 | 1.05 | 524 | 548 | 1.04 | 520 | 555 | 1.8 |
| debian | bwrap | fails | fails | 12 | 5 | 0.37 | 14 | 4 | 0.30 | 11 | 5 | 0.0 |
| debian | rsync | runs | runs | 362 | 857 | 2.37 | 340 | 868 | 2.55 | 365 | 936 | 146.3 |
| debian | asan | wrong | runs | 234 | 444 | 1.89 | 233 | 417 | 1.79 | 215 | 425 | 0.1 |
| debian | lsan | wrong | runs | 267 | 495 | 1.86 | 274 | 471 | 1.72 | 267 | 504 | 0.1 |
| deno | deno_test | runs | runs | 733 | 926 | 1.26 | 1104 | 1538 | 1.39 | 703 | 953 | 0.2 |
| deno | deno_serve | runs | runs | 269 | 413 | 1.54 | 280 | 450 | 1.61 | 258 | 441 | 0.2 |
| dotnet | dotnet_build | runs | runs | 3194 | 3758 | 1.18 | 2988 | 4760 | 1.59 | 2844 | 3900 | 0.3 |
| dotnet | dotnet_test | fails | runs | 1104 | 1496 | 1.36 | 1816 | 2240 | 1.23 | 1137 | 1678 | 0.0 |
| dotnet | aspnet | fails | runs | 426 | 458 | 1.08 | 443 | 502 | 1.13 | 374 | 575 | 0.0 |
| elixir | mix_test | runs | runs | 1352 | 1724 | 1.27 | 1121 | 1616 | 1.44 | 1233 | 1686 | 0.2 |
| golang | go_build | runs | runs | 11051 | 16201 | 1.47 | 30752 | 39261 | 1.28 | 518 | 869 | 19.8 |
| golang | go_test | runs | runs | 4794 | 6560 | 1.37 | 10532 | 13954 | 1.32 | 421 | 752 | 0.0 |
| golang | go_race | wrong | runs | 1688 | 1826 | 1.08 | 1811 | 2096 | 1.16 | 1518 | 1884 | 0.0 |
| golang | go_http | runs | runs | 448 | 647 | 1.44 | 271 | 528 | 1.95 | 429 | 610 | 0.0 |
| gradle | gradle | fails | runs | 6734 | 8134 | 1.21 | 12588 | 16311 | 1.30 | 4892 | 6612 | 0.9 |
| gradle | gradle_daemon | fails | runs | 7334 | 10082 | 1.37 | 17198 | 21484 | 1.25 | 1198 | 2179 | 240.7 |
| httpd | httpd | runs | wrong 1 of 12 | 928 | 1201 | 1.29 | 1602 | 2250 | 1.40 | 7 | 16 | 0.3 |
| java | javac | runs | runs | 689 | 905 | 1.31 | 1146 | 1293 | 1.13 | 664 | 874 | 0.0 |
| java | maven | fails | runs | 5148 | 5246 | 1.02 | 9912 | 9437 | 0.95 | 5050 | 4943 | 0.1 |
| java | java_http | hangs | runs | 2588 | 2078 | 0.80 | 3900 | 6236 | 1.60 | 2487 | 1972 | 0.0 |
| mariadb | mariadb | fails | runs | 2171 | 2288 | 1.05 | 1522 | 3187 | 2.09 | 26 | 40 | 1.4 |
| memcached | memcached | runs | runs | 382 | 341 | 0.89 | 243 | 343 | 1.41 | 398 | 341 | 1.5 |
| mongo | mongodb | fails | runs | 797 | 943 | 1.18 | 691 | 1069 | 1.55 | 340 | 529 | 18.7 |
| mysql | mysql | runs | runs | 3097 | 3146 | 1.02 | 3449 | 3095 | 0.90 | 11 | 32 | 3.8 |
| nginx | nginx | runs | runs | 738 | 1212 | 1.64 | 776 | 1597 | 2.06 | 10 | 21 | 0.4 |
| node | npm_ci | runs | runs | 3248 | 3895 | 1.20 | 2915 | 4100 | 1.41 | 3376 | 3877 | 350.6 |
| node | pnpm | runs | runs | 1240 | 1167 | 0.94 | 1522 | 1520 | 1.00 | 915 | 1273 | 1.6 |
| node | tsc | runs | runs | 420 | 612 | 1.46 | 547 | 627 | 1.15 | 292 | 497 | 0.2 |
| node | vite_build | runs | runs | 673 | 824 | 1.22 | 667 | 853 | 1.28 | 472 | 686 | 0.5 |
| node | vite_dev | wrong | runs | 691 | 778 | 1.12 | 717 | 801 | 1.12 | 664 | 748 | 0.0 |
| node | jest | runs | runs | 1175 | 1547 | 1.32 | 1454 | 1726 | 1.19 | 1012 | 1471 | 1.0 |
| node | eslint | runs | runs | 1262 | 1584 | 1.26 | 1478 | 1959 | 1.33 | 976 | 1405 | 0.0 |
| node | express | runs | runs | 671 | 1005 | 1.50 | 1214 | 1603 | 1.32 | 112 | 179 | 5.9 |
| node | esbuild | runs | runs | 837 | 1263 | 1.51 | 971 | 1376 | 1.42 | 726 | 1154 | 0.2 |
| node | next_build | runs | runs | 2704 | 7076 | 2.62 | 5883 | 8363 | 1.42 | 2701 | 6865 | 37.8 |
| node | workers | runs | runs | 503 | 642 | 1.28 | 821 | 994 | 1.21 | 444 | 639 | 0.0 |
| php | composer | runs | runs | 478 | 365 | 0.76 | 261 | 356 | 1.36 | 226 | 370 | 0.2 |
| php | phpunit | runs | runs | 161 | 234 | 1.45 | 157 | 218 | 1.39 | 148 | 248 | 0.0 |
| php | php_server | runs | runs | 1242 | 2056 | 1.66 | 1177 | 1985 | 1.69 | 19 | 41 | 0.6 |
| postgres | postgres | runs | runs | 1193 | 1959 | 1.64 | 1282 | 3030 | 2.36 | 26 | 47 | 8.2 |
| python | start | runs | runs | 99 | 133 | 1.34 | 85 | 113 | 1.34 | 94 | 125 | 0.0 |
| python | venv_pip | fails | runs | 3874 | 4470 | 1.15 | 4078 | 4421 | 1.08 | 3734 | 4709 | 88.5 |
| python | uv | runs | runs | 724 | 874 | 1.21 | 713 | 876 | 1.23 | 609 | 766 | 8.1 |
| python | science | runs | runs | 1896 | 2162 | 1.14 | 1587 | 1924 | 1.21 | 1618 | 1890 | 6.3 |
| python | pytest | runs | runs | 1093 | 1280 | 1.17 | 1030 | 1308 | 1.27 | 884 | 1039 | 5.4 |
| python | fastapi | runs | runs | 936 | 1094 | 1.17 | 999 | 1090 | 1.09 | 143 | 214 | 11.0 |
| python | django | runs | runs | 1116 | 1269 | 1.14 | 1033 | 1313 | 1.27 | 963 | 1231 | 0.3 |
| python | lint | runs | runs | 1992 | 2526 | 1.27 | 1937 | 2380 | 1.23 | 1840 | 2376 | 15.6 |
| python | jupyter | fails | runs | 1007 | 1247 | 1.24 | 922 | 1153 | 1.25 | 953 | 1130 | 0.0 |
| python | multiproc | fails | runs | 1439 | 627 | 0.44 | 1696 | 1153 | 0.68 | 1460 | 632 | 19.1 |
| redis | redis | runs | runs | 1065 | 2603 | 2.44 | 1043 | 2705 | 2.59 | 8 | 16 | 1.0 |
| ruby | bundle | runs | runs | 6749 | 9517 | 1.41 | 6809 | 9738 | 1.43 | 6391 | 9424 | 47.0 |
| ruby | rspec | runs | runs | 434 | 460 | 1.06 | 353 | 478 | 1.35 | 354 | 504 | 0.0 |
| ruby | puma | runs | runs | 915 | 1012 | 1.11 | 664 | 985 | 1.48 | 77 | 115 | 3.7 |
| rust | cargo_build | runs | runs | 10166 | 24968 | 2.46 | 25586 | 38553 | 1.51 | 501 | 847 | 79.7 |
| rust | cargo_test | runs | runs | 349 | 610 | 1.75 | 284 | 575 | 2.03 | 218 | 537 | 62.8 |
| rust | rust_tokio | runs | runs | 219 | 355 | 1.62 | 351 | 620 | 1.77 | 232 | 316 | 0.0 |
| ubuntu | apt_build | runs | runs | 4322 | 5722 | 1.32 | 4105 | 6011 | 1.46 | 32 | 66 | 0.0 |
| ubuntu | bash_script | runs | runs | 704 | 1636 | 2.32 | 644 | 1627 | 2.52 | 716 | 1674 | 0.0 |
| ubuntu | python3 | runs | runs | 106 | 95 | 0.89 | 80 | 95 | 1.19 | 78 | 95 | 0.0 |
| ubuntu | perl | runs | runs | 58 | 75 | 1.29 | 51 | 75 | 1.46 | 56 | 75 | 0.0 |
| ubuntu26 | coreutils | fails | runs | 474 | 1113 | 2.35 | 409 | 901 | 2.20 | 527 | 1197 | 12.5 |
| ubuntu26 | apt_build26 | fails | runs | 5056 | 6731 | 1.33 | 4658 | 6505 | 1.40 | 35 | 61 | 0.0 |
| debian | tsan | fails | fails | 102 | 79 | 0.78 | 71 | 81 | 1.14 | 102 | 79 | 0.1 |

### Not quite as on Linux

* **httpd**, on one CPU: `ab` counted 3 of 6,000 answers as failed in one of 12 runs. No answer was cut or wrong: Apache closed idle kept connections. It does that when all its workers are busy at the same moment
  (its log says so, and names exactly as many as a client of ours saw closed: 7 and 7 in two sets of 50 runs). It happens after a restart, when all 20 clients use up their 100 requests at once and connect again.
  Seen in 5 of 50 runs here, in 0 of 50 and 0 of 24 longer ones on Linux, and also without our patches. *Argued*: our threads run on in another order; a client must be able to bear it, but it is a difference.
* Where ours is faster, native waited: 300 connections at once meet a queue of 100 (`multiproc`) or 50 (`java_http`), Linux drops the first packet and sends it again after a second. We let them in at once.
  That is kinder than Linux, and a program that tests its own overload would see a difference.
* MariaDB's times mean little: native alone took 1.2 to 3.2 s.

## Slow

Least squares over all jobs that run, *fitted*: time beyond native = a · calls + b · faults + c · native. On 1 CPU a = 2.7 us, b = 15.4 us, c = 7 %, on 4 CPUs 1.7 us, 19.4 us and 0 %; the median error is 7 % and 11 %
of a job's time. It is a rough split: SQLite's calls cost 4 us each, more than the average, because each copies a page. All jobs above 2x on 4 or 1 CPUs in either measurement, 3 rounds each:

| job | x on 4 / 1, train 7 | **train 22** | calls | faults | why |
|---|--:|--:|--:|--:|---|
| sqlite | 2.92 / 2.56 | **2.64 / 2.63** | 261,000 | 500 | calls: 251,000 `pread` of one page, from a cache smaller than the file |
| bun_serve | 2.71 / 3.61 | **2.88 / 3.83** | 68,000 | 1,300 | calls: small HTTP answers over loopback; 17 % wait for the lock |
| ripgrep | 2.64 / 2.03 | **2.63 / 1.68** | 319,000 | 1,200 | calls: opens and reads 56,000 small files. **82 % of them wait for the one lock**, the most of all jobs. Answers in advance take away 200,000 stops, which helps on 1 CPU only |
| next_build | 2.62 / 1.42 | **2.31 / 1.44** | 67,000 | 82,000 | faults: threads that fill and give back memory; 3.6 s of mapping work over 4 CPUs |
| cargo_build | 2.46 / 1.51 | **2.54 / 1.49** | 247,000 | 401,000 | faults: rustc grows fresh memory on 4 CPUs at once; 11.8 s of mapping work over 4 CPUs |
| redis | 2.44 / 2.59 | **2.30 / 2.61** | 691,000 | 2,000 | calls; it changes its `epoll` set 300,000 times |
| rsync | 2.37 / 2.55 | **2.24 / 2.71** | 166,000 | 2,400 | calls: many small files |
| coreutils | 2.35 / 2.20 | **1.83 / 1.96** | 107,000 | 17,000 | both; answers in advance help |
| bash_script | 2.32 / 2.52 | **2.12 / 2.57** | 69,000 | 43,000 | faults: 1,200 processes, each mapped anew |
| musl_gcc | 1.95 / 2.17 | **2.20 / 2.30** | 85,000 | 6,600 | calls first: musl reads and writes in small pieces |
| cargo_test | 1.75 / 2.03 | **2.58 / 2.04** | 21,000 | 16,000 | faults |
| postgres | 1.64 / 2.36 | **1.71 / 2.26** | 217,000 | 40,000 | both |
| nginx | 1.64 / 2.06 | **1.60 / 1.99** | 308,000 | 3,300 | calls; 56 % wait for the lock on 4 CPUs |

**What would help, in this order** (*argued* from the table): cheaper faults for memory that grows on several CPUs at once (`cargo build`, Next.js), more reads without the one lock (ripgrep, nginx), cheaper calls (SQLite, Redis, Bun).

## Experiments

| # | Hypothesis | Measurement | Verdict |
|---|---|---|---|
| 1 | Allowing high addresses only to programs that ask is enough | Go's race detector, MongoDB and MariaDB run. AddressSanitizer does not: its shadow memory lies where we put the libraries | **not enough** |
| 2 | The whole layout as on Linux costs nothing, though the page maps get one level higher | 5 rounds, 4 jobs, 1 run and 1 fork each, against #1: 0.96x to 1.03x, memory equal | **taken**; AddressSanitizer runs |
| 3 | A list of watches is good enough for inotify | writing a file with 10,000 watched directories: 85 us, without any 15 us; found by inode instead: 11 us; native 1.2 us | list **dropped** |
| 4 | 16 pages ahead at a first write, not 4 | 3 rounds: `cargo build` 27.3 → 21.2 s, faults −24 %; Next build −6 % and −13 %; pytest −3 % and −12 %; bash +4 % and +1 %. **But forks of live servers grow**: Puma 2.8 → 6.1 MB, FastAPI 11 → 19, Redis 1.0 → 2.0 (one round) | **not taken**. Good for a machine that builds and is thrown away: a switch, the owner's choice |
| 5 | 256 pages ahead in long runs on top of #4 | `cargo build` 21.3 s, Next build 5.8 and 6.5 s against 6.5 and 6.3, pytest slower | no gain worth it |
| 6 | The first pass's times can be used | `Popen.wait(limit)` looks every 50 ms: native came out up to 50 ms too slow, which flattered us | **thrown away**, clock replaced, everything measured again |
| 7 | Equal output means that the job worked | **No, twice.** `tail_follow` printed nothing on both sides, because its limit was too short. Later `tsan` failed to compile on both sides, over a directory left by a test of ours, and counted as running | both repaired and measured again; the table now says *no test* where Linux itself fails or says nothing. No job does |

**The checks can fail.** `./test.sh` has a check for each fix: all 15 hold with the patches, none without them, and with the patches taken in order each takes some away (`results/steps.txt`). On Linux all hold.
The host has no IPv6, so the check for causes of kind 3 passes there without testing anything; that Linux gives 16 bytes is from its documentation.
What inotify tells for a list of small changes is compared with Linux line by line. For `ptrace` 26 protections are taken out one at a time, and each is noticed (`results/controls.txt`).
A second set of checks shows that a guest can neither map nor write above its own addresses.
**The base's own tests** at f0463a5 with both steps of `ptrace`: 137 pass, none fails, 2 have too few samples, the same as without the patch on this machine (`results/base-tests.txt`).

## What was and was not tested

* The images come from public registries without logging in. Docker Hub refused one (403) later on; it came from Google's public mirror of Docker Hub instead. Maven Central once answered "too many requests"; the Gradle job takes JUnit from an Ubuntu package instead.
* **Programs run without network.** Dependencies are fetched natively while the image is built; `npm ci`, `pip`, Bundler, `cargo` and Gradle then work from their caches. TLS and SSH were tested over loopback.
* Times were measured with the runner as root on the host. The confined processes are the same as in the run as an ordinary user; there only the image is read with one capability (`DAC_READ_SEARCH`), given up before the first of them starts.
* Jobs are small, 10 ms to 40 s. Databases ran for seconds, not hours; nothing here says that they are durable or stable under load. Desktop programs, GPUs and other architectures were not tried.
* MySQL, MariaDB and MongoDB ran on their own: no replication, no `io_uring` (the base has none; MariaDB falls back and says so).
* The network answers are fixed and read only: `lo`, `eth0`, no routes. `ip addr` would work, changing anything fails with EPERM (*argued*).
* A name change of a running program's file, or a chroot, makes `/proc/self/exe` fall back to the old way of finding a name.

## Largest remaining risk

**A guest can now make the host spend memory that nobody counts.** Page tables follow the addresses in use: 50,000 pages 1 GiB apart cost 238 MB of page tables in one confined process, for 195 MB of the guest's own;
2 MiB apart, which was always possible, 88 MB. The number of mappings per process limits it, the number of processes multiplies it. Before the patch is used for many tenants, page tables should count
towards a machine's limit, or the whole tenant should live in a memory cgroup that counts them.

Second: the 87 jobs show that programs *start and finish* as on Linux. Causes 1, 3 and 4 were all answers that were nearly right, and no program complained about the call itself. More of that kind is certain to exist;
comparing single calls with Linux finds them sooner than whole programs do.
