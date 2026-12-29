------------------------------- MODULE Trace -------------------------------
(* Does the model go the way that our kernel went? trace.py turns what a run of the real kernel wrote down (PK_PAGES) into T,  *)
(* a list of steps with what each CPU held afterwards. Each step must be possible here, all invariants of Pages must hold on   *)
(* the way, and at the end of each section under the lock the model must have the same page map and the same translations.     *)
EXTENDS Pages, TraceData
VARIABLES i, going    \* the next step; CPUs that have waited for the others and are about to give up what they kept
tvars == <<vars, i, going>>

(* Steps of the code that the model doesn't have. Each only takes something away, or (`store`) joins a write fault with it.
   What they do is looked at here, on the way of this run; nobody has searched all orders of them. *)
Same0 == UNCHANGED <<who, ghost, stub, queue, host, ranfor, idle, place, lock, pc, cur, run, need, nlimbo, attn, child, left>>
Forget(s, p, own, conf) ==
  /\ tlb' = IF own THEN [tlb EXCEPT ![s][p] = No] ELSE tlb
  /\ shadow' = IF conf THEN [shadow EXCEPT ![s][p] = No] ELSE shadow
  /\ ops' = IF conf /\ shadow[s][p] # No THEN [ops EXCEPT ![s] = Append(@, <<"un", p>>)] ELSE ops
  /\ UNCHANGED <<node, leaf, data, limbo>> /\ Same0
Weaken(s, p, own, conf) ==
  /\ tlb' = IF own THEN [tlb EXCEPT ![s][p].w = FALSE] ELSE tlb
  /\ shadow' = IF conf THEN [shadow EXCEPT ![s][p].w = FALSE] ELSE shadow
  /\ ops' = IF conf /\ shadow[s][p].w THEN [ops EXCEPT ![s] = Append(@, <<"ro", p>>)] ELSE ops
  /\ UNCHANGED <<node, leaf, data, limbo>> /\ Same0
(* mm_write: our kernel writes to a page of any process of the machine, and whoever remembers it is told later (Pages::told). *)
Store(c, s, p, f) ==
  /\ Writable(c, s, p, f)
  /\ LET new == f # Map(s, p) IN
     /\ tlb' = IF new THEN [tlb EXCEPT ![s][p] = No] ELSE tlb
     /\ shadow' = IF new THEN [shadow EXCEPT ![s][p] = No] ELSE shadow
     /\ ops' = IF new /\ shadow[s][p] # No THEN [ops EXCEPT ![s] = Append(@, <<"un", p>>)] ELSE ops
  /\ UNCHANGED data /\ Same0

(* The code waits for these confined processes; for one that it doesn't wait for, nothing may be left to do. *)
Waits(c, W) == \A w \in Worker : need'[c][w] > 0 => w \in W
Has(s, p, m, sh, tl) == Map(s, p) = m /\ shadow[s][p] = sh /\ tlb[s][p] = tl

(* The frame behind the page after this step. *)
Then(c, p) == leaf'[node'[cur'[c]]][p]

Go(e) ==
  LET a == e[1]  c == e[2] IN
  CASE a = "lock" -> Lock(c)
    [] a = "use" -> Use(c, e[3])
    [] a = "read" -> ReadFault(c, e[3]) /\ shadow'[cur[c]][e[3]].f = e[4]
    [] a = "write" -> WriteFault(c, e[3], TRUE) /\ Then(c, e[3]) = e[4]
    [] a = "get" -> KernelRead(c, e[3]) /\ tlb'[cur[c]][e[3]].f = e[4]
    [] a = "put" -> KernelWrite(c, e[3], 0) /\ Then(c, e[3]) = e[4]
    [] a = "store" -> In(c) /\ Store(c, e[3], e[4], e[5])
    [] a = "unmap" -> Unmap(c, e[3])
    [] a = "forget" -> In(c) /\ Forget(e[3], e[4], e[5], e[6])
    [] a = "weaken" -> lock = c /\ Weaken(e[3], e[4], e[5], e[6])
    [] a = "fork" -> Fork(c, e[3])
    [] a = "forked" -> Forked(c)
    [] a = "exit" -> Exit(c)
    [] a = "enter" -> Enter(c) /\ run'[c] = e[3] /\ Waits(c, e[4])
    [] a = "rest" -> Rest(c) /\ Waits(c, e[4])
    [] a = "same" -> Has(e[3], e[4], e[5], e[6], e[7]) /\ UNCHANGED vars
    [] a = "settling" -> UNCHANGED vars
    [] a = "settled" -> pc[c] \in {"out", "guest"} /\ UNCHANGED vars
Follow ==
  /\ UNCHANGED <<more, disk>>
  /\ i <= Len(T) /\ Go(T[i]) /\ i' = i + 1
  /\ going' = IF T[i][1] = "settling" THEN going \cup {T[i][2]} ELSE IF T[i][1] = "settled" THEN going \ {T[i][2]} ELSE going

(* What nobody writes down because no lock is held: the helper carries out commands, a CPU goes on, a guest stops. *)
Unseen ==
  /\ UNCHANGED <<more, disk>>
  /\ i <= Len(T) /\ UNCHANGED <<i, going>>
  /\ LET e == T[i]  c == e[2] IN
     \/ e[1] = "lock" /\ Stop(c)
     \/ \E d \in going : Settle(d)
     \/ \E w \in Worker : Carry(w) /\ \/ e[1] \in {"settling", "settled", "forked"} /\ need[c][w] > 0
                                      \/ e[1] \in {"enter", "rest"} /\ w \notin e[4]
TInit == Init /\ i = 1 /\ going = {} /\ TLCSet(1, 0)
TNext == Follow \/ Unseen
TSpec == TInit /\ [][TNext]_tvars
(* Must be VIOLATED: then the model went all the way. *)
NotDone == i <= Len(T)
(* Always true. It keeps the furthest step, for the report when the model did not. *)
Reached == IF i > TLCGet(1) THEN TLCSet(1, i) ELSE TRUE
Report == PrintT(<<"furthest", TLCGet(1), IF TLCGet(1) <= Len(T) THEN T[TLCGet(1)] ELSE <<>> >>)
=============================================================================
