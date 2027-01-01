# Security policy

## Reporting a vulnerability

Please report security vulnerabilities privately, through [GitHub's private vulnerability reporting](https://github.com/aperiodic-io/snowglob/security/advisories/new) of this repository, not in a public issue.

We answer within **5 working days**.

## What 1.0 claims

For now, 1.0 claims isolation for **your own code** only, not for strangers' code. Why, and what holds a program in: [LIMITS.md](snowglob/docs/LIMITS.md#whose-code).

## What is in scope

snowglob runs Linux programs in small machines on one host. These are the security boundaries, promised within that claim. We want to hear about it if one breaks, whoever wrote the program that breaks it:

- **A guest reaching the host.** A program running inside a machine must not read, write or execute anything outside its machine: not the host's files, processes, network or kernel.
- **One tenant reaching another under `--multi`.** With `--multi`, one server process serves several tenants, each in its own worker process. One tenant's guest must never see another tenant's data, sessions or keys.
- **Copies affecting each other.** A machine copied while it runs (forked, branched, restored from a checkpoint) must not share memory, files, open descriptors, random numbers or time with its source or its siblings.
- **Durability.** What the API acknowledged must survive a crash of the machine, the server and the host, in every durability mode that promises it.

## What is out of scope

- **A hosted service across many hosts.** The service that places tenants on machines, moves sessions between hosts and bills for them is not in this repository and has its own contact. See [snowglob/docs/HOSTING.md](snowglob/docs/HOSTING.md) for the boundary it builds on.
- **Denial of service by a tenant against its own quota.** Resources a guest can use up are counted and limited per tenant; exhausting your own quota is not a vulnerability.
- **Social engineering, physical access, and issues in third-party software** that we only redistribute unmodified (report those to their maintainers).
