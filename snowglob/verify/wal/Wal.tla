------------------------------- MODULE Wal -------------------------------
(* A model of the log in crates/storage/src/wal.rs: segment write, witness,    *)
(* flush, acknowledgement, checkpoint, cutting the log, and recovery at start, *)
(* across crashes. One step here is one step of the code that others can see   *)
(* in the middle. It is a model, written by hand from the code: it finds       *)
(* faults in the design, and in the code only where the model is like it.      *)
(* See README.md for what is left out. Each name in Faults puts one mistake    *)
(* back; with Faults = {} all invariants must hold.                            *)
EXTENDS Integers, Sequences, FiniteSets, TLC
CONSTANTS Rec,       \* record values; the same value may be placed at several positions
          Seg,       \* segment names
          Session,   \* sessions that checkpoint
          Faults,    \* planted faults
          SegSize,   \* records after which a segment is cut
          None,      \* a model value: no record at a position
          MaxPos     \* the highest position the model asks about
ASSUME /\ Rec # {} /\ Seg # {} /\ Session # {}
       /\ SegSize \in Nat /\ SegSize > 0
       /\ None \notin Rec
       /\ MaxPos \in Nat /\ MaxPos > 0

(* The greatest element of a finite set of numbers, 0 for the empty set. *)
Max(S) == IF S = {} THEN 0 ELSE CHOOSE x \in S : \A y \in S : x >= y

(* What is at one position on the disk, and what the buffer holds.             *)
(* state: "none"      nothing was ever written here                            *)
(*         "written"   written, not confirmed by a flush; a crash may take it  *)
(*         "confirmed" a good flush says it stays                              *)
(*         "torn"      a crash cut the sector; the checksum refuses it on read *)
(* isMark: TRUE for the first record of a batch, which carries the batch's     *)
(*         MARK (wal.rs, `mark`): it repeats its position and is written only  *)
(*         after everything before it is durable. A start that finds one       *)
(*         behind damage knows that acknowledged records are missing, and not  *)
(*         just the end of a batch that a crash cut off. In the code the mark  *)
(*         is a record of its own before the batch; here it is a flag on the   *)
(*         first record, which takes no position of its own.                   *)
Cell == [val : Rec \cup {None},
         state : {"none", "written", "confirmed", "torn"},
         isMark : BOOLEAN]
Empty == [val |-> None, state |-> "none", isMark |-> FALSE]

VARIABLES
  \* --- in memory (State in wal.rs) ---
  buf,        \* Seq(Cell): placed, not yet given to the disk
  nextPos,    \* Nat: the next position (1-based); positions never restart
  durable,    \* Nat: everything up to here is confirmed on the disk
  ackedUpTo,  \* Nat: the newest position a client was told is durable
  history,    \* [Nat -> Rec \cup {None}]: what was placed at each position
  curSeg,     \* Seg: the segment the flusher writes to
  segBase,    \* [Seg -> Nat]: first position of a segment, 0: it does not exist
  \* --- on the disk ---
  disk,       \* [1..MaxPos -> Cell]: what each position holds
  witness,    \* Nat: how far the second witness (wal-end) says the log was durable
  witState,   \* "written" | "confirmed" | "torn": the witness file itself
  \* --- checkpoints (image.rs, keep.rs) ---
  ckptLsn,    \* [Session -> Nat]: what each session's last good checkpoint covers
  ckptPend,   \* [Session -> Nat]: the checkpoint being written, 0: none
  ckptState,  \* [Session -> "none" | "writing" | "confirmed" | "failed"]
  retired,    \* Nat: the log was cut before this; those positions are in checkpoints
  \* --- crash and recovery ---
  phase,      \* "run" | "crashed" | "recover"
  recovered,  \* Seq(Rec): what a start read from the log
  recEnd,     \* Nat: where the readable part ends
  recKnown,   \* Nat: everything up to here was acknowledged (marks, witness)
  recRefused  \* BOOLEAN: the start refuses: acknowledged records are missing
vars == <<buf, nextPos, durable, ackedUpTo, history, curSeg, segBase,
          disk, witness, witState, ckptLsn, ckptPend, ckptState, retired,
          phase, recovered, recEnd, recKnown, recRefused>>

Fault(x) == x \in Faults

(* A cell that a start can read: confirmed, or written and it survived the crash. *)
Readable(c) == c.state = "confirmed" \/ c.state = "written"

------------------------------------------------------------------------------
(* Placing a record (wal.rs, `put`). Appending only touches memory.            *)
(* The first record of a batch carries the MARK: it is written only after      *)
(* everything before it is durable, because the buffer was empty only once the *)
(* flusher had taken the batch before and flushed it.                          *)
Place(r) ==
  /\ phase = "run"
  /\ history[nextPos] = None               \* each position is used at most once
  /\ nextPos <= MaxPos                     \* bounds the model, not the code
  /\ history' = [history EXCEPT ![nextPos] = r]
  /\ buf' = Append(buf, [val |-> r, state |-> "written", isMark |-> (buf = <<>>)])
  /\ nextPos' = nextPos + 1
  /\ UNCHANGED <<durable, ackedUpTo, curSeg, segBase, disk, witness,
                 witState, ckptLsn, ckptPend, ckptState, retired, phase,
                 recovered, recEnd, recKnown, recRefused>>

------------------------------------------------------------------------------
(* Write a whole buffer to the disk, one position at a time, from `p`. *)
RECURSIVE WriteBuf(_, _, _)
WriteBuf(d, b, p) ==
  IF b = <<>> THEN d
  ELSE WriteBuf([d EXCEPT ![p] = Head(b)], Tail(b), p + 1)

(* The flusher (wal.rs, `flusher`): write the buffer to the disk and sync.     *)
(* The write puts every cell of the buffer at its position. The sync either    *)
(* confirms them all, and `durable` moves (FlushOK), or it fails and they      *)
(* stay "written": a crash may still take them back, and nothing is            *)
(* acknowledged meanwhile (FlushFails; wal.rs, `insist`: the same bytes go to  *)
(* a new segment until the sync works; here the retry is a later Flush).       *)
FlushOK ==
  /\ phase = "run"
  /\ buf # <<>>
  /\ LET start == nextPos - Len(buf)
         written == WriteBuf(disk, buf, start)
     IN
     \* A good sync confirms everything written so far, also what an earlier
     \* flush left as "written" (wal.rs, `insist`: the same bytes are written
     \* again until the sync works; here they are confirmed where they lie).
     /\ disk' = [p \in 1..MaxPos |->
                  IF p <= nextPos - 1 /\ written[p].state = "written"
                  THEN [written[p] EXCEPT !.state = "confirmed"]
                  ELSE written[p]]
     /\ durable' = nextPos - 1
  /\ buf' = <<>>
  /\ UNCHANGED <<nextPos, ackedUpTo, history, curSeg, segBase, witness,
                 witState, ckptLsn, ckptPend, ckptState, retired, phase,
                 recovered, recEnd, recKnown, recRefused>>

FlushFails ==
  /\ phase = "run"
  /\ buf # <<>>
  /\ disk' = WriteBuf(disk, buf, nextPos - Len(buf))
  /\ buf' = <<>>
  /\ UNCHANGED <<nextPos, durable, ackedUpTo, history, curSeg, segBase,
                 witness, witState, ckptLsn, ckptPend, ckptState, retired,
                 phase, recovered, recEnd, recKnown, recRefused>>

------------------------------------------------------------------------------
(* The second witness (wal.rs, `note`): how far the log was durable, noted     *)
(* in another file once nothing has been written for a moment, at a stop, and  *)
(* after the first batch of every file. A mark proves only what stands before  *)
(* it; the witness covers the last batch, behind which there is no mark.       *)
WriteWitness ==
  /\ phase = "run"
  /\ IF Fault("witnesslie")
     THEN /\ witness' = nextPos - 1       \* the fault: says more than was durable
          /\ witState' = "written"
     ELSE /\ witness' = durable
          /\ witState' = "written"
  /\ UNCHANGED <<buf, nextPos, durable, ackedUpTo, history, curSeg, segBase,
                 disk, ckptLsn, ckptPend, ckptState, retired, phase,
                 recovered, recEnd, recKnown, recRefused>>

(* The flush of the witness file. Until one succeeds, the name may not be on   *)
(* the disk (wal.rs: `dir_owed`).                                              *)
SyncWitness ==
  /\ phase = "run"
  /\ witState = "written"
  /\ witState' = "confirmed"
  /\ UNCHANGED <<buf, nextPos, durable, ackedUpTo, history, curSeg, segBase,
                 disk, witness, ckptLsn, ckptPend, ckptState, retired,
                 phase, recovered, recEnd, recKnown, recRefused>>

------------------------------------------------------------------------------
(* A new segment when the old one is full (wal.rs, `flusher`, `new_segment`).  *)
(* The witness of the new segment is written before anybody is told that it    *)
(* holds their records: without it a segment lost as a whole would look like   *)
(* the end of the log.                                                         *)
NewSegment ==
  /\ phase = "run"
  /\ nextPos - 1 - segBase[curSeg] >= SegSize
  /\ \E s \in Seg : segBase[s] = 0
     /\ segBase' = [segBase EXCEPT ![s] = nextPos]
     /\ curSeg' = s
     /\ witness' = durable
     /\ witState' = "written"
  /\ UNCHANGED <<buf, nextPos, durable, ackedUpTo, history, disk,
                 ckptLsn, ckptPend, ckptState, retired, phase, recovered,
                 recEnd, recKnown, recRefused>>

------------------------------------------------------------------------------
(* Acknowledgement (wal.rs, `commit`): a client is told that everything up to  *)
(* `durable` is on the disk. Never before (STORAGE_CONTRACT, A1).              *)
Ack ==
  /\ phase = "run"
  /\ durable > ackedUpTo
  /\ IF Fault("ackbeforeflush")
     THEN ackedUpTo' = nextPos - 1       \* the fault: acknowledged before the flush
     ELSE ackedUpTo' = durable
  /\ UNCHANGED <<buf, nextPos, durable, history, curSeg, segBase,
                 disk, witness, witState, ckptLsn, ckptPend, ckptState,
                 retired, phase, recovered, recEnd, recKnown, recRefused>>

------------------------------------------------------------------------------
(* A checkpoint (image.rs, keep.rs, `write_checkpoint`): the state of a        *)
(* session is written to an image file that covers everything up to `durable`. *)
(* The log must reach at least as far, or positions would be reused.           *)
StartCheckpoint(s) ==
  /\ phase = "run"
  /\ ckptPend[s] = 0
  /\ durable > ckptLsn[s]
  /\ ckptPend' = [ckptPend EXCEPT ![s] = durable]
  /\ ckptState' = [ckptState EXCEPT ![s] = "writing"]
  /\ UNCHANGED <<buf, nextPos, durable, ackedUpTo, history, curSeg, segBase,
                 disk, witness, witState, ckptLsn, retired, phase,
                 recovered, recEnd, recKnown, recRefused>>

(* The image file is written and flushed. It may fail; then what is in it does *)
(* not count, and the log keeps everything (keep.rs: `ck.spoilt`).             *)
FinishCheckpoint(s) ==
  /\ phase = "run"
  /\ ckptState[s] = "writing"
  /\ \/ /\ ckptLsn' = [ckptLsn EXCEPT ![s] = ckptPend[s]]
       /\ ckptState' = [ckptState EXCEPT ![s] = "confirmed"]
    \/ /\ ckptState' = [ckptState EXCEPT ![s] = "failed"]
       /\ UNCHANGED ckptLsn
  /\ ckptPend' = [ckptPend EXCEPT ![s] = 0]
  /\ UNCHANGED <<buf, nextPos, durable, ackedUpTo, history, curSeg, segBase,
                 disk, witness, witState, retired, phase, recovered,
                 recEnd, recKnown, recRefused>>

------------------------------------------------------------------------------
(* Cutting the log (wal.rs, `retire`; keep.rs, `cut`): positions before `lsn`  *)
(* are deleted, once every session's checkpoint covers them. A place is        *)
(* deleted only when no start that may still come can need it                  *)
(* (STORAGE_CONTRACT, F1).                                                     *)
Retire ==
  /\ phase = "run"
  /\ retired < durable
  /\ \E lsn \in (retired + 1)..durable :
     /\ \A s \in Session : ckptLsn[s] >= lsn
     /\ retired' = lsn
     /\ disk' = [p \in 1..MaxPos |-> IF p < lsn THEN Empty ELSE disk[p]]
  /\ UNCHANGED <<buf, nextPos, durable, ackedUpTo, history, curSeg, segBase,
                 witness, witState, ckptLsn, ckptPend, ckptState,
                 phase, recovered, recEnd, recKnown, recRefused>>
(* The fault: cuts before the checkpoints cover it. *)
RetireEarly ==
  /\ phase = "run"
  /\ Fault("retireearly")
  /\ retired < durable
  /\ retired' = durable
  /\ disk' = [p \in 1..MaxPos |-> IF p < durable THEN Empty ELSE disk[p]]
  /\ UNCHANGED <<buf, nextPos, durable, ackedUpTo, history, curSeg, segBase,
                 witness, witState, ckptLsn, ckptPend, ckptState,
                 phase, recovered, recEnd, recKnown, recRefused>>

------------------------------------------------------------------------------
(* What a crash may leave at one position: confirmed data stays; written data  *)
(* is there, as before, or torn.                                               *)
CrashCell(c) ==
  IF c.state = "confirmed" \/ c.state = "none" THEN {c}
  ELSE {c, Empty, [c EXCEPT !.state = "torn"]}

(* A crash (STORAGE_CONTRACT, "Crash"): the process is killed or the power     *)
(* fails, at any moment, also during a start, any number of times.             *)
(* What was confirmed by a flush stays. What was written and not confirmed is, *)
(* for each sector, there or as before, in any order; after a kill the next    *)
(* process sees it, though it may still go. A sector that was being written    *)
(* may be torn; the checksum refuses it on read.                               *)
(*                                                                             *)
(* Each sector is independent, so the crash changes one position at a time;    *)
(* every combination of outcomes is reached, as it would be at once.           *)
Crash ==
  /\ phase = "run"
  /\ phase' = "crashed"
  /\ \E p \in 1..MaxPos : \E c \in CrashCell(disk[p]) : disk' = [disk EXCEPT ![p] = c]
  /\ IF witState = "confirmed"
     THEN UNCHANGED <<witness, witState>>
     ELSE /\ witState' = "torn"
          /\ UNCHANGED witness
  /\ buf' = <<>>
  /\ UNCHANGED <<nextPos, durable, ackedUpTo, history, curSeg, segBase,
                 ckptLsn, ckptPend, ckptState, retired, recovered, recEnd,
                 recKnown, recRefused>>

(* The rest of the crash, while the system is down: each further position. *)
CrashMore ==
  /\ phase = "crashed"
  /\ \E p \in 1..MaxPos : \E c \in CrashCell(disk[p]) :
     /\ c # disk[p]
     /\ disk' = [disk EXCEPT ![p] = c]
  /\ UNCHANGED <<buf, nextPos, durable, ackedUpTo, history, curSeg, segBase,
                 witness, witState, ckptLsn, ckptPend, ckptState,
                 retired, phase, recovered, recEnd, recKnown, recRefused>>

------------------------------------------------------------------------------
(* Recovery at start (wal.rs, `read_inner`, `scan`): read the positions in     *)
(* order, take what is readable, and find how far the log can be read (`end`)  *)
(* and how far it was acknowledged (`known`). A start that finds a mark        *)
(* behind damage knows that acknowledged records are missing, and refuses      *)
(* (`whole`). What a start reads may be in the page cache and not on the disk; *)
(* so the last batch is written again (`settle`) before anything is built on   *)
(* it. Here: what is read is what the disk holds, nothing else.                *)
(*                                                                             *)
(* `end` is the longest prefix of readable positions from `retired + 1`.       *)
(* `known` is how far a mark or the second witness says all was acknowledged.  *)
Recover ==
  /\ phase = "crashed"
  /\ phase' = "recover"
  /\ \E end \in retired..(nextPos - 1) :
     \* Every position up to `end` is readable.
     /\ \A p \in (retired + 1)..end : Readable(disk[p])
     \* And either `end` is the last position, or the next one is not readable.
     /\ \/ end = nextPos - 1
        \/ ~Readable(disk[end + 1])
     /\ recEnd' = end
     \* What was read, in order.
     /\ recovered' = [i \in 1..(end - retired) |-> disk[retired + i].val]
     \* `known`: the last mark or the second witness says how far all was
     \* acknowledged. A mark behind damage means records are missing.
     /\ recKnown' = Max({end} \cup
                         {p \in (retired + 1)..end : disk[p].isMark} \cup
                             {IF witState = "confirmed" THEN witness ELSE 0})
     \* The start refuses if acknowledged records are missing (`whole`).
     /\ recRefused' = (recKnown' > end)
  /\ UNCHANGED <<buf, nextPos, durable, ackedUpTo, history, curSeg, segBase,
                 disk, witness, witState, ckptLsn, ckptPend,
                 ckptState, retired>>

(* The start goes on: what was read is written again (`settle`) before         *)
(* anything is built on it, so what a start showed is durable (C4). Here the   *)
(* in-memory state starts from what was recovered, and what was read is        *)
(* confirmed on the disk. A refused start changes nothing (C1, D1).            *)
Resume ==
  /\ phase = "recover"
  /\ ~recRefused
  /\ phase' = "run"
  /\ buf' = <<>>
  /\ nextPos' = recEnd + 1
  /\ durable' = recEnd
  /\ ackedUpTo' = recKnown               \* what was acknowledged stays acknowledged
  \* `settle`: what was read is written again and flushed, so it is durable.
  \* The fault `resumeearly` skips this: what was read may only be in the page
  \* cache, and a later crash takes it back (STORAGE_CONTRACT, C4).
  \* What lies beyond `recEnd` is not part of the log any more; it is cleared,
  \* as the code cuts the log at the end a start found (`open_after`).
  /\ IF Fault("resumeearly")
     THEN UNCHANGED disk
     ELSE disk' = [p \in 1..MaxPos |->
                    IF p > recEnd THEN Empty
                    ELSE IF p \in (retired + 1)..recEnd /\ Readable(disk[p])
                    THEN [disk[p] EXCEPT !.state = "confirmed"]
                    ELSE disk[p]]
  /\ \E s \in Seg : segBase[s] = 0
     /\ segBase' = [segBase EXCEPT ![s] = recEnd + 1]
     /\ curSeg' = s
  \* What was placed beyond `recEnd` was lost; its positions are free again.
  /\ history' = [p \in 1..MaxPos |-> IF p > recEnd THEN None ELSE history[p]]
  /\ UNCHANGED <<witness, witState, ckptLsn, ckptPend,
                 ckptState, retired, recovered, recEnd, recKnown, recRefused>>

(* A start that was refused may be tried again. *)
Retry ==
  /\ phase = "recover"
  /\ recRefused
  /\ phase' = "crashed"
  /\ UNCHANGED <<buf, nextPos, durable, ackedUpTo, history, curSeg, segBase,
                 disk, witness, witState, ckptLsn, ckptPend,
                 ckptState, retired, recovered, recEnd, recKnown, recRefused>>

------------------------------------------------------------------------------
Init ==
  /\ buf = <<>>
  /\ nextPos = 1
  /\ durable = 0
  /\ ackedUpTo = 0
  /\ history = [p \in 1..MaxPos |-> None]
  /\ curSeg = CHOOSE s \in Seg : TRUE
  /\ segBase = [s \in Seg |-> IF s = curSeg THEN 1 ELSE 0]
  /\ disk = [p \in 1..MaxPos |-> Empty]
  /\ witness = 0
  /\ witState = "written"
  /\ ckptLsn = [s \in Session |-> 0]
  /\ ckptPend = [s \in Session |-> 0]
  /\ ckptState = [s \in Session |-> "none"]
  /\ retired = 0
  /\ phase = "run"
  /\ recovered = <<>>
  /\ recEnd = 0
  /\ recKnown = 0
  /\ recRefused = FALSE

Next == \/ \E r \in Rec : Place(r)
        \/ FlushOK
        \/ FlushFails
        \/ WriteWitness
        \/ SyncWitness
        \/ NewSegment
        \/ Ack
        \/ \E s \in Session : StartCheckpoint(s)
        \/ \E s \in Session : FinishCheckpoint(s)
        \/ Retire
        \/ RetireEarly
        \/ Crash
        \/ CrashMore
        \/ Recover
        \/ Resume
        \/ Retry

Spec == Init /\ [][Next]_vars

------------------------------------------------------------------------------
(* What must hold.                                                             *)

(* 1. An acknowledged write is never lost (CONTRIBUTING, rule 3;               *)
(*    STORAGE_CONTRACT, A1). Everything a client was told is durable is either *)
(*    still on the disk in a confirmed cell, or covered by a checkpoint (it is *)
(*    before `retired`), or a start refuses: the loss is noticed, not silent   *)
(*    (D1). While the system runs, what was acknowledged is durable.           *)
NoLostAck ==
  \A p \in 1..ackedUpTo :
    p > retired =>
      \/ disk[p].state = "confirmed"
      \/ phase = "recover" /\ recRefused
      \/ phase = "crashed"

(* 2. Recovery never invents a record (STORAGE_CONTRACT, C5). What a start     *)
(*    reads was placed before, at the same place, in the same order: the       *)
(*    readable log is a prefix of what was placed, from `retired`.             *)
NoInvented ==
  phase = "recover" =>
    \A i \in 1..Len(recovered) :
      history[retired + i] # None /\ recovered[i] = history[retired + i]

(* 3. A failed checkpoint never loses the newest acknowledged state. While a   *)
(*    checkpoint of a session has failed and none newer has taken its place,   *)
(*    the log keeps everything that was acknowledged (keep.rs: the log is cut  *)
(*    only where every session's checkpoint covers it).                        *)
CheckpointSafe ==
  \A s \in Session :
    ckptState[s] = "failed" =>
      \A p \in 1..ackedUpTo :
        p > retired =>
          disk[p].state = "confirmed"

(* The witness never says more than was durable (wal.rs, `note`). *)
WitnessHonest ==
  witState = "confirmed" => witness <= durable

(* What was cut from the log is covered by every session's checkpoint          *)
(* (STORAGE_CONTRACT, F1: a place is deleted only when no start that may still *)
(* come can need it; keep.rs cuts only where every checkpoint covers it).      *)
RetireSafe ==
  \A s \in Session : ckptLsn[s] >= retired

(* Positions never restart: the next position only grows, and nothing is       *)
(* acknowledged beyond what is durable (wal.rs, module doc; STORAGE_CONTRACT,  *)
(* A1).                                                                        *)
Monotonic ==
  /\ nextPos >= 1
  /\ durable <= nextPos - 1
  /\ ackedUpTo <= durable

------------------------------------------------------------------------------
(* Bounds that keep the search small; they bound the model, not the code.      *)
Small ==
  /\ nextPos <= MaxPos
  /\ Cardinality({s \in Seg : segBase[s] > 0}) <= 3

====
