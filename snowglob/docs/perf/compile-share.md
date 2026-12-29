# Latencies of b16a1ec71626, 2026-12-24T10:29Z

**`compile_share` is the cause of the JIT regression of fab4f41.** `before` is its parent c9d16ab, `nolimit` is
b16a1ec with `compile_share: 0` in crates/jit/src/lib.rs and nothing else changed. The limit helps only the first
run in a new process (sh_echo, first ever). One of the three `nolimit` rounds was slow as a whole, hence its noise.

Intel(R) Xeon(R) Processor @ 2.60GHz (model 106/6), 4 cores, Linux 6.18.44-fc-v5705; load 1.89 before, 1.46 after; 0.05% of the CPU time stolen; 3 rounds in 103 s.

## before

| case | engine | min | p50 | p95 | p99 | samples | noise of p50 | first ever | budget (p50) |
|---|---|--:|--:|--:|--:|--:|--:|--:|---|
| sh_echo | jit | 192.3 | 239.7 | 343.8 | 443.9 | 600 | 2.0% | 3,207 |  |
| python_print | jit | 90,946 | 96,260 | 111,171 (coarse) | 113,508 (coarse) | 30 | 5.0% | 250,545 |  |
| pg_boot | jit | 4,308,617 | 4,474,956 | 6,554,657 (max) | 6,554,657 (max) | 3 | 50.2% | 4,474,956 |  |
| wake_open | jit | 98.6 | 124.3 | 198.9 | 257.0 | 1500 | 27.6% | 717.0 | 1,000 us: met |
| wake_connect | jit | 3,040 | 3,431 | 3,882 | 4,264 | 300 | 11.3% | 5,451 | 1,000 us: **missed**, 3.4x |
| warm_select | jit | 44.4 | 48.6 | 105.5 | 131.9 | 3000 | 3.3% | 241.8 | 100 us: met |

## fab4f41

| case | engine | min | p50 | p95 | p99 | samples | noise of p50 | first ever | budget (p50) |
|---|---|--:|--:|--:|--:|--:|--:|--:|---|
| sh_echo | jit | 343.9 | 387.1 | 502.0 | 985.2 | 600 | 4.6% | 2,444 |  |
| python_print | jit | 193,523 | 209,775 | 234,397 (coarse) | 245,327 (coarse) | 30 | 12.5% | 301,409 |  |
| pg_boot | jit | 7,803,646 | 8,009,950 | 8,489,501 (max) | 8,489,501 (max) | 3 | 8.6% | 8,009,950 |  |
| wake_open | jit | 226.5 | 252.1 | 331.3 | 446.8 | 1500 | 5.5% | 662.9 | 1,000 us: met |
| wake_connect | jit | 4,605 | 5,205 | 6,557 | 7,360 | 300 | 16.5% | 8,777 | 1,000 us: **missed**, 5.2x |
| warm_select | jit | 135.2 | 160.4 | 232.5 | 318.5 | 3000 | 15.8% | 417.7 | 100 us: **missed**, 1.6x |

## nolimit

| case | engine | min | p50 | p95 | p99 | samples | noise of p50 | first ever | budget (p50) |
|---|---|--:|--:|--:|--:|--:|--:|--:|---|
| sh_echo | jit | 192.9 | 208.3 | 258.1 | 309.9 | 600 | 3.1% | 2,697 |  |
| python_print | jit | 94,199 | 106,238 | 211,792 (coarse) | 213,491 (coarse) | 30 | 97.3% | 251,119 |  |
| pg_boot | jit | 3,967,496 | 4,302,504 | 8,548,751 (max) | 8,548,751 (max) | 3 | 106.5% | 4,302,504 |  |
| wake_open | jit | 97.1 | 122.5 | 296.8 | 358.2 | 1500 | 129.3% | 784.1 | 1,000 us: met |
| wake_connect | jit | 3,130 | 3,538 | 8,190 | 9,452 | 300 | 80.6% | 5,372 | 1,000 us: **missed**, 3.5x |
| warm_select | jit | 43.0 | 49.7 | 175.1 | 271.5 | 3000 | 76.4% | 262.9 | 100 us: met |

Microseconds of wall time. Noise: spread of the rounds' medians. First ever: the first run of the case in a process, median over the processes; the shell's comes before anything was compiled.

## fab4f41 against before, interleaved

| case | engine | | ratio | allowed | |
|---|---|---|--:|--:|---|
| sh_echo | jit | p50 | 1.615 | 1.066 | REGRESSION |
| sh_echo | jit | p95 | 1.460 | 1.410 | REGRESSION |
| python_print | jit | p50 | 2.179 | 1.175 | REGRESSION |
| pg_boot | jit | p50 | 1.790 | 1.588 | REGRESSION |
| wake_open | jit | p50 | 2.028 | 1.331 | REGRESSION |
| wake_open | jit | p95 | 1.666 | 1.349 | REGRESSION |
| wake_connect | jit | p50 | 1.517 | 1.278 | REGRESSION |
| wake_connect | jit | p95 | 1.689 | 1.442 | REGRESSION |
| warm_select | jit | p50 | 3.302 | 1.191 | REGRESSION |
| warm_select | jit | p95 | 2.204 | 1.338 | REGRESSION |

## nolimit against before, interleaved

| case | engine | | ratio | allowed | |
|---|---|---|--:|--:|---|
| sh_echo | jit | p50 | 0.869 | 1.051 | faster |
| sh_echo | jit | p95 | 0.751 | 1.140 | faster |
| python_print | jit | p50 | 1.104 | 2.024 | same |
| pg_boot | jit | p50 | 0.961 | 2.567 | same |
| wake_open | jit | p50 | 0.985 | 2.569 | same |
| wake_open | jit | p95 | 1.492 | 2.375 | same |
| wake_connect | jit | p50 | 1.031 | 1.919 | same |
| wake_connect | jit | p95 | 2.110 | 2.519 | same |
| warm_select | jit | p50 | 1.023 | 1.797 | same |
| warm_select | jit | p95 | 1.660 | 2.658 | same |

