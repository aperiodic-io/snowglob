# A model of the log's writes, checkpoints and recovery across crashes

[Wal.tla](Wal.tla) describes the protocol of `crates/storage/src/wal.rs`: segment write,
witness, flush, acknowledgement, checkpoint (image), cutting the log, and recovery at
start, across crashes as `docs/STORAGE_CONTRACT.md` describes them. TLC tries every order
of steps for small logs. **It is a model, written by hand from the code:** it finds faults
in the design, and in the code only where the model is like it.

**What must hold** in every state:

| Name | In words |
|---|---|
| `NoLostAck` | an acknowledged write is never lost: what a client was told is durable is still on the disk in a confirmed cell, or covered by a checkpoint, or a start refuses (the loss is noticed, not silent) |
| `NoInvented` | recovery never invents a record: what a start reads was placed before, at the same place, in the same order |
| `CheckpointSafe` | a failed checkpoint never loses the newest acknowledged state: while a session's checkpoint has failed, the log keeps everything that was acknowledged |
| `WitnessHonest` | the second witness (`wal-end`) never says more than was durable |
| `RetireSafe` | what was cut from the log is covered by every session's checkpoint (`STORAGE_CONTRACT`, F1) |
| `Monotonic` | positions never restart, and nothing is acknowledged beyond what is durable |

`run.py` takes about 40 seconds on 4 CPUs. First without a fault, then with four planted
ones, each of which must be found.

| Planted | Found by |
|---|---|
| a record is acknowledged before its flush (`ackbeforeflush`) | `NoLostAck`, `Monotonic` |
| the log is cut before every session's checkpoint covers it (`retireearly`) | `RetireSafe` |
| the second witness says more than was durable (`witnesslie`) | `WitnessHonest` |
| a start goes on without writing back what it read, `settle` (`resumeearly`) | `NoLostAck` |

**Searched, nothing violated.** Two records, two segments, one session, positions up to 5:

| Records | Segments | Sessions | Positions | States | Steps deep | |
|--:|--:|--:|--:|--:|--:|---|
| 2 | 2 | 1 | 5 | 3,840,701 | 24 | to the end, 31 s |
| 2 | 2 | 1 | 4 | 300,081 | 22 | to the end, 5 s (the size of the planted faults) |

The number of states changes by a few from run to run, as TLC treats values that are only
renamed as one. With three records or two sessions the search did not end in the time
tryed (33 million states and more); what lies beyond the table is open.

## What the model leaves out

* **The mark is a flag on the first record of a batch, not a record of its own.** In the
  code a MARK is a framed record before the batch (`mark`, `MARK_LEN`); here it takes no
  position of its own. What it proves is the same: everything before it was durable when
  it was written.
* **A failed flush leaves the bytes "written" where they lie, and a later good flush
  confirms them there.** In the code the same bytes go to a new segment that starts where
  the durable part ends (`insist`), again and again until that works; the old segment is
  abandoned. Here there is one disk, not one file per segment, so the retry confirms the
  bytes where they are. That a later flush proves nothing about what a failed flush wrote
  (PostgreSQL's fsync problem of 2018) is not modelled.
* **The crash changes one position at a time** (`Crash`, `CrashMore`), not all at once.
  Each sector is independent and every combination of outcomes is reached, as it would be
  at once; the intermediate states are themselves possible outcomes.
* **Damage** (bytes that were durable are different, unreadable, or as they were earlier)
  is not modelled, only crashes. `STORAGE_CONTRACT` D2 lists what damage together with a
  crash can take without anybody noticing; that list is not checked here.
* **Checkpoint files are not on the disk.** A checkpoint is a position per session
  (`ckptLsn`) that `FinishCheckpoint` sets or refuses; that the image file itself can be
  lost or torn is not modelled. `CheckpointSafe` checks what the log keeps while a
  checkpoint has failed, not what a lost image file would cost.
* **Segments are markers, not files.** `segBase` says where each segment begins; that a
  whole segment file can be lost is not modelled. The witness of a new segment is written
  in `NewSegment`, as the code does before anybody is told of the segment.
* **The page cache** is not modelled: what a start reads is what the disk holds. The code
  writes the last batch again (`settle`) because what it read may only be in the page
  cache; `Resume` confirms what was read, which is the same promise (C4).
* **Group commit, buffer bounds, the reserve, `my_turn`, `placed`:** how much waits in
  memory and who waits for whom. They decide when a batch is written, not what a crash
  can do to it.
* Numbers of records, segments, sessions and positions above those named. Positions are
  bounded by `MaxPos`; the search is exhaustive only below it.

**Approved** by somebody else, who also plants a fault that the author doesn't know: not
yet. The four planted faults above are the author's own.
