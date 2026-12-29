# The new wave: who competes with snowglob

Read on 2026-12-24 by four parallel searches; claims marked ✓ were checked again at the source. **[C]** maker's own figure,
**[3P]** third party, **[M]** measured by us. Makers use different machines: don't divide one figure by another. Where this page and
[ALTERNATIVES.md](ALTERNATIVES.md) or [RESEARCH.md](RESEARCH.md) differ, this page is newer.

## The answer

1. **Copying a running machine is no longer special.** At least ten engines and services do it, Azure and DigitalOcean among them.
2. **What is still rare: doing it without KVM, without root and without a special host kernel.** We found two others, TimeTravelContainer and Sandstorm (on gVisor), and both are slower. That is a lead of
   months, not years.
3. **With KVM, a newcomer claims better figures than ours**: Picobox, 0.73 ms for a copy and about 1 MB for an idle Python.
4. **Copies help where state lives outside git**: databases, services, open programs. For plain coding work a fresh start is often as good. That speaks for our second goal, an app copied with its live database.
5. **Outside review of security matters more than another millisecond.** gVisor was broken out of in December, in a part built like ours.

## Closest to us: no KVM

| Project | Copies a running machine | Figures | Better than snowglob | Worse than snowglob |
|---|---|---|---|---|
| [TimeTravelContainer](https://github.com/NVlabs/TimeTravelContainer), NVIDIA, Nov 2026 | yes | internal copy [28 to 38 ms](https://raw.githubusercontent.com/NVlabs/TimeTravelContainer/HEAD/g3doc/proposals/timetravel_ttc_audit.md) [C]; first right answer 76 to 162 ms, ours 13 to 27 [M] | runs on macOS, copies across hosts, GPUs, gVisor's compatibility | slower copies and returns; says itself it is for trusted workloads |
| [Sandstorm](https://github.com/deeplethe/sandstorm) (was forkd), May 2026 | yes | on gVisor: a frozen 64 MiB app wakes in 100 ms, from disk in 150 [C] ✓ | tools for whole clusters, many users | slower, heavier |
| [Agent Substrate](https://github.com/agent-substrate/substrate), Google, May 2026 | suspend and resume; copies not found | resume under 500 ms [C] | Google behind it, dense, free ✓ (gVisor or Cloud Hypervisor) | needs Kubernetes |
| [gVisor](https://gvisor.dev/blog/2026/11/12/checkpoint-restore/) | checkpoints, no live copies found | 2 GiB back in 71 ms from cache [C] | maturity, 12 of 14 unseen projects right against our 9, now 12 after fixes [M] | 2.4x native on our agent benchmark (older run) [M]; 76 MB per waiting machine [M] |
| [laboon](https://github.com/samyfodil/laboon), Nov 2026 | not found | trivial call +224 ns, 4 KB reads 4.6x, start 18 ms [C] ✓ | cheaper trivial calls, Docker interface, arm64 | five weeks old; no copies. We have not run it |
| [LiteBox](https://github.com/microsoft/litebox), Microsoft, Oct 2026 | no, `fork` inside unsupported | none found | Microsoft behind it | runs only some programs |

## With KVM

| Project | Figures | Note |
|---|---|---|
| [Picobox](https://github.com/picovm/picobox), University of Wisconsin, Dec 2026 | copy 0.73 ms (1.3 with 2 GB in use), 0.78 MB per copy, idle Python about 1 MB, start 1.58 ms [C] ✓ | own small kernel like ours, exact replay, which we no longer have; x86-64 with KVM only ✓, one processor, about 165 calls |
| [Tarit](https://github.com/instavm/tarit), Jul 2026 | warm start to first command 4 ms, restore to first command 16 [C] | open security points by its own account; AGPL |
| [CubeSandbox](https://github.com/TencentCloud/CubeSandbox), Tencent, Apr 2026 | copy 271 ms, 27 to 34 MB [3P] | [PVM](https://github.com/TencentCloud/CubeSandbox/blob/HEAD/docs/guide/pvm-deploy.md) brings `/dev/kvm` to ordinary cloud machines: needs root, another host kernel, a reboot |
| [smolvm](https://github.com/smol-machines/smolvm), Jan 2026 | start under 200 ms [C], copy time not found | easiest to use: Linux, macOS, Windows |
| [Microsandbox](https://github.com/superradcompany/microsandbox) | copy 2.80 s [3P] | cloud service since November |
| [SPACE](https://github.com/perplexityai/SPACE), Perplexity, Oct 2026 | start 60 ms [C, press] | live copies not confirmed |
| Firecracker, Cloud Hypervisor | | both now restore memory copy-on-write: anyone building on them can offer cheap copies |

## Services

| Service | Copies with memory | Figures |
|---|---|---|
| [Azure Container Apps Sandboxes](https://learn.microsoft.com/en-us/azure/container-apps/sandboxes-overview), preview | yes | under a second [C] ✓ |
| [DigitalOcean Managed Agents](https://digitalocean.com/blog/microvm-architecture), preview | yes | resume 305 ms [C] |
| [SF Compute](https://autoresearch.sfcompute.com/llms.txt) | 1 to 256 copies | 10 or 50 ms, its pages disagree [C] |
| [Unikraft Cloud](https://unikraft.com/blog/metis-11-release) | yes, enterprise first | about 10 ms [C] |
| Google Agent Compute Engine | promised | |
| E2B, Modal, Daytona, Vercel, Blaxel, Cloudflare | see ALTERNATIVES.md | first command in 0.37 to 1.75 s when 100 start at once [[3P]](https://www.computesdk.com/benchmarks/sandboxes/burst-tti) |

Several charge next to nothing for a waiting machine, so our small memory is an argument for people who run their own servers, not against a service's price.

**Tests and databases.** [Antithesis](https://antithesis.com/product/) and [TestFlows](https://testflows.com/blog/) repeat a run exactly; they were missing in our older pages. Neon, Tiger Data, Ardent, pgEdge and Xata branch the
data, not a running server with its connections. CI companies (Blacksmith, Depot, Namespace, CircleCI) move into agent sandboxes. None of those read documents copying an app together with its busy database.

## Research that changes our view

- **When copies help** ([Daytona, not peer reviewed](https://arxiv.org/abs/2610.13841)) ✓: going back to saved states wins mainly when progress sits outside the repository, in databases and services. In its trial fresh retries are said to have solved 17 of 25 plain tasks, copies 6 (we checked the summary only).
- **gVisor's escape** ([Xint](https://xint.io/blog/4-vulnerabilities-that-enabled-a-gvisor-escape)) ✓: four faults chained to root on the host, no special flags needed; fixed in release-20261130.0. Leftover shared mappings and unchecked results of host calls: ours is being checked for both.
- **Going back is a risk of its own** ([Safe to Resume?](https://arxiv.org/abs/2608.29381)): a restored agent may pay twice.
- **A calling gate inside the process** ([SBox](https://arxiv.org/abs/2612.39046)): 309 ns against 184 native [C], no KVM, no protection keys; code not released.
- **Running the likely next step ahead** ([TomasuLLM](https://arxiv.org/abs/2609.38201)): 1.27 to 1.35x [C].
- **Smaller sleeping machines** ([AgentZip](https://arxiv.org/abs/2609.11294)): up to 8.7 times less memory [C], at 1.4 times the run time.

## What follows for snowglob

1. **Lead with**: a whole running environment, app and busy database, copied in milliseconds, on any Linux machine, without KVM or root. Not with "fast forks" alone.
2. **First**: the wall between worker and kernel (gVisor's faults), compatibility, then an outside review.
3. **Try later**: storing sleeping machines as differences from their template; the next test run ahead in a copy; laying out sleeping machines in the order they wake.
4. **Measure on a real server with KVM**: Picobox, Tarit, Firecracker beside snowglob, first right answer, same machine. Nobody has published that.
5. **Don't chase**: Kubernetes fleets, GPUs, the lowest price for a hosted waiting machine.

## Not certain

Nearly all speed figures are the makers' own. Not opened or not found: Google's Compute Engine post, Docker's page on copies, SPACE's own figures, and whether AWS Lambda MicroVMs copy running machines. NVIDIA's code still has a cleanup step
that gVisor changed in its fix; whether that can be exploited was not tested.
