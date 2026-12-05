# TPORT → XPORT migration contract (KleverChain)

One-way swap of `TPORT-278J` for `XPORT-2KLU`, 1:1. The received TPORT goes to the burn address
`klv1000000000000000000000000000000000000000000000000000ql8r3r7`; the contract holds no TPORT.

Mainnet, sealed: `klv1qqqqqqqqqqqqqpgqdq67w5qg84826d5v2x53j52r9qatpgp7vevsjun9x8`.
Deadline: 2027-05-05 23:59:59 UTC.

| Where | What |
|---|---|
| [DEPLOYED.md](DEPLOYED.md) | Mainnet address, `CodeHash`, transactions |
| [AUDIT.md](AUDIT.md) | Audit result |
| [contract/](contract/) | Contract and tests |

## Build and test

```sh
cd contract && cargo test
scripts/build_reproducible.sh
```

`scripts/build_reproducible.sh` (Docker) rebuilds `contract/output/xport-migration.wasm` byte for
byte; its blake2b-256 is the contract's `CodeHash` on mainnet.
