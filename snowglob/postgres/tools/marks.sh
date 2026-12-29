#!/bin/bash
# marks.sh <riscv64 postgres binary>  ->  "offset name" lines for motecount's marks= file
set -euo pipefail
funcs='PostmasterMain ServerLoop BackendStartup postmaster_child_launch BackendMain BackendInitialize ProcessStartupPacket InitProcess BaseInit InitPostgres
PerformAuthentication ClientAuthentication CheckSCRAMAuth CheckSASLAuth load_hba load_ident RelationCacheInitialize RelationCacheInitializePhase2 RelationCacheInitializePhase3
load_relcache_init_file InitCatalogCachePhase2 process_settings InitializeSearchPath PostgresMain ReadyForQuery exec_simple_query pg_parse_query pg_analyze_and_rewrite_fixedparams
pg_plan_queries PortalRun finish_xact_command CommitTransaction RecordTransactionCommit XLogFlush XLogWrite XLogInsert issue_xlog_fsync proc_exit shmem_exit
CheckpointerMain BackgroundWriterMain WalWriterMain AutoVacLauncherMain AutoVacWorkerMain ApplyLauncherMain BackgroundWorkerMain StartupProcessMain
CreateCheckPoint BackgroundWriterMain BootstrapModeMain PostgresSingleUserMain SysLogger_Main WalSummarizerMain pgarch_main PgArchiverMain
load_libraries jit_compile_expr secure_open_server be_tls_init reload dsm_postmaster_startup pgstat_report_stat LaunchParallelWorkers MemoryContextDelete CreateSharedMemoryAndSemaphores'
base=$(riscv64-linux-gnu-readelf -lW "$1" | awk '$1=="LOAD" && /R E/ {print $3; exit}')
riscv64-linux-gnu-nm "$1" | awk -v base="$((base))" -v want="$funcs" '
  BEGIN { n = split(want, w, /[ \n]+/); for (i = 1; i <= n; i++) ok[w[i]] = 1 }
  $2 ~ /[tT]/ && ok[$3] { print $1, $3 }' | sort | while read -r va name; do printf '%x %s\n' $((0x$va - base)) "$name"; done
