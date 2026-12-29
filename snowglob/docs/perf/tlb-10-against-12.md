# Latencies of 578832cef484, 2026-12-24T10:13Z

**Recommendation: keep TLB_BITS at 10.** No case differs from 12 beyond noise, here and in the run on the
older code (tlb-10-against-12-older-code.md; two git commands ran during that one). 12 takes four times the memory.
The JIT was limited by `compile_share` here; in the older run it was not.

Intel(R) Xeon(R) Processor @ 2.60GHz (model 106/6), 4 cores, Linux 6.18.44-fc-v5705; load 1.01 before, 1.24 after; 0.03% of the CPU time stolen; 6 rounds in 652 s.

## tlb10

| case | engine | min | p50 | p95 | p99 | samples | noise of p50 | first ever | budget (p50) |
|---|---|--:|--:|--:|--:|--:|--:|--:|---|
| fork50_all | jit | 1,398,474 | 1,460,116 | 1,577,885 (max) | 1,577,885 (max) | 6 | 12.3% | 1,454,916 |  |
| fork50_clone | jit | 0.64 | 0.76 | 0.90 (max) | 0.90 (max) | 6 | 36.8% | 0.71 |  |
| fork50_connected | jit | 4,113 | 5,821 | 6,622 | 8,206 | 300 | 13.8% | 5,319 |  |
| fork50_migrated | jit | 89,979 | 97,369 | 111,609 | 150,960 | 300 | 12.9% | 93,328 |  |
| fork50_tested | jit | 102,967 | 111,889 | 127,412 | 171,217 | 300 | 12.0% | 107,083 |  |
| sh_echo | interp | 564.2 | 606.3 | 716.4 | 854.7 | 2400 | 4.0% | 2,205 |  |
| python_print | interp | 223,408 | 229,944 | 407,070 | 429,617 | 120 | 60.8% | 257,040 |  |
| pg_boot | interp | 7,872,041 | 9,668,611 | 14,002,839 (max) | 14,002,839 (max) | 6 | 69.5% | 8,824,497 |  |
| clone | interp | 0.16 | 0.21 | 0.40 | 0.53 | 30000 | 26.9% | 0.98 | 1 us: met |
| wake_open | interp | 219.1 | 297.1 | 510.9 | 611.3 | 6000 | 55.1% | 1,192 | 1,000 us: met |
| wake_connect | interp | 6,614 | 9,229 | 14,210 | 15,560 | 1200 | 33.7% | 9,217 | 1,000 us: **missed**, 9.2x |
| warm_select | interp | 179.3 | 208.7 | 365.7 | 475.5 | 12000 | 20.5% | 554.5 | 100 us: **missed**, 2.1x |
| sh_echo | jit | 344.1 | 382.7 | 440.8 | 625.3 | 2400 | 3.1% | 2,435 |  |
| python_print | jit | 189,106 | 206,015 | 241,599 | 282,830 | 120 | 13.3% | 300,670 |  |
| pg_boot | jit | 7,552,769 | 8,830,311 | 10,693,398 (max) | 10,693,398 (max) | 6 | 36.7% | 8,555,744 |  |
| clone | jit | 0.16 | 0.17 | 0.27 | 0.36 | 30000 | 16.6% | 0.66 | 1 us: met |
| wake_open | jit | 223.1 | 253.5 | 332.5 | 420.6 | 6000 | 3.5% | 814.0 | 1,000 us: met |
| wake_connect | jit | 4,271 | 4,975 | 5,937 | 7,064 | 1200 | 15.8% | 7,514 | 1,000 us: **missed**, 5.0x |
| warm_select | jit | 123.4 | 149.4 | 233.2 | 326.0 | 12000 | 11.4% | 538.9 | 100 us: **missed**, 1.5x |

## tlb12

| case | engine | min | p50 | p95 | p99 | samples | noise of p50 | first ever | budget (p50) |
|---|---|--:|--:|--:|--:|--:|--:|--:|---|
| fork50_all | jit | 1,402,581 | 1,461,306 | 1,712,408 (max) | 1,712,408 (max) | 6 | 21.4% | 1,450,801 |  |
| fork50_clone | jit | 0.65 | 0.70 | 1.35 (max) | 1.35 (max) | 6 | 102.3% | 0.69 |  |
| fork50_connected | jit | 4,481 | 5,825 | 7,267 | 8,956 | 300 | 6.4% | 5,592 |  |
| fork50_migrated | jit | 89,246 | 96,517 | 112,414 | 161,522 | 300 | 13.7% | 95,570 |  |
| fork50_tested | jit | 102,476 | 110,157 | 128,006 | 186,638 | 300 | 13.7% | 109,139 |  |
| sh_echo | interp | 569.0 | 614.9 | 1,008 | 1,228 | 2400 | 14.8% | 2,239 |  |
| python_print | interp | 221,127 | 228,350 | 432,311 | 443,755 | 120 | 72.1% | 257,622 |  |
| pg_boot | interp | 7,788,325 | 11,240,923 | 13,671,316 (max) | 13,671,316 (max) | 6 | 61.1% | 9,620,925 |  |
| clone | interp | 0.16 | 0.17 | 0.27 | 0.40 | 30000 | 42.2% | 0.60 | 1 us: met |
| wake_open | interp | 215.0 | 260.3 | 525.2 | 629.3 | 6000 | 89.5% | 614.1 | 1,000 us: met |
| wake_connect | interp | 6,660 | 7,182 | 14,670 | 15,790 | 1200 | 92.1% | 7,425 | 1,000 us: **missed**, 7.2x |
| warm_select | interp | 176.8 | 195.8 | 368.8 | 452.2 | 12000 | 62.3% | 448.8 | 100 us: **missed**, 2.0x |
| sh_echo | jit | 344.9 | 383.1 | 445.0 | 632.1 | 2400 | 5.2% | 2,439 |  |
| python_print | jit | 187,842 | 207,609 | 238,579 | 288,698 | 120 | 15.1% | 280,199 |  |
| pg_boot | jit | 7,627,990 | 8,048,345 | 8,482,624 (max) | 8,482,624 (max) | 6 | 10.6% | 8,043,858 |  |
| clone | jit | 0.16 | 0.17 | 0.25 | 0.32 | 30000 | 25.8% | 0.51 | 1 us: met |
| wake_open | jit | 221.4 | 257.7 | 446.6 | 663.5 | 6000 | 46.3% | 780.4 | 1,000 us: met |
| wake_connect | jit | 4,250 | 5,150 | 6,154 | 7,226 | 1200 | 15.9% | 7,920 | 1,000 us: **missed**, 5.2x |
| warm_select | jit | 104.7 | 135.3 | 206.0 | 274.5 | 12000 | 23.9% | 482.8 | 100 us: **missed**, 1.4x |

Microseconds of wall time. Noise: spread of the rounds' medians. First ever: the first run of the case in a process, median over the processes; the shell's comes before anything was compiled.

## tlb12 against tlb10, interleaved

| case | engine | | ratio | allowed | |
|---|---|---|--:|--:|---|
| sh_echo | interp | p50 | 1.014 | 1.188 | same |
| sh_echo | interp | p95 | 1.407 | 2.134 | same |
| python_print | interp | p50 | 0.993 | 2.328 | same |
| python_print | interp | p95 | 1.062 | 2.932 | same |
| pg_boot | interp | p50 | 1.163 | 2.306 | same |
| clone | interp | p50 | 0.800 | 1.691 | same |
| clone | interp | p95 | 0.687 | 2.528 | same |
| wake_open | interp | p50 | 0.876 | 2.446 | same |
| wake_open | interp | p95 | 1.028 | 2.792 | same |
| wake_connect | interp | p50 | 0.778 | 2.258 | same |
| wake_connect | interp | p95 | 1.032 | 2.717 | same |
| warm_select | interp | p50 | 0.938 | 1.827 | same |
| warm_select | interp | p95 | 1.009 | 2.443 | same |
| fork50_all | jit | p50 | 1.001 | 1.337 | same |
| fork50_clone | jit | p50 | 0.918 | 2.391 | same |
| fork50_connected | jit | p50 | 1.001 | 1.202 | same |
| fork50_connected | jit | p95 | 1.097 | 1.591 | same |
| fork50_migrated | jit | p50 | 0.991 | 1.266 | same |
| fork50_migrated | jit | p95 | 1.007 | 2.183 | same |
| fork50_tested | jit | p50 | 0.985 | 1.257 | same |
| fork50_tested | jit | p95 | 1.005 | 2.183 | same |
| sh_echo | jit | p50 | 1.001 | 1.083 | same |
| sh_echo | jit | p95 | 1.010 | 1.364 | same |
| python_print | jit | p50 | 1.008 | 1.285 | same |
| python_print | jit | p95 | 0.987 | 1.569 | same |
| pg_boot | jit | p50 | 0.911 | 1.473 | same |
| clone | jit | p50 | 0.960 | 1.424 | same |
| clone | jit | p95 | 0.916 | 1.586 | same |
| wake_open | jit | p50 | 1.017 | 1.497 | same |
| wake_open | jit | p95 | 1.343 | 2.228 | same |
| wake_connect | jit | p50 | 1.035 | 1.316 | same |
| wake_connect | jit | p95 | 1.037 | 1.520 | same |
| warm_select | jit | p50 | 0.905 | 1.354 | same |
| warm_select | jit | p95 | 0.883 | 1.646 | same |
