# TPORT → XPORT migration contract (KleverChain)

One-way swap of `TPORT-278J` for `XPORT-2KLU`, 1:1. The received TPORT goes to the burn address
`klv1000000000000000000000000000000000000000000000000000ql8r3r7`; the contract holds no TPORT.
Each wallet's instant limit was fixed on 5 Dec 2026 and is paid at once; the rest unlocks linearly
until the deadline and is collected with `claim`.

Mainnet, sealed: `klv1qqqqqqqqqqqqqpgq685m4p4t3lv9wyccaut5d9hyc2ah3k3wvevs2wqsea` (`contract-v2/`).
Deadline: 2027-05-05 23:59:59 UTC; `claim` stays open after it.

The first contract (`contract/`, `klv1qqqqqqqqqqqqqpgqdq67w5qg84826d5v2x53j52r9qatpgp7vevsjun9x8`)
is paused and empty.

| Where | What |
|---|---|
| [DEPLOYED.md](DEPLOYED.md) | Mainnet addresses, `CodeHash`, transactions |
| [AUDIT.md](AUDIT.md) | Audit results |
| [contract-v2/](contract-v2/) | Contract and tests |
| [contract/](contract/) | First contract and tests |

## Build and test

```sh
cd contract-v2 && cargo test
CONTRACT=contract-v2 scripts/build_reproducible.sh
```

`scripts/build_reproducible.sh` (Docker) rebuilds `contract-v2/output/xport-migration-v2.wasm`
byte for byte; its blake2b-256 is the contract's `CodeHash` on mainnet. Without `CONTRACT` it
rebuilds the first contract.
