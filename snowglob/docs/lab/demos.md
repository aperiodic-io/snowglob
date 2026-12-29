# Five demonstrations: brief for the session that builds them

Date: 24 December 2026. Asked for by the owner. **Starts after the merge into one kernel** ([one-kernel.md](one-kernel.md), step 3 green). Nothing here has been built or measured; numbers named as goals are goals.
Outbound network is needed for 1, 3 and 4; the engine authors are building it.

## Rules for all five

* **One small host, the same for both sides:** 4 to 8 CPUs and 16 GB, enforced for everything together (server, helpers, page cache), swap off. Say how it was enforced.
* **The other side is set up well**, by its own documentation: same images, versions, settings, limits and durability. Docker shares memory of files between containers as well; count both sides the same way, by what the host has left, not by adding up processes.
* At least 5 alternating rounds, p50 and p99, and every answer is checked. A demo in which work fails doesn't count.
* **Find the breaking point of both.** "20 work here" says little without "Docker stops at N". If Docker does it too, the page says so.
* Show where we are slower. Each demo has a fault on purpose as well: kill one, fill its disk or memory, and the neighbours go on.
* One command starts each demo, on a fresh host, and prints the table. One page of text and a recording for each. No GitHub Actions of this repository are used.
* Faults found in mote are reported first; they are worth more than the demo.

## The five

| | Demo | What impresses | Measured against | Main risk |
|---|---|---|---|---|
| 1 | **20 emulated CI runners on one host with 16 GB, all busy** | 20 full jobs, each with its own Postgres and Redis, start from a prepared state within a second instead of installing for minutes | the same emulated runner with Docker | computing is limited by the CPUs: 20 jobs on 4 CPUs take as long as the work takes; memory and preparation are what we can win |
| 2 | **100 Postgres instances, each with its own 1 GB of data** | all answer and write at once; number 101 takes a tenth of a second; kill the host process and every acknowledged row is there | Docker with copied volumes; Postgres 18 with one server, databases copied by reflink, on XFS | saving a commit costs us far more than Docker today; must be better first, or be shown |
| 3 | **A whole shop of 15 to 25 services** in many languages, with databases and a queue | same app, same load: speed, memory, start. Then what Docker can't do: copy the running app with all data, break the copy, throw it away | Docker Compose | many different programs at once; most compatibility faults will show here |
| 4 | **Kubernetes** | step a: pods of an ordinary k3s are mote machines, `kubectl` as usual. Step b: a whole ready cluster is copied, so each test gets its own | k3d on Docker | the largest. See below |
| 5 | **One loaded browser, 50 agents** | a logged-in Chromium with an app and its database is copied 50 times; each copy tries another way; the best stays, the rest vanish; going back takes milliseconds | containers with Chromium started one by one | none known, the parts are measured already |

Order: 5 and 2 first (their parts exist), then 3, then 1, 4 beside them as a study. If a better idea turns up while working, replace the weakest and say why.

### 1. CI runners
**Decided by the owner on 24 December 2026: no real GitHub runners; emulate them.** What a runner would start in Docker, ours starts in mote. No GitHub account, token or workflow run is involved.
* A small runner of our own reads the project's own workflow file and does what a runner does for a job: a clean machine from the job's image, the services (Postgres, Redis) with their health checks, checkout, caches, then the steps in order with their environment, logs and exit codes. Steps that call published actions (checkout, set-up of a language, cache) are replaced by plain commands with the same effect; list each one.
* **The same runner drives both sides**; only the part that starts machines differs, Docker or mote. So the difference measured is that of the machines.
* A real, public project with a database in its tests, chosen before measuring. 20 different commits, so that nothing can be shared by accident.
* Two comparisons, both shown: mote against Docker starting clean, and against Docker with a well-prepared image and warm caches. What mote prepares, Docker may prepare too, as far as it can.
* Measure: until the first test runs, until all are done, jobs per hour, memory left, and failures compared with a run on plain Linux.
* The page says "20 emulated CI runners", never "GitHub runners".

### 3. The app
Candidates: the OpenTelemetry demo shop (many languages, load generator included), Online Boutique, Mastodon or Sentry with all their parts. Decide by: public images for amd64, a load generator with checks, fits into 16 GB under Docker at all. The choice is made before anything is measured on mote.
Per service: answers per second, p50 and p99, memory, CPU; and the slowest three explained.

### 4. Kubernetes
Study first, 3 hours at most, before any promise:
* **a. mote below Kubernetes:** a containerd shim or a runtime handler, so that a pod with a RuntimeClass becomes a mote machine. gVisor and Kata do it this way, so the interface is known. Needs pod network, volumes, logs, exec, probes. The kubelet stays on the host.
* **b. k3d with mote instead of Docker:** k3d starts nodes through Docker's API, and a node is a container that starts containers. For that our kernel would need cgroups, overlay mounts, virtual network devices and packet rules inside a guest. List exactly what is missing by running k3s in mote and reading the first failures.
* Then choose. The likely answer is a first; b without containers in containers, by running the pods of a node as processes of the same machine, may be a shortcut. Say what is given up.

## Done when
Five pages with table, command and recording; a summary with what a visitor may claim and what not; every fault found is reported or fixed; the presentation is updated.

## Taken over from the Postgres session
A whole app (Healthchecks with Postgres) on 50 branches at once was prepared but not measured there. It belongs to the CI and app demos: use `mote/arch/cijob` and the notes in [arch-postgres-calls.md](arch-postgres-calls.md). Its last figures, one run each: a copy of a 1 GB database gives its first answer after 0.077 s and its first write after 0.132 s.
