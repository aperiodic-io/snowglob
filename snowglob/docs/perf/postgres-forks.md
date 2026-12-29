# Latencies of 2bea3d8986d5, 2026-12-24T10:41Z

`current` has the JIT's compile limit (`compile_share: 5`), `nolimit` is the same commit with 0. Fork + new connection +
`SELECT 1`, JIT, p50: patched server 0.74 ms with the limit and 0.41 ms without, stock 5.0 and 3.3 ms. Without the limit
the patched p99 is 0.82 ms. CPU and wall time agree. fork50 warms up with `Shared::warm`, which the limit does not touch.

Intel(R) Xeon(R) Processor @ 2.60GHz (model 106/6), 4 cores, Linux 6.18.44-fc-v5705; load 1.94 before, 1.26 after; 0.02% of the CPU time stolen; 5 rounds in 693 s.

## current

| case | engine | min | p50 | p95 | p99 | samples | noise of p50 | first ever | budget (p50) |
|---|---|--:|--:|--:|--:|--:|--:|--:|---|
| pgfork_stock_trust_cpu | interp | 6,707 | 7,226 | 16,476 | 17,636 | 1000 | 124.1% | 7,753 |  |
| pgfork_stock_trust_wall | interp | 6,704 | 7,224 | 16,467 | 17,624 | 1000 | 124.0% | 7,748 | 1,000 us: **missed**, 7.2x |
| pgfork_stock_scram_cpu | interp | 8,854 | 9,507 | 20,625 | 23,080 | 1000 | 111.7% | 11,082 |  |
| pgfork_stock_scram_wall | interp | 8,852 | 9,504 | 20,619 | 23,071 | 1000 | 111.7% | 11,156 |  |
| pgfork_patched_trust_cpu | interp | 603.3 | 656.6 | 728.5 | 943.3 | 1000 | 2.4% | 1,433 |  |
| pgfork_patched_trust_wall | interp | 602.6 | 655.5 | 726.7 | 942.1 | 1000 | 2.4% | 1,429 | 1,000 us: met |
| pgfork_patched_scram_cpu | interp | 1,011 | 1,059 | 1,158 | 1,316 | 1000 | 1.6% | 2,707 |  |
| pgfork_patched_scram_wall | interp | 1,010 | 1,058 | 1,159 | 1,314 | 1000 | 1.7% | 2,704 |  |
| pgfork_stock_trust_cpu | jit | 4,399 | 5,024 | 8,645 | 13,071 | 1000 | 23.5% | 8,061 |  |
| pgfork_stock_trust_wall | jit | 4,397 | 5,021 | 8,662 | 13,061 | 1000 | 23.5% | 8,058 | 1,000 us: **missed**, 5.0x |
| pgfork_stock_scram_cpu | jit | 6,501 | 7,128 | 15,676 | 16,964 | 1000 | 106.3% | 7,781 |  |
| pgfork_stock_scram_wall | jit | 6,495 | 7,126 | 15,677 | 16,966 | 1000 | 106.2% | 7,778 |  |
| pgfork_patched_trust_cpu | jit | 641.5 | 741.3 | 1,037 | 1,470 | 1000 | 10.3% | 2,667 |  |
| pgfork_patched_trust_wall | jit | 640.3 | 739.7 | 1,039 | 1,479 | 1000 | 10.3% | 2,676 | 1,000 us: met |
| pgfork_patched_scram_cpu | jit | 1,039 | 1,152 | 1,468 | 1,759 | 1000 | 13.6% | 1,759 |  |
| pgfork_patched_scram_wall | jit | 1,038 | 1,151 | 1,466 | 1,757 | 1000 | 13.5% | 1,757 |  |
| fork50_all | jit | 1,377,425 | 1,399,553 | 1,495,599 (max) | 1,495,599 (max) | 5 | 8.4% | 1,399,553 |  |
| fork50_clone | jit | 0.59 | 0.69 | 0.78 (max) | 0.78 (max) | 5 | 27.0% | 0.69 |  |
| fork50_connected | jit | 4,382 | 5,409 | 6,274 | 9,059 | 250 | 10.4% | 4,788 |  |
| fork50_migrated | jit | 88,214 | 93,176 | 99,047 | 163,873 | 250 | 2.6% | 89,569 |  |
| fork50_tested | jit | 101,343 | 106,574 | 113,422 | 188,567 | 250 | 2.1% | 102,089 |  |
| fork50_all_patched | jit | 1,540,831 | 1,560,957 | 1,611,311 (max) | 1,611,311 (max) | 5 | 4.5% | 1,560,957 |  |
| fork50_clone_patched | jit | 0.72 | 0.76 | 0.78 (max) | 0.78 (max) | 5 | 7.5% | 0.76 |  |
| fork50_connected_patched | jit | 989.8 | 1,344 | 1,713 | 1,808 | 250 | 16.6% | 1,409 |  |
| fork50_migrated_patched | jit | 91,320 | 95,543 | 100,587 | 105,462 | 250 | 4.6% | 93,467 |  |
| fork50_tested_patched | jit | 115,219 | 119,621 | 125,013 | 130,899 | 250 | 4.0% | 117,181 |  |

## nolimit

| case | engine | min | p50 | p95 | p99 | samples | noise of p50 | first ever | budget (p50) |
|---|---|--:|--:|--:|--:|--:|--:|--:|---|
| pgfork_stock_trust_cpu | interp | 6,500 | 6,997 | 7,447 | 7,865 | 1000 | 7.9% | 7,686 |  |
| pgfork_stock_trust_wall | interp | 6,497 | 6,994 | 7,442 | 7,882 | 1000 | 8.0% | 7,680 | 1,000 us: **missed**, 7.0x |
| pgfork_stock_scram_cpu | interp | 8,713 | 9,224 | 12,936 | 17,785 | 1000 | 30.4% | 10,587 |  |
| pgfork_stock_scram_wall | interp | 8,710 | 9,223 | 12,926 | 18,022 | 1000 | 31.7% | 10,583 |  |
| pgfork_patched_trust_cpu | interp | 603.3 | 659.6 | 744.4 | 931.7 | 1000 | 3.7% | 1,396 |  |
| pgfork_patched_trust_wall | interp | 602.6 | 658.3 | 744.2 | 932.7 | 1000 | 3.7% | 1,393 | 1,000 us: met |
| pgfork_patched_scram_cpu | interp | 1,010 | 1,053 | 1,152 | 1,400 | 1000 | 3.1% | 2,691 |  |
| pgfork_patched_scram_wall | interp | 1,008 | 1,052 | 1,153 | 1,398 | 1000 | 3.2% | 2,688 |  |
| pgfork_stock_trust_cpu | jit | 2,715 | 3,331 | 3,752 | 4,089 | 1000 | 12.0% | 4,408 |  |
| pgfork_stock_trust_wall | jit | 2,713 | 3,329 | 3,748 | 4,088 | 1000 | 11.9% | 4,404 | 1,000 us: **missed**, 3.3x |
| pgfork_stock_scram_cpu | jit | 3,742 | 4,225 | 4,655 | 4,928 | 1000 | 5.8% | 4,895 |  |
| pgfork_stock_scram_wall | jit | 3,741 | 4,221 | 4,655 | 4,986 | 1000 | 5.9% | 4,891 |  |
| pgfork_patched_trust_cpu | jit | 346.4 | 412.6 | 574.3 | 770.5 | 1000 | 8.2% | 918.4 |  |
| pgfork_patched_trust_wall | jit | 345.2 | 411.0 | 573.3 | 824.5 | 1000 | 8.4% | 916.5 | 1,000 us: met |
| pgfork_patched_scram_cpu | jit | 521.9 | 606.5 | 784.9 | 930.5 | 1000 | 6.5% | 1,023 |  |
| pgfork_patched_scram_wall | jit | 520.5 | 605.0 | 785.3 | 929.6 | 1000 | 6.4% | 1,021 |  |
| fork50_all | jit | 1,359,852 | 1,379,920 | 1,413,322 (max) | 1,413,322 (max) | 5 | 3.9% | 1,379,920 |  |
| fork50_clone | jit | 0.67 | 0.68 | 0.99 (max) | 0.99 (max) | 5 | 48.0% | 0.68 |  |
| fork50_connected | jit | 4,124 | 5,445 | 6,040 | 8,501 | 250 | 9.3% | 4,733 |  |
| fork50_migrated | jit | 86,841 | 91,699 | 96,917 | 99,669 | 250 | 3.8% | 89,331 |  |
| fork50_tested | jit | 99,732 | 105,071 | 111,032 | 117,647 | 250 | 3.7% | 102,333 |  |
| fork50_all_patched | jit | 1,527,335 | 1,547,934 | 1,569,326 (max) | 1,569,326 (max) | 5 | 2.7% | 1,547,934 |  |
| fork50_clone_patched | jit | 0.64 | 0.64 | 0.74 (max) | 0.74 (max) | 5 | 17.0% | 0.64 |  |
| fork50_connected_patched | jit | 976.0 | 1,318 | 1,660 | 1,726 | 250 | 3.8% | 1,333 |  |
| fork50_migrated_patched | jit | 89,501 | 94,224 | 97,784 | 100,752 | 250 | 3.1% | 92,819 |  |
| fork50_tested_patched | jit | 113,483 | 118,084 | 122,134 | 124,296 | 250 | 2.8% | 116,614 |  |

Microseconds of wall time. Noise: spread of the rounds' medians. First ever: the first run of the case in a process, median over the processes; the shell's comes before anything was compiled.

## nolimit against current, interleaved

| case | engine | | ratio | allowed | |
|---|---|---|--:|--:|---|
| pgfork_stock_trust_cpu | interp | p50 | 0.968 | 2.320 | same |
| pgfork_stock_trust_cpu | interp | p95 | 0.452 | 2.459 | same |
| pgfork_stock_trust_wall | interp | p50 | 0.968 | 2.320 | same |
| pgfork_stock_trust_wall | interp | p95 | 0.452 | 2.468 | same |
| pgfork_stock_scram_cpu | interp | p50 | 0.970 | 2.421 | same |
| pgfork_stock_scram_cpu | interp | p95 | 0.627 | 3.213 | same |
| pgfork_stock_scram_wall | interp | p50 | 0.970 | 2.434 | same |
| pgfork_stock_scram_wall | interp | p95 | 0.627 | 3.236 | same |
| pgfork_patched_trust_cpu | interp | p50 | 1.005 | 1.061 | same |
| pgfork_patched_trust_cpu | interp | p95 | 1.022 | 1.271 | same |
| pgfork_patched_trust_wall | interp | p50 | 1.004 | 1.061 | same |
| pgfork_patched_trust_wall | interp | p95 | 1.024 | 1.269 | same |
| pgfork_patched_scram_cpu | interp | p50 | 0.994 | 1.050 | same |
| pgfork_patched_scram_cpu | interp | p95 | 0.994 | 1.181 | same |
| pgfork_patched_scram_wall | interp | p50 | 0.994 | 1.050 | same |
| pgfork_patched_scram_wall | interp | p95 | 0.995 | 1.186 | same |
| pgfork_stock_trust_cpu | jit | p50 | 0.663 | 1.355 | faster |
| pgfork_stock_trust_cpu | jit | p95 | 0.434 | 2.535 | same |
| pgfork_stock_trust_wall | jit | p50 | 0.663 | 1.355 | faster |
| pgfork_stock_trust_wall | jit | p95 | 0.433 | 2.528 | same |
| pgfork_stock_scram_cpu | jit | p50 | 0.593 | 2.122 | same |
| pgfork_stock_scram_cpu | jit | p95 | 0.297 | 2.370 | faster |
| pgfork_stock_scram_wall | jit | p50 | 0.592 | 2.121 | same |
| pgfork_stock_scram_wall | jit | p95 | 0.297 | 2.368 | faster |
| pgfork_patched_trust_cpu | jit | p50 | 0.557 | 1.185 | faster |
| pgfork_patched_trust_cpu | jit | p95 | 0.554 | 1.339 | faster |
| pgfork_patched_trust_wall | jit | p50 | 0.556 | 1.187 | faster |
| pgfork_patched_trust_wall | jit | p95 | 0.552 | 1.339 | faster |
| pgfork_patched_scram_cpu | jit | p50 | 0.526 | 1.200 | faster |
| pgfork_patched_scram_cpu | jit | p95 | 0.535 | 1.395 | faster |
| pgfork_patched_scram_wall | jit | p50 | 0.526 | 1.200 | faster |
| pgfork_patched_scram_wall | jit | p95 | 0.536 | 1.395 | faster |
| fork50_all | jit | p50 | 0.986 | 1.123 | same |
| fork50_clone | jit | p50 | 0.981 | 1.750 | same |
| fork50_connected | jit | p50 | 1.007 | 1.197 | same |
| fork50_connected | jit | p95 | 0.963 | 1.604 | same |
| fork50_migrated | jit | p50 | 0.984 | 1.064 | same |
| fork50_migrated | jit | p95 | 0.978 | 1.762 | same |
| fork50_tested | jit | p50 | 0.986 | 1.058 | same |
| fork50_tested | jit | p95 | 0.979 | 1.806 | same |
| fork50_all_patched | jit | p50 | 0.992 | 1.072 | same |
| fork50_clone_patched | jit | p50 | 0.847 | 1.245 | same |
| fork50_connected_patched | jit | p50 | 0.981 | 1.205 | same |
| fork50_connected_patched | jit | p95 | 0.969 | 1.102 | same |
| fork50_migrated_patched | jit | p50 | 0.986 | 1.077 | same |
| fork50_migrated_patched | jit | p95 | 0.972 | 1.132 | same |
| fork50_tested_patched | jit | p50 | 0.987 | 1.068 | same |
| fork50_tested_patched | jit | p95 | 0.977 | 1.108 | same |

