# A model of the proposed log of the store

[chain.rs](chain.rs) belongs to [store-chain.md](../../docs/lab/store-chain.md), which says what it covers and what not. Nothing in the product is like it yet.

    rustc -O --edition 2021 -o /tmp/chain chain.rs && /tmp/chain

43 minutes and 12 GB of memory: 15 sizes without a fault, then 24 planted ones. It ends with 1 if something is found without a fault, if a planted one isn't, or if a search wasn't finished.
`/tmp/chain CHANGES STOPS DAMAGE BLOCKS REWRITES NOTES FILE` searches one size and prints the way to what it finds. With FILE 1 the damage is a whole log file that is put back as it was.
