# Latencies of b861c97776ae, 2026-12-24T10:00Z

Intel(R) Xeon(R) Processor @ 2.60GHz (model 106/6), 4 cores, Linux 6.18.44-fc-v5705; load 1.88 before, 1.31 after; 0.01% of the CPU time stolen; 6 rounds in 343 s.

## tlb10

| case | engine | min | p50 | p95 | p99 | samples | noise of p50 | first ever | budget (p50) |
|---|---|--:|--:|--:|--:|--:|--:|--:|---|
| sh_echo | interp | 566.0 | 604.4 | 644.7 | 700.6 | 2400 | 0.9% | 2,143 |  |
| python_print | interp | 223,057 | 226,578 | 233,768 | 235,194 | 120 | 0.8% | 256,086 |  |
| pg_boot | interp | 7,860,256 | 7,900,068 | 8,810,020 (max) | 8,810,020 (max) | 6 | 12.0% | 7,896,070 |  |
| clone | interp | 0.14 | 0.15 | 0.24 | 0.35 | 30000 | 24.1% | 0.52 | 1 us: met |
| wake_open | interp | 218.9 | 243.7 | 338.0 | 436.1 | 6000 | 16.4% | 640.4 | 1,000 us: met |
| wake_connect | interp | 6,564 | 6,976 | 11,398 | 13,730 | 1200 | 40.5% | 7,218 | 1,000 us: **missed**, 7.0x |
| warm_select | interp | 180.4 | 188.5 | 253.1 | 314.6 | 12000 | 15.9% | 375.5 | 100 us: **missed**, 1.9x |
| sh_echo | jit | 189.7 | 218.5 | 304.1 | 411.4 | 2400 | 6.5% | 3,278 |  |
| python_print | jit | 86,913 | 97,368 | 124,765 | 132,117 | 120 | 29.4% | 250,741 |  |
| pg_boot | jit | 4,210,350 | 4,784,609 | 5,067,384 (max) | 5,067,384 (max) | 6 | 18.9% | 4,538,403 |  |
| clone | jit | 0.14 | 0.15 | 0.19 | 0.31 | 30000 | 8.1% | 0.58 | 1 us: met |
| wake_open | jit | 98.1 | 113.5 | 175.7 | 219.8 | 6000 | 8.3% | 784.0 | 1,000 us: met |
| wake_connect | jit | 2,591 | 3,440 | 5,113 | 6,249 | 1200 | 60.1% | 5,372 | 1,000 us: **missed**, 3.4x |
| warm_select | jit | 43.9 | 49.4 | 108.4 | 140.1 | 12000 | 12.2% | 245.9 | 100 us: met |

## tlb12

| case | engine | min | p50 | p95 | p99 | samples | noise of p50 | first ever | budget (p50) |
|---|---|--:|--:|--:|--:|--:|--:|--:|---|
| sh_echo | interp | 567.6 | 610.5 | 672.9 | 845.4 | 2400 | 1.3% | 2,237 |  |
| python_print | interp | 220,439 | 224,796 | 234,404 | 242,706 | 120 | 2.1% | 257,591 |  |
| pg_boot | interp | 7,720,594 | 7,842,944 | 11,876,743 (max) | 11,876,743 (max) | 6 | 53.2% | 7,810,038 |  |
| clone | interp | 0.14 | 0.15 | 0.34 | 0.48 | 30000 | 124.6% | 0.47 | 1 us: met |
| wake_open | interp | 216.7 | 240.2 | 425.8 | 517.8 | 6000 | 70.5% | 616.7 | 1,000 us: met |
| wake_connect | interp | 6,598 | 7,023 | 13,995 | 14,626 | 1200 | 97.2% | 7,264 | 1,000 us: **missed**, 7.0x |
| warm_select | interp | 177.5 | 186.6 | 329.5 | 404.7 | 12000 | 68.9% | 394.4 | 100 us: **missed**, 1.9x |
| sh_echo | jit | 191.1 | 227.3 | 333.6 | 477.0 | 2400 | 12.3% | 3,386 |  |
| python_print | jit | 86,207 | 92,970 | 112,406 | 115,492 | 120 | 9.0% | 258,715 |  |
| pg_boot | jit | 4,145,148 | 4,318,482 | 4,357,438 (max) | 4,357,438 (max) | 6 | 4.9% | 4,312,498 |  |
| clone | jit | 0.14 | 0.15 | 0.20 | 0.28 | 30000 | 10.1% | 0.50 | 1 us: met |
| wake_open | jit | 93.8 | 113.4 | 179.8 | 236.9 | 6000 | 6.9% | 698.3 | 1,000 us: met |
| wake_connect | jit | 2,808 | 3,381 | 7,349 | 8,584 | 1200 | 80.2% | 5,378 | 1,000 us: **missed**, 3.4x |
| warm_select | jit | 39.0 | 44.0 | 167.9 | 239.1 | 12000 | 219.4% | 268.5 | 100 us: met |

Microseconds of wall time. Noise: spread of the rounds' medians. First ever: the first run of the case in a process, median over the processes; the shell's comes before anything was compiled.

## tlb12 against tlb10, interleaved

| case | engine | | ratio | allowed | |
|---|---|---|--:|--:|---|
| sh_echo | interp | p50 | 1.010 | 1.050 | same |
| sh_echo | interp | p95 | 1.044 | 1.300 | same |
| python_print | interp | p50 | 0.992 | 1.050 | same |
| python_print | interp | p95 | 1.003 | 1.100 | same |
| pg_boot | interp | p50 | 0.993 | 1.652 | same |
| clone | interp | p50 | 1.000 | 2.487 | same |
| clone | interp | p95 | 1.396 | 3.171 | same |
| wake_open | interp | p50 | 0.986 | 1.869 | same |
| wake_open | interp | p95 | 1.260 | 2.413 | same |
| wake_connect | interp | p50 | 1.007 | 2.377 | same |
| wake_connect | interp | p95 | 1.228 | 2.877 | same |
| warm_select | interp | p50 | 0.990 | 1.848 | same |
| warm_select | interp | p95 | 1.301 | 2.342 | same |
| sh_echo | jit | p50 | 1.040 | 1.188 | same |
| sh_echo | jit | p95 | 1.097 | 1.516 | same |
| python_print | jit | p50 | 0.955 | 1.383 | same |
| python_print | jit | p95 | 0.901 | 1.484 | same |
| pg_boot | jit | p50 | 0.903 | 1.238 | same |
| clone | jit | p50 | 1.007 | 1.181 | same |
| clone | jit | p95 | 1.010 | 1.667 | same |
| wake_open | jit | p50 | 0.999 | 1.152 | same |
| wake_open | jit | p95 | 1.024 | 1.191 | same |
| wake_connect | jit | p50 | 0.983 | 2.403 | same |
| wake_connect | jit | p95 | 1.437 | 3.238 | same |
| warm_select | jit | p50 | 0.890 | 3.316 | same |
| warm_select | jit | p95 | 1.549 | 3.032 | same |
