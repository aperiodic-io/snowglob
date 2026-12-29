# A model of who sees which guest page

[Pages.tla](Pages.tla) describes how our kernel, its confined processes and their threads deal with private memory. TLC tries every order of steps for small sizes. **It is a model, written by hand from the code:** it finds faults in the design, and in the code only where the model is like it.

**What must hold** in every state:

| Name | In words |
|---|---|
| `Right` | the page map holds what the program wrote, and nothing else |
| `KernelView`, `Belief` | our kernel's own table, and what it believes the confined process has mapped, fit the page map, but for pages noted as changed behind their back |
| `PlanRight` | so does the list of frames with which an address space begins |
| `RunningView`, `FreeUnseen` | a running thread sees the page of its map, or an old one for which somebody still waits; never a free one, and never with the right to write to somebody else's |
| `Alone` | nobody else is alone with a page that a running thread still sees: he would write to it in place |
| `ColdUnseen` | nobody has a frame mapped whose contents are still on the disk or on their way: he would read zeros and not know |
| `OwnPlace`, `Same` | a confined process serves one machine, and finds no marks of another |

`run.py` takes about 5 minutes on 4 CPUs. First without a fault, then with 21 planted ones, each of which must be found, then twelve situations that must be reached (two threads run, a frame waits while others still see it, ...), as a model that never gets there would pass as well.

Four parts of the kernel can be left out of a search, as each makes it much larger (`More`): **plan**, the list of frames with which an address space begins, and confined processes that have the list of a template mapped in advance; **behind**, pages that our kernel changes in an address space that isn't loaded or runs on another CPU (`mm_write`, the list `told` in `Pages`); **back**, a machine that goes back to a snapshot (`Procs::adopt`); **cold**, a stored machine of which each page is read from the disk when somebody first wants it, by one of this machine or of another one that shares the page (`cold::warm`).

| Planted | Found by |
|---|---|
| a write ahead of the guest leaves our kernel's own table as it was (real) | `KernelView` |
| fork goes on before the other threads have lost their write rights | `RunningView` |
| the count of a frame is lowered before the unmaps are done (real) | `RunningView` |
| unmap gives up a node that a fork shares, instead of its pages (real, 06259f72) | `Alone` |
| the map of an ended process gives up its nodes at once (real, the main branch on 25 December) | `Alone` |
| the same between a machine and its **copy**, with forks switched off (real; nobody had thought of it) | `Alone` |
| nobody waits for the other threads after a page was replaced | `RunningView` |
| a used process keeps the mappings of the one before | `RunningView` |
| a used process goes to any machine (real) | `OwnPlace` |
| a place goes on without being wiped (real) | `OwnPlace` |
| a process prepared for the template is used for a copy that has changed since | `Belief` |
| a page that the template has and the copy hasn't any more stays mapped in it (found missing here by the other lane) | `Belief` |
| our kernel writes to a process that isn't loaded, and doesn't note the page | `KernelView` |
| the same, noted, but nobody is made to look at the note | `RunningView` |
| a copy of a machine gets the plan, but not the note | `PlanRight` |
| a machine is laid out anew, and a plan that a thread made of it before stays | `PlanRight` |
| going back to a snapshot, pages aren't compared | `PlanRight` |
| going back to a snapshot, the processes are kept (`PK_KEEP=1`) | `OwnPlace` |
| a process prepared in advance has pages mapped that nobody has read from the disk (real, main before 22dda967) | `ColdUnseen` |
| a page counts as there as soon as somebody begins to read it | `ColdUnseen` |
| a write to a shared page copies it before it is there | `ColdUnseen` |

**A correction.** The first version counted references to frames only, and allowed an old page as long as anybody held it. It would have missed the two faults with nodes, and a review had cleared one of them the same night. `Alone` and the nodes came from that.

**Searched, nothing violated.** Two values and at least two confined processes unless named otherwise; one change in each turn under the lock.

| CPUs | Processes, machines | Pages, frames | Parts | Commands waiting | States | Steps deep | |
|--:|---|---|---|--:|--:|--:|---|
| 2 | 1, 1 | 2, 3 | – | 3 | 686,649 | 55 | to the end |
| 2 | 1, 1 | 2, 2 | behind | 2 | 346,089 | 44 | to the end |
| 2 | 1, 1 | 1, 2 | plan, behind | 2 | 76,134 | 51 | to the end |
| 1 | 1, 1 | 2, 2 | plan, behind | 2 | 3,567,498 | 78 | to the end |
| 1 | 2, 1 | 1, 2 | plan; one confined process | 1 | 2,533,669 | 83 | to the end |
| 1 | 2, 1 | 2, 2 | plan; one confined process | 1 | 30,380,840 | 43 | **not to the end**, 3,600 s, by the other lane |
| 1 | 2, 2 | 1, 2 | back; one confined process | 1 | 4,093,979 | 79 | to the end |
| 1 | 2, 2 | 1, 2 | cold; one confined process | 1 | 3,442,718 | 83 | to the end |
| 1 | 2, 2 | 1, 2 | plan, behind | 2 | 15,031,580 | 35 | **not to the end**, 1,800 s |
| 2 | 2, 2 | 1, 3 | – | 2 | 49,090,093 | 36 | **not to the end**, 10,000 s |

The number of states changes by a few from run to run (346,089 and 346,096 for the second line), as TLC treats pages, frames and processes that are only renamed as one. The first three are in `run.py`, the others in `run.py --long S`. **cold** was searched to the end only without the other parts, and with one CPU. What lies beyond the last two is open: two machines with plans, prepared processes and going back at once, on two CPUs, was not searched to the end in any size.
The faults and situations of the main part are in the size of the last line with two changes in each turn, and lie at most 14 steps deep.

## The way of the real kernel

A hostile build of `pk` writes down with PK_PAGES=FILE what it does to pages, in the order of the kernel lock ([trace.rs](../../crates/flurry/src/trace.rs)). [trace.py](trace.py) checks the file in two stages:

1. All pages of the whole run, without the model: at the end of each section under the lock, does anybody remember a page at an old place?
2. [Trace.tla](Trace.tla) has the model go the same way, with its own actions and all invariants above. After each section the page map, our kernel's own table and what it believes of the confined process must be the same in both, and it must have waited for every process that the model waits for.

| Run | Program says | Stage 1 | Stage 2 |
|---|---|---|---|
| `reads` for one second, 4 CPUs: about 30,000 sections | ok | ok | went the same way: 600 busy sections; once also 1500, with 12 address spaces |
| the same with PK_OLDREAD=1 (real fault), 4 s | ok | 13 and 15 pages at an old place | refused, if a followed page is one of them |
| the same with PK_NOLIMBO=1 (real fault), 1 s | ok | ok, as it can't see this | refused: our kernel took a page for its own that another CPU still had in its hands |

**What this shows and what not.** In these runs the code did only what the model allows. Another run may differ. The model follows four pages: private memory without a file that isn't moved by `mremap`, those that our kernel read and that were written afterwards first; the others only pass stage 1. What a guest thread does to its memory isn't seen, so contents aren't compared. Machines aren't copied in these runs: trace.py refuses a run in which two machines divide an address space, or one that had a process gets another name.
Three steps of the code are not in the model but only in Trace.tla: our kernel forgets a page or a write right without need (its table has 64 entries), and it writes into a process' memory from outside (`mm_write`). They were checked along these runs only, not in every order.

**What the model leaves out**

* Holders of a translation that the other lane found in the code and that the model doesn't have (its list, `holders.md`, comes with its branch):
  * the pool that a confined process hands out by itself (`Shadow::pool`, `Go::load`);
  * whose rights a process has isn't modelled. (Gifts, bytes copied from pages of files, stood here; they are removed.)
  * pointers from `page` (guest.rs) that a call of ours holds;
  * the list of pages to be written ahead (`Mm::ahead`): it holds numbers of pages, not frames.
* A plan that another thread makes of a copy (`Mm::later`) is there or isn't when a process begins; that it is made in many steps is left out, as the copy doesn't change. In the model the plan of a snapshot is made in one step.
* A page changed by `mm_write` stands in our kernel's own table as it was until the note is looked at. The model uses the table only after that, as the code does by reading (`use_mm` before anything else).
* A page that the disk doesn't give is as cold as before. Whoever wanted it gets an error and no place (`Unread`), as `Fail` says. That its machine then ends isn't here: `pk unread` tests it. What was read of it goes back to the host before anybody else may look at the frame (`Here` in cold.rs): the frame stays cold, so it is no step here.
* `Clone` takes our own write rights away at once; the code does it when the process runs next (`TlbState::shared`).
* Files, shared memory, code pages, copy on write from a file.
* The tree of nodes has one level here and six in the code. A node above another adds no new kind of sharing, by reading.
* Numbers of pages, CPUs and processes above those named. Queues longer than named are cut off.
* The order of memory accesses between CPUs: each step here happens at once.
* A thread that a command never reaches, and the host refusing a mapping.
* The kernel's rule that it skips the look at the others when nothing changed is in the model with its flag (`attn`); that the code sets the flag wherever it must is by reading.

The faults are named as they are in `run.py`; `run.py --one Faults='{"mapgiven"}'` shows the steps that lead to one.
**Approved** by the other lane on 25 December 2026 for the statement above. It planted 10 faults that the author didn't know; each was found within 20 s. That was the model without plan, behind, back and cold (4ceddd6f). **With these four** it was approved on 26 December: eleven more faults that aren't in the list, ten found, the eleventh was none. Its one finding was about the sizes: none had two processes, two pages and plans together, and a fault that needs all three passed. That fault and these sizes are in `run.py` now.
