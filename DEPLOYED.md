# Mainnet deployment

| | |
|---|---|
| Contract | `klv1qqqqqqqqqqqqqpgqdq67w5qg84826d5v2x53j52r9qatpgp7vevsjun9x8` |
| `CodeHash` | `0732d575f1fd2153f7580e5b4e505c0015beef57a20da263c80bbae4b3318c26` (blake2b-256 of `contract/output/xport-migration.wasm`, tag `audit-1`) |
| `CodeMetadata` | `0400`: readable, not upgradeable, not payable |
| `init` | `TPORT-278J`, `XPORT-2KLU`, `6`, `6`, `1809561599` |
| Deadline | 2027-05-05 23:59:59 UTC |
| Admin | `klv1whe8z8zmcdkyxnk6w66mqry4m9a6yy6k3fc8z5mj2rpx4uul5njq5ah4v7` |

## Transactions, 2026-12-05

| Call | Fee, KLV | Transaction |
|---|---|---|
| deploy | 127.26 | `320f80af4c66596de0c3615da6056cd664e25d292fc74e9a83fd504d3e99669d` |
| `fund` 10 XPORT | 6.28 | `4e78517eb96f8d4e1fe0b57d12c1646641f7f94d00a62510d289f5afb490251d` |
| `unpause` | 6.13 | `c7480d8130b4bc5f32b93c6547bf3c52f59497251dcad275a117244c85e5f6ba` |
| `migrate` 1 TPORT | 7.76 | `ba74b5f6711fc3c9633cdf78b03d1d41d23c88841425b7ec1299a16d902800c0` |
| `proposeAdmin` to the admin above | 7.05 | `ba2bb2d2ed86632a92b96876a7d63092b6416747cb85e115008868fa7ea8cfdd` |
| `fund` 50,000 XPORT | 6.28 | `44313d6989b49e13213b6abccea38694b2a5c36324a8362b81bea2cfae6c162a` |
| `acceptAdmin` | 6.32 | `396f9680404463fcad89d83db558fb9e28705f37adbb0ee531bd3f4355034268` |
| `pause` | 6.10 | `4eb2d7f7cab3ea70ea93f93fcfe9e79822f452fe3ecc8104e835152ac8525d67` |
| `unpause` | 6.13 | `a9157366410f491d02a059b9ed624c3c3ef2de70fa6c431534cda6789835ef99` |
| `withdrawNew` 1 XPORT | 6.56 | `d97a5faf396dcfe653c831659feb5d1ed1c8481d0da9201ee5d035b1c3c22642` |

## Checks

- Read-only checks after the deploy: 17 of 17.
- The auditor's read-only call battery: 62 of 62, state unchanged.
- Trial swap: 1 TPORT reached the burn address, 1 XPORT reached the sender, the contract holds no
  TPORT.
- The admin's `pause`, `unpause` and `withdrawNew` work.

## Verify

`GET https://node.mainnet.klever.org/address/<contract>`: `CodeHash`, decoded from base64,
equals the hash above.
