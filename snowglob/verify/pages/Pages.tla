------------------------------- MODULE Pages -------------------------------
(* Who sees which guest page, and is it the right one? Private memory only.                                              *)
(* One step here is one step of the code that others can see in the middle: crates/crystal/src/{mm,pool,ahead,follow,smp, *)
(* proc,slots_native}.rs, crates/flurry/src/{native,lib,place}.rs, crates/flake/src/limbo.rs. See README.md for what is left  *)
(* out. Each name in Faults puts one mistake back; with Faults = {} all invariants must hold.                            *)
EXTENDS Integers, Sequences, FiniteSets, TLC
CONSTANTS CPU, Space, Worker, Machine, Frame, Page, Val, Faults, Steps, Queue, Marks, Node,
  More        \* parts of the code that a search may leave out: plan, behind, back, cold
ASSUME 0 \notin Frame /\ 0 \in Val /\ 0 \notin Machine /\ 0 \notin Space /\ 0 \notin Worker /\ 0 \notin CPU
Z == 0      \* the zero page: a frame that everybody shares and nobody writes. In a node: no page yet
No == [f |-> -1, w |-> FALSE]
NoPlan == [p \in Page |-> -1]
VARIABLES
  who,      \* machine of an address space, 0: there is none
  node,     \* the page map of an address space (Mm::pages): which node of the tree, 0: none
  leaf,     \* the frames in a node. Copies of a map share nodes; frame and node each have a count (flake/src/map.rs)
  ghost,    \* what the program must read: the specification
  data,     \* what is in a frame
  tlb,      \* our kernel's own translations (Cpu::tlb), one table per address space
  shadow,   \* what our kernel believes to be mapped in the confined process (Shadow::dirs)
  ops,      \* commands not yet handed over (Shadow::ops)
  stub,     \* the confined process of an address space, 0: none
  queue,    \* commands handed over and not carried out (Stub::queue)
  host,     \* what is really mapped in a confined process
  ranfor,   \* for which machine a confined process ran, 0: for nobody (RanFor)
  idle,     \* confined processes to be used again (Used::idle)
  place,    \* whose bytes lie in its control pages
  lock,     \* the CPU that holds the kernel lock, 0: none
  pc,       \* of each CPU: out, in, forking, settle, guest
  cur,      \* the address space it works for
  run,      \* the confined process it runs or is about to run, 0: none (St::run)
  need,     \* how many commands of a process it still waits for (Stub::catch_up)
  limbo,    \* references to frames that it gave up and that still count
  nlimbo,   \* the same for nodes: the maps of processes that ended
  attn,     \* Machine::attn
  child,    \* of a fork that waits: the new address space
  left,     \* changes this section may still make: bounds the model, not the code
  plan,     \* frames that an address space maps when it runs first, read-only (Mm::plan). -1: none
  root,     \* the plan of the template that this one began with (Plan::root)
  armed,    \* confined processes that have a plan mapped before anybody needs them (Host::armed): which
  stale,    \* pages that our kernel changed without the tables of their address space (Pages::told)
  cold,     \* what a frame will hold once it is read from the disk (flake/src/cold.rs), -1: it is there
  coming    \* the same while somebody reads it
vars == <<who, node, leaf, ghost, data, tlb, shadow, ops, stub, queue, host, ranfor, idle, place, lock, pc, cur, run, need, limbo, nlimbo, attn, child, left, plan, root, armed, stale, cold, coming>>
disk == <<cold, coming>>
more == <<plan, root, armed, stale>>
Fault(x) == x \in Faults
Live == {s \in Space : who[s] # 0}

(* `limbo` and `nlimbo` are sets: how often a CPU holds a reference doesn't matter, as it gives up all of them at once, and
   we only ask whether nobody else has one. *)
NRefs(n) == Cardinality({s \in Space : node[s] = n}) + Cardinality({c \in CPU : n \in nlimbo[c]})
Refs(f) == Cardinality({x \in Node \X Page : leaf[x[1]][x[2]] = f /\ NRefs(x[1]) > 0}) + Cardinality({c \in CPU : f \in limbo[c]})
(* Whoever reads a frame from the disk holds it, and a cold one is forgotten before it is given to somebody else. *)
Free == {f \in Frame : Refs(f) = 0 /\ cold[f] = -1 /\ coming[f] = -1}
Map(s, p) == leaf[node[s]][p]
(* PageMap::is_owned: alone with the node, and the node alone with the frame. *)
Own(s, p) == Map(s, p) # Z /\ NRefs(node[s]) = 1 /\ Refs(Map(s, p)) = 1
(* A new node: always the first free one, as names of nodes mean nothing. *)
Fresh == {n \in Node : NRefs(n) = 0}
First == CHOOSE n \in Fresh : \A m \in Fresh : n <= m
(* The function `own` of map.rs: the node of `s` for itself alone, a copy if others have it; then `f` stands at `p`. *)
Changed(s, p, f) ==
  LET o == node[s]  n == IF o # 0 /\ NRefs(o) = 1 THEN o ELSE First IN
  /\ n = o \/ Fresh # {}
  /\ node' = [node EXCEPT ![s] = n] /\ leaf' = [leaf EXCEPT ![n] = [leaf[o] EXCEPT ![p] = f]]

Init ==
  /\ who = [s \in Space |-> IF s = 1 THEN 1 ELSE 0]
  /\ node = [s \in Space |-> 0] /\ leaf = [n \in Node \cup {0} |-> [p \in Page |-> Z]] /\ ghost = [s \in Space |-> [p \in Page |-> 0]]
  /\ data = [f \in Frame \cup {Z} |-> 0]
  /\ tlb = [s \in Space |-> [p \in Page |-> No]] /\ shadow = [s \in Space |-> [p \in Page |-> No]]
  /\ ops = [s \in Space |-> <<>>] /\ stub = [s \in Space |-> 0]
  /\ queue = [w \in Worker |-> <<>>] /\ host = [w \in Worker |-> [p \in Page |-> No]]
  /\ ranfor = [w \in Worker |-> 0] /\ idle = {} /\ place = [w \in Worker |-> {}]
  /\ lock = 0 /\ pc = [c \in CPU |-> "out"] /\ cur = [c \in CPU |-> 1] /\ run = [c \in CPU |-> 0]
  /\ need = [c \in CPU |-> [w \in Worker |-> 0]] /\ limbo = [c \in CPU |-> {}]
  /\ nlimbo = [c \in CPU |-> {}] /\ attn = FALSE /\ child = 0 /\ left = 0
  /\ plan = [s \in Space |-> NoPlan] /\ root = [s \in Space |-> NoPlan] /\ armed = [w \in Worker |-> NoPlan] /\ stale = [s \in Space |-> {}]
  /\ cold = [f \in Frame \cup {Z} |-> -1] /\ coming = cold

------------------------------------------------------------------------------
(* Commands of the confined process *)
Do(h, o) == CASE o[1] = "map" -> [h EXCEPT ![o[2]] = [f |-> o[3], w |-> o[4]]]
              [] o[1] = "un" -> [h EXCEPT ![o[2]] = No]
              [] o[1] = "ro" -> [h EXCEPT ![o[2]].w = FALSE]
              [] o[1] = "all" -> [p \in Page |-> No]
RECURSIVE DoAll(_, _)
DoAll(h, q) == IF q = <<>> THEN h ELSE DoAll(Do(h, Head(q)), Tail(q))

Runs(w) == {c \in CPU : run[c] = w /\ w # 0}
Alive(c) == who[cur[c]] # 0 /\ stub[cur[c]] = run[c]
Busy(s) == stub[s] # 0 /\ Runs(stub[s]) # {}

(* The helper carries out one command. Somebody has to wait for it, otherwise nobody would do it. *)
Carry(w) ==
  /\ queue[w] # <<>> /\ \E c \in CPU : need[c][w] > 0
  /\ host' = [host EXCEPT ![w] = Do(@, Head(queue[w]))]
  /\ queue' = [queue EXCEPT ![w] = Tail(@)]
  /\ need' = [c \in CPU |-> [need[c] EXCEPT ![w] = IF @ > 0 THEN @ - 1 ELSE 0]]
  /\ UNCHANGED <<who, node, leaf, ghost, data, tlb, shadow, ops, stub, ranfor, idle, place, lock, pc, cur, run, limbo, nlimbo, attn, child, left>>

------------------------------------------------------------------------------
(* Under the kernel lock *)
Lock(c) ==
  /\ lock = 0 /\ pc[c] = "out"
  /\ lock' = c /\ pc' = [pc EXCEPT ![c] = "in"] /\ left' = Steps
  /\ run' = [run EXCEPT ![c] = 0]
  \* The last lane to leave a process whose address space has gone gives it back (Go::done).
  /\ LET w == run[c] IN
     idle' = IF w # 0 /\ Runs(w) = {c} /\ ~\E s \in Space : stub[s] = w THEN idle \cup {w} ELSE idle
  /\ UNCHANGED <<who, node, leaf, ghost, data, tlb, shadow, ops, stub, queue, host, ranfor, place, cur, need, limbo, nlimbo, attn, child>>
In(c) == lock = c /\ pc[c] = "in"
Step(c) == In(c) /\ left > 0 /\ who[cur[c]] # 0 /\ left' = left - 1

(* K::use_mm *)
Use(c, s) ==
  /\ In(c) /\ s \in Live /\ s # cur[c]
  /\ cur' = [cur EXCEPT ![c] = s] /\ attn' = (attn \/ ops[cur[c]] # <<>>)
  /\ UNCHANGED <<who, node, leaf, ghost, data, tlb, shadow, ops, stub, queue, host, ranfor, idle, place, lock, pc, run, need, limbo, nlimbo, child, left>>

GiveUp(c, f) == IF f = Z \/ Fault("nolimbo") THEN limbo ELSE [limbo EXCEPT ![c] = @ \cup {f}]
(* Shadow::check, then Shadow::put *)
Checked(s, p, f) == LET e == shadow[s][p] IN IF e # No /\ e.f # f THEN <<No, Append(ops[s], <<"un", p>>)>> ELSE <<e, ops[s]>>
Put(s, p, f, w) ==
  LET k == Checked(s, p, f) IN
  /\ shadow' = [shadow EXCEPT ![s][p] = [f |-> f, w |-> w]]
  /\ ops' = [ops EXCEPT ![s] = IF k[1] = [f |-> f, w |-> w] THEN k[2] ELSE Append(k[2], <<"map", p, f, w>>)]

(* Space::translate for a write to private memory: `f` is the frame that is ours afterwards. *)
Writable(c, s, p, f) ==
  LET o == Map(s, p) IN
  /\ IF Own(s, p) THEN f = o ELSE f \in Free
  /\ Changed(s, p, f)
  /\ limbo' = IF f = o THEN limbo ELSE GiveUp(c, o)

(* The guest wanted to write and could not (Go::handle), or we go ahead of it (write_ahead, for the pool and after a fork). *)
WriteFault(c, p, ahead) ==
  /\ Step(c)
  /\ LET s == cur[c] IN \E f \in Frame :
     /\ Writable(c, s, p, f) /\ Put(s, p, f, TRUE)
     /\ data' = IF f = Map(s, p) THEN data ELSE [data EXCEPT ![f] = data[Map(s, p)]]
     /\ tlb' = IF ahead /\ Fault("oldread") THEN tlb ELSE [tlb EXCEPT ![s][p] = No]
  /\ UNCHANGED <<who, ghost, stub, queue, host, ranfor, idle, place, lock, pc, cur, run, need, nlimbo, attn, child>>
ReadFault(c, p) ==
  /\ Step(c)
  /\ LET s == cur[c] IN Put(s, p, Map(s, p), Own(s, p))
  /\ UNCHANGED <<who, node, leaf, ghost, data, tlb, stub, queue, host, ranfor, idle, place, lock, pc, cur, run, need, limbo, nlimbo, attn, child>>

(* K::page: our kernel reads or writes for the guest. The table is used if it has the page, and filled otherwise. *)
KernelRead(c, p) ==
  /\ Step(c)
  /\ LET s == cur[c]  f == Map(s, p)  k == Checked(s, p, f) IN
     /\ tlb[s][p] = No
     /\ tlb' = [tlb EXCEPT ![s][p] = [f |-> f, w |-> Own(s, p)]]
     /\ shadow' = [shadow EXCEPT ![s][p] = k[1]] /\ ops' = [ops EXCEPT ![s] = k[2]]
  /\ UNCHANGED <<who, node, leaf, ghost, data, stub, queue, host, ranfor, idle, place, lock, pc, cur, run, need, limbo, nlimbo, attn, child>>
KernelWrite(c, p, v) ==
  /\ Step(c)
  /\ LET s == cur[c] IN
     /\ ghost' = [ghost EXCEPT ![s][p] = v]
     /\ IF tlb[s][p].w THEN data' = [data EXCEPT ![tlb[s][p].f] = v] /\ UNCHANGED <<node, leaf, limbo, tlb, shadow, ops>>
        ELSE \E f \in Frame :
          /\ Writable(c, s, p, f)
          /\ tlb' = [tlb EXCEPT ![s][p] = [f |-> f, w |-> TRUE]]
          /\ LET k == Checked(s, p, f) IN shadow' = [shadow EXCEPT ![s][p] = k[1]] /\ ops' = [ops EXCEPT ![s] = k[2]]
          /\ data' = [data EXCEPT ![f] = v]
  /\ UNCHANGED <<who, stub, queue, host, ranfor, idle, place, lock, pc, cur, run, need, nlimbo, attn, child>>

(* munmap, and mmap in the same place: from now on it reads as zeros. *)
Unmap(c, p) ==
  /\ Step(c)
  /\ LET s == cur[c] IN
     /\ IF Map(s, p) = Z THEN UNCHANGED <<node, leaf>> ELSE Changed(s, p, Z)
     /\ ghost' = [ghost EXCEPT ![s][p] = 0]
     \* The fault: a node that others share is given up as a whole, so that its frames never had a count that could wait.
     /\ limbo' = IF Fault("nodegiven") /\ node[s] # 0 /\ NRefs(node[s]) > 1 THEN limbo ELSE GiveUp(c, Map(s, p))
     /\ tlb' = [tlb EXCEPT ![s][p] = No]
     /\ shadow' = [shadow EXCEPT ![s][p] = No]
     /\ ops' = IF shadow[s][p] = No THEN ops ELSE [ops EXCEPT ![s] = Append(@, <<"un", p>>)]
  /\ UNCHANGED <<who, data, stub, queue, host, ranfor, idle, place, lock, pc, cur, run, need, nlimbo, attn, child>>

(* Cpu::drop_writable, Shadow::protect_all *)
RECURSIVE Ro(_, _)
Ro(s, P) == IF P = {} THEN <<>> ELSE LET p == CHOOSE p \in P : TRUE IN <<<<"ro", p>>>> \o Ro(s, P \ {p})
Protected(s) ==
  [tlb |-> [tlb EXCEPT ![s] = [p \in Page |-> [@[p] EXCEPT !.w = FALSE]]],
   shadow |-> [shadow EXCEPT ![s] = [p \in Page |-> [@[p] EXCEPT !.w = FALSE]]],
   ops |-> ops[s] \o Ro(s, {p \in Page : shadow[s][p].w})]

(* fork: the page map is copied, write rights go. If other threads run, wait for that under the lock; only then the child exists. *)
Fork(c, t) ==
  /\ ~Fault("onlycopies")     \* No fault, but a switch: pages are shared by copies of the machine alone.
  /\ Step(c) /\ who[t] = 0 /\ stub[t] = 0
  /\ LET s == cur[c]  w == stub[s]  P == Protected(s) IN
     /\ node' = [node EXCEPT ![t] = node[s]] /\ child' = t /\ tlb' = P.tlb /\ shadow' = P.shadow
     /\ IF Busy(s) /\ ~Fault("forknowait")
        THEN /\ queue' = [queue EXCEPT ![w] = @ \o P.ops] /\ ops' = [ops EXCEPT ![s] = <<>>]
             /\ need' = [need EXCEPT ![c][w] = Len(queue'[w])]
        ELSE ops' = [ops EXCEPT ![s] = P.ops] /\ UNCHANGED <<queue, need>>
     /\ pc' = [pc EXCEPT ![c] = "forking"]
  /\ UNCHANGED <<who, leaf, ghost, data, stub, host, ranfor, idle, place, lock, cur, run, limbo, nlimbo, attn>>
Forked(c) ==
  /\ lock = c /\ pc[c] = "forking" /\ \A w \in Worker : need[c][w] = 0
  /\ LET s == cur[c] IN
     /\ who' = [who EXCEPT ![child] = who[s]] /\ ghost' = [ghost EXCEPT ![child] = ghost[s]]
  /\ child' = 0 /\ pc' = [pc EXCEPT ![c] = "in"]
  /\ UNCHANGED <<node, leaf, data, tlb, shadow, ops, stub, queue, host, ranfor, idle, place, lock, cur, run, need, limbo, nlimbo, attn, left>>

(* A copy of the machine, taken while none of its CPUs runs. (Here: of a machine with this one address space.) *)
Clone(c, t, m) ==
  /\ Step(c) /\ who[t] = 0 /\ stub[t] = 0 /\ m # who[cur[c]] /\ \A s \in Live : who[s] # m
  /\ \A d \in CPU : run[d] = 0
  /\ LET s == cur[c] IN
     /\ node' = [node EXCEPT ![t] = node[s]] /\ ghost' = [ghost EXCEPT ![t] = ghost[s]] /\ who' = [who EXCEPT ![t] = m]
     /\ tlb' = Protected(s).tlb /\ shadow' = Protected(s).shadow /\ ops' = [ops EXCEPT ![s] = Protected(s).ops]
  /\ UNCHANGED <<leaf, data, stub, queue, host, ranfor, idle, place, lock, pc, cur, run, need, limbo, nlimbo, attn, child>>

(* The process ends, by exit or because another thread of it ended it: Mm dropped, Slots::reap, Shadow::recycle. *)
Exit(c) ==
  /\ Step(c)
  /\ LET s == cur[c]  w == stub[s]  n == node[s]  gone == {Map(s, p) : p \in Page} \ {Z} IN
     /\ who' = [who EXCEPT ![s] = 0] /\ node' = [node EXCEPT ![s] = 0] /\ ghost' = [ghost EXCEPT ![s] = [p \in Page |-> 0]]
     \* The map waits as a whole. The fault: only the frames of a node that nobody else has wait.
     /\ nlimbo' = IF n = 0 \/ Fault("nolimbo") \/ Fault("mapgiven") THEN nlimbo ELSE [nlimbo EXCEPT ![c] = @ \cup {n}]
     /\ limbo' = IF n # 0 /\ Fault("mapgiven") /\ NRefs(n) = 1 THEN [limbo EXCEPT ![c] = @ \cup gone] ELSE limbo
     /\ tlb' = [tlb EXCEPT ![s] = [p \in Page |-> No]] /\ shadow' = [shadow EXCEPT ![s] = [p \in Page |-> No]]
     /\ ops' = [ops EXCEPT ![s] = <<>>] /\ stub' = [stub EXCEPT ![s] = 0]
     /\ queue' = IF w = 0 \/ Fault("noempty") THEN queue ELSE [queue EXCEPT ![w] = Append(@, <<"all">>)]
     /\ idle' = IF w # 0 /\ Runs(w) = {} THEN idle \cup {w} ELSE idle
  /\ UNCHANGED <<leaf, data, host, ranfor, place, lock, pc, cur, run, need, attn, child>>

(* K::flush for the others that run; `q`, `o`: queue and commands after our own were handed over. *)
Others(c) == {d \in CPU \ {c} : run[d] # 0}
Release(c, q, o, n, w0) ==
  LET kept == limbo[c] # {} \/ nlimbo[c] # {}
      skip == ~attn /\ ~kept /\ o[cur[c]] = <<>>
      S == {s \in Space : \E d \in Others(c) : who[s] # 0 /\ cur[d] = s /\ stub[s] = run[d] /\ stub[s] # w0 /\ o[s] # <<>>}
      own(w) == {s \in S : stub[s] = w}
      q2 == [w \in Worker |-> IF own(w) = {} THEN q[w] ELSE q[w] \o o[CHOOSE s \in own(w) : TRUE]]
      told(w) == \E d \in Others(c) : run[d] = w /\ (kept \/ own(w) # {}) IN
  /\ attn' = FALSE /\ lock' = 0
  /\ IF skip THEN queue' = q /\ ops' = o /\ need' = [need EXCEPT ![c] = n]
     ELSE /\ queue' = q2 /\ ops' = [s \in Space |-> IF s \in S THEN <<>> ELSE o[s]]
          /\ need' = [need EXCEPT ![c] = [w \in Worker |-> IF told(w) /\ ~Fault("notold") THEN Len(q2[w]) ELSE n[w]]]

(* A confined process for `s`: a used one of the same owner, or a new one. *)
Mine(w, s) == ranfor[w] = who[s] \/ Fault("anyone")
NoNeed == [w \in Worker |-> 0]
Enter(c) ==
  /\ In(c) /\ who[cur[c]] # 0
  /\ LET s == cur[c] IN \E w \in Worker :
     /\ IF stub[s] # 0 THEN w = stub[s]
        ELSE (w \in idle /\ Mine(w, s)) \/ ((\A v \in idle : ~Mine(v, s)) /\ ranfor[w] = 0 /\ w \notin idle /\ armed[w] = NoPlan)
     /\ stub' = [stub EXCEPT ![s] = w] /\ idle' = idle \ {w} /\ ranfor' = [ranfor EXCEPT ![w] = who[s]]
     /\ run' = [run EXCEPT ![c] = w]
     /\ LET q == [queue EXCEPT ![w] = @ \o ops[s]] IN Release(c, q, [ops EXCEPT ![s] = <<>>], [NoNeed EXCEPT ![w] = Len(q[w])], w)
  /\ pc' = [pc EXCEPT ![c] = "settle"]
  /\ left' = 0
  /\ UNCHANGED <<who, node, leaf, ghost, data, tlb, shadow, host, place, cur, limbo, nlimbo, child>>
(* Nothing to run. *)
Rest(c) ==
  /\ In(c) /\ Release(c, queue, ops, NoNeed, 0) /\ pc' = [pc EXCEPT ![c] = "settle"]
  /\ UNCHANGED <<who, node, leaf, ghost, data, tlb, shadow, stub, host, ranfor, idle, place, cur, run, limbo, nlimbo, child>> /\ left' = 0

------------------------------------------------------------------------------
(* Without the lock *)
(* smp.rs waits for its own process first and then for the others; between the two nothing happens that others see. *)
Settle(c) ==
  /\ pc[c] = "settle" /\ \A w \in Worker : need[c][w] = 0
  /\ limbo' = [limbo EXCEPT ![c] = {}] /\ nlimbo' = [nlimbo EXCEPT ![c] = {}]
  /\ pc' = [pc EXCEPT ![c] = IF run[c] = 0 THEN "out" ELSE "guest"]
  /\ cur' = IF run[c] = 0 THEN [cur EXCEPT ![c] = 1] ELSE cur      \* It may choose again; this only makes states equal.
  /\ UNCHANGED <<who, node, leaf, ghost, data, tlb, shadow, ops, stub, queue, host, ranfor, idle, place, lock, run, need, attn, child, left>>
Guest(c) == pc[c] = "guest"
Stop(c) == /\ Guest(c) /\ pc' = [pc EXCEPT ![c] = "out"]
           /\ UNCHANGED <<who, node, leaf, ghost, data, tlb, shadow, ops, stub, queue, host, ranfor, idle, place, lock, cur, run, need, limbo, nlimbo, attn, child, left>>
(* The program writes. If its page is another one by now, it raced with an unmap of its own, and no order is promised. *)
GuestWrite(c, p, v) ==
  LET w == run[c]  s == cur[c]  e == host[w][p] IN
  /\ Guest(c) /\ e.w
  /\ data' = [data EXCEPT ![e.f] = v]
  /\ ghost' = IF who[s] # 0 /\ stub[s] = w /\ Map(s, p) = e.f THEN [ghost EXCEPT ![s][p] = v] ELSE ghost
  /\ UNCHANGED <<who, node, leaf, tlb, shadow, ops, stub, queue, host, ranfor, idle, place, lock, pc, cur, run, need, limbo, nlimbo, attn, child, left>>
(* It leaves something in the pages that it shares with us. *)
Scribble(c) ==
  /\ Marks /\ Guest(c) /\ place' = [place EXCEPT ![run[c]] = @ \cup {ranfor[run[c]]}] /\ place' # place
  /\ UNCHANGED <<who, node, leaf, ghost, data, tlb, shadow, ops, stub, queue, host, ranfor, idle, lock, pc, cur, run, need, limbo, nlimbo, attn, child, left>>
(* A confined process that waits is ended; its place, wiped, is there for a new one. *)
End(w) ==
  /\ w \in idle /\ Runs(w) = {} /\ \A c \in CPU : need[c][w] = 0
  /\ idle' = idle \ {w} /\ ranfor' = [ranfor EXCEPT ![w] = 0] /\ queue' = [queue EXCEPT ![w] = <<>>]
  /\ host' = [host EXCEPT ![w] = [p \in Page |-> No]] /\ place' = IF Fault("nowipe") THEN place ELSE [place EXCEPT ![w] = {}]
  /\ UNCHANGED <<who, node, leaf, ghost, data, tlb, shadow, ops, stub, lock, pc, cur, run, need, limbo, nlimbo, attn, child, left>>

------------------------------------------------------------------------------
(* What is there before a process runs, and what changes behind its back. In use only as far as `More` names it. *)
Uses(x) == x \in More
(* Pages on the disk. Whoever wants what is in one waits until it is there (Frame::ptr), so such a step is only possible then. *)
There(s, p) == cold[Map(s, p)] = -1
Ro1(P) == [p \in Page |-> IF P[p] = -1 THEN No ELSE [f |-> P[p], w |-> FALSE]]
Root(s) == IF root[s] = NoPlan THEN plan[s] ELSE root[s]
Unused(s) == stub[s] = 0 /\ shadow[s] = [p \in Page |-> No] /\ ops[s] = <<>>
Unrun(w) == ranfor[w] = 0 /\ w \notin idle /\ queue[w] = <<>> /\ armed[w] = NoPlan
(* Machine::expect_return, and lay_out, which also gives up all tables: for an address space that did not run yet. *)
Prepare(s) ==
  /\ Uses("plan") /\ s \in Live /\ lock = 0 /\ Unused(s)
  /\ LET new == [p \in Page |-> IF Map(s, p) = Z \/ (cold[Map(s, p)] # -1 /\ ~Fault("coldplan")) THEN -1 ELSE Map(s, p)] IN
     plan' = [plan EXCEPT ![s] = IF Fault("laterleft") /\ @ # NoPlan THEN @ ELSE new] /\ (plan' # plan \/ stale[s] # {})
  /\ root' = [root EXCEPT ![s] = NoPlan]
  /\ \/ UNCHANGED <<stale, tlb>>
     \/ stale' = [stale EXCEPT ![s] = {}] /\ tlb' = [tlb EXCEPT ![s] = [p \in Page |-> No]]
  /\ UNCHANGED <<who, node, leaf, ghost, data, shadow, ops, stub, queue, host, ranfor, idle, place, lock, pc, cur, run, need, limbo, nlimbo, attn, child, left, armed>>
(* The plan of a snapshot is made by a thread of its own, from a copy (Mm::later): whoever comes before it is done goes without. *)
TooEarly(s) ==
  /\ s \in Live /\ Unused(s) /\ plan[s] # NoPlan /\ plan' = [plan EXCEPT ![s] = NoPlan]
  /\ UNCHANGED <<who, node, leaf, ghost, data, tlb, shadow, ops, stub, queue, host, ranfor, idle, place, lock, pc, cur, run, need, limbo, nlimbo, attn, child, left, root, armed, stale>>
(* native::arm, by a thread of its own at any time: the plan may be old by now, and its frames somebody else's. *)
Arm(w, s) ==
  /\ Uses("plan") /\ Unrun(w) /\ Root(s) # NoPlan /\ armed' = [armed EXCEPT ![w] = Root(s)] /\ host' = [host EXCEPT ![w] = Ro1(Root(s))]
  /\ UNCHANGED <<who, node, leaf, ghost, data, tlb, shadow, ops, stub, queue, ranfor, idle, place, lock, pc, cur, run, need, limbo, nlimbo, attn, child, left, plan, root, stale>>
Disarm(w) ==
  /\ armed[w] # NoPlan /\ armed' = [armed EXCEPT ![w] = NoPlan] /\ host' = [host EXCEPT ![w] = [p \in Page |-> No]]
  /\ UNCHANGED <<who, node, leaf, ghost, data, tlb, shadow, ops, stub, queue, ranfor, idle, place, lock, pc, cur, run, need, limbo, nlimbo, attn, child, left, plan, root, stale>>
(* K::use_mm, Shadow::install and differ: before anything else is done with an address space that has a plan. *)
RECURSIVE Maps(_, _)
Maps(P, D) == IF D = {} THEN <<>> ELSE LET p == CHOOSE p \in D : TRUE IN
  <<IF P[p] = -1 THEN <<"un", p>> ELSE <<"map", p, P[p], FALSE>>>> \o Maps(P, D \ {p})
Install(c) ==
  /\ In(c) /\ who[cur[c]] # 0 /\ plan[cur[c]] # NoPlan
  /\ LET s == cur[c]  P == plan[s]  R == Root(s)  A == IF stub[s] = 0 THEN {w \in Worker : armed[w] = R} ELSE {} IN
     /\ plan' = [plan EXCEPT ![s] = NoPlan]
     /\ IF shadow[s] # [p \in Page |-> No] THEN UNCHANGED <<shadow, ops, stub, ranfor, armed, root>>
        ELSE /\ shadow' = [shadow EXCEPT ![s] = Ro1(P)] /\ root' = [root EXCEPT ![s] = R]
             /\ IF A = {} THEN ops' = [ops EXCEPT ![s] = @ \o Maps(P, {p \in Page : P[p] # -1})] /\ UNCHANGED <<stub, ranfor, armed>>
                ELSE \E w \in A :
                  /\ stub' = [stub EXCEPT ![s] = w] /\ ranfor' = [ranfor EXCEPT ![w] = who[s]] /\ armed' = [armed EXCEPT ![w] = NoPlan]
                  /\ ops' = IF Fault("nodiffer") THEN ops ELSE [ops EXCEPT ![s] = Maps(P, {p \in Page : P[p] # R[p] /\ (P[p] # -1 \/ ~Fault("goneleft"))})]
  /\ UNCHANGED <<who, node, leaf, ghost, data, tlb, queue, host, idle, place, lock, pc, cur, run, need, limbo, nlimbo, attn, child, left, stale>>
(* Machine::mm_write: to a page of any address space, whether it is loaded or not. *)
Behind(c, s, p, v) ==
  /\ Uses("behind") /\ In(c) /\ There(s, p) /\ left > 0 /\ left' = left - 1 /\ s \in Live
  /\ \E f \in Frame : Writable(c, s, p, f) /\ data' = [data EXCEPT ![f] = v]
  /\ ghost' = [ghost EXCEPT ![s][p] = v] /\ attn' = (attn \/ ~Fault("noattn"))
  /\ stale' = IF Fault("nostale") THEN stale ELSE [stale EXCEPT ![s] = @ \cup {p}]
  /\ UNCHANGED <<who, tlb, shadow, ops, stub, queue, host, ranfor, idle, place, lock, pc, cur, run, need, nlimbo, child, plan, root, armed>>
(* catch_up of follow.rs: in use_mm, and in flush for those that run elsewhere. *)
CatchUp(c, s) ==
  /\ In(c) /\ s \in Live /\ stale[s] # {} /\ plan[s] = NoPlan /\ (s = cur[c] \/ \E d \in Others(c) : cur[d] = s /\ stub[s] = run[d])
  /\ LET old == {p \in stale[s] : shadow[s][p] # No /\ shadow[s][p].f # Map(s, p)} IN
     /\ tlb' = [tlb EXCEPT ![s] = [p \in Page |-> IF p \in stale[s] THEN No ELSE @[p]]]
     /\ shadow' = [shadow EXCEPT ![s] = [p \in Page |-> IF p \in old THEN No ELSE @[p]]]
     /\ ops' = [ops EXCEPT ![s] = @ \o Maps(NoPlan, old)]
  /\ stale' = [stale EXCEPT ![s] = {}]
  /\ UNCHANGED <<who, node, leaf, ghost, data, stub, queue, host, ranfor, idle, place, lock, pc, cur, run, need, limbo, nlimbo, attn, child, left, plan, root, armed>>
Ready(c) == plan[cur[c]] = NoPlan /\ stale[cur[c]] = {}
(* `flush` looks at the others unless nothing says that it must. *)
Told(c, o) == (attn \/ limbo[c] # {} \/ nlimbo[c] # {} \/ o # <<>>) => \A d \in Others(c) : Alive(d) => stale[cur[d]] = {}
(* Procs::adopt: machine `t`, a copy from before, takes the place of `s`. Nobody runs. New confined processes, but what the old
   one had mapped is mapped in them at once, as far as it is still right. *)
Adopt(c, s, t) ==
  /\ Uses("back") /\ In(c) /\ s \in Live /\ t \in Live /\ who[s] # who[t] /\ Unused(t) /\ (\A d \in CPU : run[d] = 0)
  /\ \A u \in Live \ {s, t} : who[u] \notin {who[s], who[t]}
  /\ LET w == stub[s]
         now == [p \in Page |-> IF shadow[s][p] = No THEN -1 ELSE IF Fault("backblind") THEN shadow[s][p].f ELSE Map(t, p)]
         keep == Fault("backkept") /\ w # 0
         ends == {v \in idle : ranfor[v] = who[s]} \cup (IF w = 0 \/ keep THEN {} ELSE {w}) IN
     /\ LET own == plan[t] # NoPlan IN
        /\ plan' = [plan EXCEPT ![t] = IF own THEN @ ELSE now, ![s] = NoPlan]
        /\ root' = [root EXCEPT ![t] = IF own THEN @ ELSE root[s], ![s] = NoPlan]
        /\ stale' = [stale EXCEPT ![t] = IF own THEN @ ELSE {}, ![s] = {}]
     /\ who' = [who EXCEPT ![s] = 0] /\ node' = [node EXCEPT ![s] = 0] /\ ghost' = [ghost EXCEPT ![s] = [p \in Page |-> 0]]
     /\ tlb' = [tlb EXCEPT ![s] = [p \in Page |-> No], ![t] = [p \in Page |-> No]] /\ shadow' = [shadow EXCEPT ![s] = [p \in Page |-> No]] /\ ops' = [ops EXCEPT ![s] = <<>>]
     /\ stub' = [stub EXCEPT ![s] = 0, ![t] = IF keep THEN w ELSE 0]
     /\ idle' = idle \ ends /\ ranfor' = [v \in Worker |-> IF v \in ends THEN 0 ELSE IF keep /\ v = w THEN who[t] ELSE ranfor[v]]
     /\ queue' = [v \in Worker |-> IF v \in ends THEN <<>> ELSE IF keep /\ v = w THEN <<<<"all">>>> ELSE queue[v]]
     /\ host' = [v \in Worker |-> IF v \in ends THEN [p \in Page |-> No] ELSE host[v]] /\ place' = [v \in Worker |-> IF v \in ends THEN {} ELSE place[v]]
     /\ cur' = [d \in CPU |-> IF cur[d] = s THEN t ELSE cur[d]]
  /\ UNCHANGED <<leaf, data, lock, pc, run, need, limbo, nlimbo, attn, child, left, armed>>
(* The steps from above, with what they mean for these: a copy of a process gets as a plan what its parent has mapped, a copy of a
   machine whatever the original has. *)
ForkMore(s, t) ==
  /\ plan' = IF Uses("plan") THEN [plan EXCEPT ![t] = [p \in Page |-> shadow[s][p].f]] ELSE plan
  /\ root' = [root EXCEPT ![t] = root[s]] /\ stale' = stale /\ armed' = armed
CloneMore(s, t) ==
  /\ plan' = [plan EXCEPT ![t] = plan[s]] /\ root' = [root EXCEPT ![t] = root[s]] /\ armed' = armed
  /\ stale' = [stale EXCEPT ![t] = IF Fault("staleleft") THEN {} ELSE stale[s]]
ExitMore(s) == plan' = [plan EXCEPT ![s] = NoPlan] /\ root' = [root EXCEPT ![s] = NoPlan] /\ stale' = [stale EXCEPT ![s] = {}] /\ armed' = armed

------------------------------------------------------------------------------
(* Pages on the disk. *)
(* A machine at rest is stored, and there is one made from that (Machine::decode): the same contents, nothing of it in memory. *)
Restore(c, t, m) ==
  /\ Uses("cold") /\ Step(c) /\ who[t] = 0 /\ stub[t] = 0 /\ m # who[cur[c]] /\ (\A s \in Live : who[s] # m) /\ \A d \in CPU : run[d] = 0
  /\ LET s == cur[c] IN \E g \in [Page -> Free \cup {Z}] :
     /\ \A p \in Page : (g[p] = Z) = (Map(s, p) = Z) /\ \A q \in Page : g[p] = g[q] /\ g[p] # Z => p = q
     /\ Fresh # {} /\ node' = [node EXCEPT ![t] = First] /\ leaf' = [leaf EXCEPT ![First] = g]
     /\ data' = [f \in DOMAIN data |-> IF \E p \in Page : g[p] = f /\ f # Z THEN 0 ELSE data[f]]
     /\ cold' = [f \in DOMAIN cold |-> IF \E p \in Page : g[p] = f /\ f # Z THEN ghost[s][CHOOSE p \in Page : g[p] = f] ELSE cold[f]]
     /\ ghost' = [ghost EXCEPT ![t] = ghost[s]] /\ who' = [who EXCEPT ![t] = m]
  /\ UNCHANGED <<tlb, shadow, ops, stub, queue, host, ranfor, idle, place, lock, pc, cur, run, need, limbo, nlimbo, attn, child, coming, more>>
(* cold::warm. Anybody who has the frame begins, one of this model or a machine beside it, with or without this lock. *)
Kept == <<who, node, leaf, ghost, tlb, shadow, ops, stub, queue, host, ranfor, idle, place, lock, pc, cur, run, need, limbo, nlimbo, attn, child, left, more>>
Begin(f) ==
  /\ cold[f] # -1 /\ coming[f] = -1 /\ Refs(f) > 0 /\ coming' = [coming EXCEPT ![f] = cold[f]]
  /\ cold' = IF Fault("coldearly") THEN [cold EXCEPT ![f] = -1] ELSE cold
  /\ UNCHANGED data /\ UNCHANGED Kept
Arrive(f) ==
  /\ coming[f] # -1 /\ coming' = [coming EXCEPT ![f] = -1] /\ data' = [data EXCEPT ![f] = coming[f]] /\ cold' = [cold EXCEPT ![f] = -1]
  /\ UNCHANGED Kept
(* The disk doesn't give it: it is as cold as before. (Who wanted it ends with its machine, which is not here.) *)
Fail(f) == coming[f] # -1 /\ cold[f] # -1 /\ coming' = [coming EXCEPT ![f] = -1] /\ UNCHANGED <<data, cold>> /\ UNCHANGED Kept
(* cold::forget, when the last who had it gives it up. *)
GivenUp(f) == cold[f] # -1 /\ coming[f] = -1 /\ Refs(f) = 0 /\ cold' = [cold EXCEPT ![f] = -1] /\ UNCHANGED <<data, coming>> /\ UNCHANGED Kept

------------------------------------------------------------------------------
Ordinary ==
  \/ UNCHANGED more /\
     \/ \E w \in Worker : Carry(w) \/ End(w)
     \/ \E c \in CPU :
        \/ Lock(c) \/ Forked(c) \/ (Ready(c) /\ Told(c, <<>>) /\ Enter(c)) \/ (Told(c, ops[cur[c]]) /\ Rest(c)) \/ Settle(c) \/ Stop(c) \/ Scribble(c)
        \/ \E s \in Space : Use(c, s)
        \/ Ready(c) /\ \E p \in Page :
           \/ Unmap(c, p)
           \/ There(cur[c], p) /\ (ReadFault(c, p) \/ KernelRead(c, p) \/ \E v \in Val : KernelWrite(c, p, v))
           \/ (There(cur[c], p) \/ Fault("coldcopy")) /\ \E a \in BOOLEAN : WriteFault(c, p, a)
        \/ \E p \in Page, v \in Val : GuestWrite(c, p, v)
  \/ \E c \in CPU :
     \/ Exit(c) /\ ExitMore(cur[c])
     \/ \E t \in Space : (Ready(c) /\ Fork(c, t) /\ ForkMore(cur[c], t)) \/ \E m \in Machine : Clone(c, t, m) /\ CloneMore(cur[c], t)
     \/ Install(c) \/ \E s \in Space : CatchUp(c, s) \/ (\E t \in Space : (\A p \in Page : shadow[s][p] # No => There(t, p)) /\ Adopt(c, s, t)) \/ \E p \in Page, v \in Val : Behind(c, s, p, v)
  \/ \E w \in Worker : Disarm(w) \/ \E s \in Space : Arm(w, s)
  \/ \E s \in Space : Prepare(s) \/ TooEarly(s)
Next ==
  \/ UNCHANGED disk /\ Ordinary
  \/ \E f \in Frame : Begin(f) \/ Arrive(f) \/ Fail(f) \/ GivenUp(f)
  \/ \E c \in CPU, t \in Space, m \in Machine : Restore(c, t, m)
Spec == Init /\ [][Next]_vars
(* Fewer states: names are exchangeable, and what is in a free frame does not matter, as it is written before it is used. *)
Names == Permutations(Frame) \cup Permutations(Worker) \cup Permutations(CPU) \cup Permutations(Val \ {0})
Look == <<who, node, [n \in Node |-> IF NRefs(n) = 0 THEN [p \in Page |-> Z] ELSE leaf[n]], ghost, [f \in Frame |-> IF Refs(f) = 0 THEN 0 ELSE data[f]], tlb, shadow, ops, stub, queue, host, ranfor, idle, place, lock, pc, cur, run,
          need, limbo, nlimbo, attn, child, left, more, disk>>
Small == (\A w \in Worker : Len(queue[w]) <= Queue) /\ (\A s \in Space : Len(ops[s]) <= Queue)

------------------------------------------------------------------------------
(* What must hold. `Quiet`: no fork is half done. *)
Born(s) == who[s] # 0
(* The page map holds what the program wrote, and nothing else. *)
Holds(f) == IF coming[f] # -1 THEN coming[f] ELSE IF cold[f] # -1 THEN cold[f] ELSE data[f]
Right == \A s \in Live, p \in Page : Holds(Map(s, p)) = ghost[s][p]
(* I2. Our kernel's own table. A page that it changed otherwise is looked up again before the table is used (`Ready`). *)
KernelView == \A s \in Live, p \in Page : tlb[s][p] # No /\ p \notin stale[s] => tlb[s][p].f = Map(s, p) /\ (tlb[s][p].w => Own(s, p))
(* I3. What we believe is what the confined process has after its commands, and is the page map. *)
Belief == \A s \in Live :
  /\ stub[s] # 0 => DoAll(DoAll(host[stub[s]], queue[stub[s]]), ops[s]) = shadow[s]
  /\ \A p \in Page : shadow[s][p] # No /\ p \notin stale[s] => shadow[s][p].f = Map(s, p) /\ (shadow[s][p].w => Own(s, p))
(* What a process begins with is its page map, but for pages that it is told of. *)
PlanRight == \A s \in Live, p \in Page : plan[s][p] # -1 /\ p \notin stale[s] => plan[s][p] = Map(s, p)
(* I4. What a program that runs can reach at this moment. *)
Sees(c) == {p \in Page : pc[c] = "guest" /\ host[run[c]][p] # No}
Current(c, p) == Alive(c) /\ Map(cur[c], p) = host[run[c]][p].f
RunningView == \A c \in CPU : \A p \in Sees(c) :
  LET e == host[run[c]][p] IN
  \* An old page: whoever replaced it has not gone on yet, and nobody else has got it. A thread whose process has ended is
  \* told to stop (K::flush, `kick`), and nobody waits for that unless it could reach something that is given away.
  /\ ~Current(c, p) => /\ (e.f = Z \/ Refs(e.f) > 0)
                       /\ (~Alive(c) \/ lock # 0 \/ \E d \in CPU : need[d][run[c]] > 0)
  /\ e.w => /\ e.f # Z /\ \A s \in Live, q \in Page : Map(s, q) = e.f => s = cur[c]
(* Nobody else is alone with a page that a running thread still sees: he would write to it in place. *)
Alone == \A c \in CPU : \A p \in Sees(c) : \A s \in Live, q \in Page :
  Map(s, q) = host[run[c]][p].f /\ Own(s, q) => Alive(c) /\ s = cur[c]
(* I5. A frame that is free is reached by nobody. *)
FreeUnseen == \A c \in CPU : \A p \in Sees(c) : host[run[c]][p].f \notin Free
(* Nobody has a frame mapped whose contents are not there: he would read zeros and not know. *)
Come(f) == cold[f] = -1 /\ coming[f] = -1
ColdUnseen ==
  /\ \A c \in CPU : \A p \in Sees(c) : Come(host[run[c]][p].f)
  /\ \A s \in Live, p \in Page : tlb[s][p] # No /\ p \notin stale[s] => Come(tlb[s][p].f)
(* P2. Nobody finds another machine's bytes in the pages of its confined process. *)
OwnPlace == \A c \in CPU : pc[c] = "guest" => place[run[c]] \subseteq {ranfor[run[c]]}
OwnProcess == \A s \in Live : stub[s] # 0 => ranfor[stub[s]] = who[s]
Same == Fault("anyone") \/ OwnProcess

------------------------------------------------------------------------------
(* The model must get there, or it says nothing: each of these must be VIOLATED when checked alone. *)
NeverBothRun == ~\E c, d \in CPU : c # d /\ pc[c] = "guest" /\ pc[d] = "guest" /\ run[c] = run[d]
NeverTwoMachines == ~\E c, d \in CPU : pc[c] = "guest" /\ pc[d] = "guest" /\ who[cur[c]] # who[cur[d]] /\ who[cur[c]] # 0 /\ who[cur[d]] # 0
NeverOldView == ~\E c \in CPU : \E p \in Sees(c) : ~Current(c, p) /\ host[run[c]][p].w
NeverLimbo == ~\E c, d \in CPU, f \in Frame : c # d /\ f \in limbo[c] /\ \E p \in Sees(d) : host[run[d]][p].f = f
NeverReused == ~\E s \in Live : stub[s] # 0 /\ host[stub[s]] # [p \in Page |-> No] /\ queue[stub[s]] # <<>> /\ queue[stub[s]][1][1] = "all"
NeverCopyLeft == ~\E c \in CPU, s \in Live, q \in Page : \E p \in Sees(c) :
  ~Alive(c) /\ who[s] # ranfor[run[c]] /\ Map(s, q) # Z /\ Map(s, q) = host[run[c]][p].f
NeverShared == ~\E s, t \in Live, p \in Page : who[s] # who[t] /\ Map(s, p) # Z /\ Map(s, p) = Map(t, p)
NeverDiffer == ~\E s \in Live : stub[s] # 0 /\ ranfor[stub[s]] = who[s] /\ ops[s] # <<>> /\ host[stub[s]] # [p \in Page |-> No] /\ host[stub[s]] = Ro1(root[s]) /\ host[stub[s]] # shadow[s]
NeverBack == ~\E c \in CPU : pc[c] = "guest" /\ who[cur[c]] = 2 /\ 1 \notin {who[s] : s \in Space} /\ Sees(c) # {}
NeverCold == ~\E c \in CPU, p \in Page : pc[c] = "guest" /\ Alive(c) /\ cold[Map(cur[c], p)] # -1
NeverComing == ~\E s, t \in Live, p \in Page : who[s] # who[t] /\ Map(s, p) = Map(t, p) /\ coming[Map(s, p)] # -1
NeverBehind == ~\E c, d \in CPU : c # d /\ pc[d] = "guest" /\ Alive(d) /\ \E p \in Sees(d) : p \in stale[cur[d]] /\ ~Current(d, p)
=============================================================================
