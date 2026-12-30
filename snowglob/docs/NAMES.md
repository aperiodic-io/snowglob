# The names of the parts

The parts of snowglob (to be published as snowglob) have names, as gVisor's do (the Sentry, the Gofer). They come from one picture: a snow
globe, a small world under glass that nothing gets out of.

The crates carry these names since 28 December 2026 (`snowglob-crystal` in `crates/crystal`, `snowglob_crystal::` in code). Reports and results from
before (`arch/`, `bench/`) say the old ones, which stand in brackets below; `scripts/rename/crates.py` made the change, and brings
a branch from before over.

| Name | The part | Crates and files today | Why the name |
|---|---|---|---|
| **Crystal** | our Linux kernel: it answers the guest's system calls | `crates/crystal` (`linux`) | the small, exact thing at the heart |
| **Dome** | the confinement: filters, Landlock, the rights given up, the program of the confined processes | `crates/dome` (`walls`) ([CONTRACT.md](../crates/dome/CONTRACT.md)), and the engine's two doors to it, `flurry/src/enter.rs` and `flurry/src/procs.rs` | the glass that nothing passes through, in either direction |
| **Flurry** | running the guest's code natively | `crates/flurry` (`engine`) | the motion inside the dome |
| **Flake** | memory with cheap copies: a copy shares its pages until one side writes | `crates/flake` (`mem`) | no two flakes are alike, and all come from one shape |
| **Seal** | every value that crosses the wall, checked in one place | `crates/seal` (`wire`) | the one checked opening, where the dome meets its base |
| **Mold** | container images in, machines out | `crates/mold` (`oci`) | the shape that a scene is cast from |
| **Glint** | the one door for log lines that a guest or a client can cause | `crates/glint` (`say`) | the only light that gets out of the dome |
| **Scene** | a prepared machine that new ones are copied from | `crates/scene` (`template`) ([TEMPLATES.md](TEMPLATES.md)) | the little world set up inside before the globe is sealed |
| **Base** | everything on the host outside the dome: the front, the API and sessions, the scheduling | `crates/base-edge`, `crates/base-server`, `crates/base-sched` (`edge`, `server`, `sched`) | what the globe stands on, and the only way into it |

These keep plain names: **storage** (`crates/storage`, [STORE.md](STORE.md)), files (`crates/fs`), the network (`crates/net`),
the SDKs, the console, and the operations **copy**, **snapshot** and **restore**.

## A request, told in these names

1. A client calls **Base** over HTTP. Its front checks who the client is and which tenant it belongs to.
2. Base's scheduling picks a machine or starts one, from a **Scene** or from an image through **Mold**.
3. The machine runs inside its own **Dome**. There, **Flurry** runs the guest's code, **Crystal** answers its system calls, and
   its memory is a **Flake**, so a copy costs almost nothing until it writes.
4. Every value that crosses between the dome and Base passes through **Seal** and is checked there once.
5. A log line that the guest can cause leaves only through **Glint**.
6. What must outlast a crash goes to storage.

## Using the names

* Write the name with a capital in prose ("Dome refuses the call"). In code and paths it is the crate's (`snowglob_dome::`, `crates/dome`).
* Two things keep their old words: the macro `say!` and the domains of `scripts/risk.txt` (`domain=walls`, as the clearances name them).
* What others see took the project's name on 30 December 2026: keys begin with `sg_` and `sg_admin_`, the console's cookie is
  `snowglob_session`, our files in a machine are in `/etc/snowglob` and its CA bundle is `/etc/ssl/certs/snowglob.pem`, the user agent is
  `snowglob-oci`, and the machine's host and kernel are called `snowglob`. Until 1.0 what was made before is still read: keys that begin
  with `mote_` or `mote_admin_`, the cookie `mote_session`, and the module for Node and Bun in `/etc/mote` of a machine made before.
* Where the reader may not know the name yet, add the plain part once: "Dome (the confinement)".
* A new part gets a name only if it is a wall, a whole layer or something a user talks about. Everything else stays plain.
