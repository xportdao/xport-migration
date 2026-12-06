# Mainnet deployment

## Vesting contract (`contract-v2`)

| | |
|---|---|
| Contract | `klv1qqqqqqqqqqqqqpgq685m4p4t3lv9wyccaut5d9hyc2ah3k3wvevs2wqsea` |
| `CodeHash` | `7c64cf4df21e7dc33d2f49a651ec46ba0b9bda41b2291a4fd1e2401f4f174a36` (blake2b-256 of `contract-v2/output/xport-migration-v2.wasm`, tag `audit-v2-1`) |
| `CodeMetadata` | `0400`: readable, not upgradeable, not payable |
| `init` | `TPORT-278J`, `XPORT-2KLU`, `6`, `6`, `1809561599`, 33 instant limits (address, amount), total 74,788.555826 XPORT |
| Vesting | linear from 2026-12-05 17:32:32 UTC (deploy block) to the deadline |
| Deadline | 2027-05-05 23:59:59 UTC; `claim` stays open after it |
| Admin | `klv1whe8z8zmcdkyxnk6w66mqry4m9a6yy6k3fc8z5mj2rpx4uul5njq5ah4v7` |

### Transactions, 2026-12-05

| Call | Fee, KLV | Transaction |
|---|---|---|
| deploy | 193.58 | `eb7cf838065f2f9fe05bbc883cb8608da4b147c6b0eed8b003101413d4a41340` |
| `fund` 2 XPORT | 6.50 | `3d777452bf1c795d3481176d5976e478bd827beecf711db0edea4880e3dd9526` |
| `unpause` | 6.38 | `652d88803eb9a07fa69faebd655c7f589994d898bab14fbb833452fbdc1b8fa8` |
| `migrate` 1 TPORT, address without a limit | 8.62 | `73db48fd5b30018a5eacf093183da642f2f5c87097449cf5234e2e379473a3ab` |
| `claim` | 7.07 | `962f1ac82ae97ce49d2b1c18eb5ea85cae93a854463a29de5f9c905df12aa2be` |
| `withdrawNew` 0.000001 XPORT | 6.79 | `3d77d67da1ff505a91babedfdfcb448dae27de8d26d0016441b9f0af78b7eadb` |
| `pause` | 6.36 | `01e6b20f23048f848845f887059bdf1e59668021fb5515ed6d70ec020f4e01e1` |
| `proposeAdmin` to the admin above | 7.31 | `2ebd488988250ad56ff503b17b65ba508921e29c074f26ad71a852d28ab72f92` |
| `acceptAdmin` | 6.58 | `9ace1e7d6d707a6b69751372a82ab143f26a74fb4eefa74f88f7970dbd47b948` |
| `unpause` | 6.38 | `fee2d277831d1d55ca0441f215c5c300920a8cc5321e8ce9c0a5cce598a277fe` |
| `unpause` | 6.37 | `d0a18926b23ed1206fab332f39b3f40a239cd10baa3ef170186946cf69e9a465` |
| `fund` 1,000 XPORT | 6.50 | `ad50c475df4484424b863703b69c82d55e7c735fa6cadcdd99970451656ff9d9` |
| `migrate` 1 TPORT, address with a limit | 8.30 | `bbcd660ba7ec67aacaceb17768fc5172ed7292ede298a9c6d1751a2a556caa9d` |
| `pause` | 6.36 | `3eb00e0e804b1981213ce2e8ba69c5a184faa6e3de4b3526fd7b368064ebb530` |

### Funding and opening, 2026-12-06

| Call | Fee, KLV | Transaction |
|---|---|---|
| `fund` 425,067 XPORT | 6.50 | `803bfde13f6807ef2b31ee65d625d27bf36ccfcb343ed74766d048d3cad46b65` |
| `unpause`, 16:49:24 UTC | 6.38 | `cf007c7c37c4118f3d34e44edec135a5d6fd78afe0989b9ea7d298f1e206b2c3` |
| `migrate` 11,613.175753 TPORT, address with a limit | 8.92 | `baad8876bd45fc8523578da5b437738207d1490e586f1460743d5d963fbc992f` |
| `pause`, 18:04:32 UTC | 6.36 | `d46194cd281767007f9cc01d2b53e72cfe2cbda5cb91af89c256ddfedec2c173` |
| `unpause`, 18:07:32 UTC | 6.38 | `ec2e1013978c4cec9dc18b0d9a568a9bd3f9a84a6ef94c1294ad8c1f9f60476a` |

Vault 426,067.999871 XPORT after the funding: everything the contract can owe, 426,067.705764
XPORT, is covered. The swap above paid the rest of the limit, 1,774.491349 XPORT, at once, vested
9,838.684404 and released 63.613668 of it, equal to the schedule at the block time.

### Checks

- Read-only checks after the deploy: 30 of 30, among them every instant limit.
- The auditor's read-only call battery: 92 of 92, state unchanged.
- Swap without a limit: 1 TPORT reached the burn address, 1 XPORT went to vesting, the unlocked
  part was paid at once; `claim` paid the unlocked rest. Both equal the schedule at the block time.
- Swap with a limit: 1 XPORT paid at once, nothing to vesting.
- The admin's `pause`, `unpause` and `withdrawNew` work.

## First contract (`contract`): paused and empty

| | |
|---|---|
| Contract | `klv1qqqqqqqqqqqqqpgqdq67w5qg84826d5v2x53j52r9qatpgp7vevsjun9x8` |
| `CodeHash` | `0732d575f1fd2153f7580e5b4e505c0015beef57a20da263c80bbae4b3318c26` (blake2b-256 of `contract/output/xport-migration.wasm`, tag `audit-1`) |
| `CodeMetadata` | `0400`: readable, not upgradeable, not payable |
| `init` | `TPORT-278J`, `XPORT-2KLU`, `6`, `6`, `1809561599` |
| Deadline | 2027-05-05 23:59:59 UTC |
| Admin | `klv1whe8z8zmcdkyxnk6w66mqry4m9a6yy6k3fc8z5mj2rpx4uul5njq5ah4v7` |

### Transactions, 2026-12-05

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
| `migrate` 100 TPORT | 7.73 | `476952b74ba2f6d228d4d7a6a673b44c7910bdfac785516646e059b1b9ccff5b` |
| `pause` | 6.10 | `ee2c8add9e5ea72b711f186fd3a37fd67ee0fb4371ccc3877a765d14738afce6` |
| `withdrawNew` 49,908 XPORT | 6.59 | `4fb6acd5eb417f9d82530aa7f2a13f1c9af50b7f9e222d032d87ff33d80c0777` |
| `unpause` | 6.13 | `74ba32d02bb0f1c9b734bd901643b2107cdae80acec4beb82348bdfcc7c33b84` |
| `pause` | 6.10 | `3533e9f4126e6b981b2dc8c2aad3534c5f057ed20d92093ad609b059c78915a2` |

### Checks

- Read-only checks after the deploy: 17 of 17.
- The auditor's read-only call battery: 62 of 62, state unchanged.
- Trial swap: 1 TPORT reached the burn address, 1 XPORT reached the sender, the contract holds no
  TPORT.
- The admin's `pause`, `unpause` and `withdrawNew` work.

## Verify

`GET https://node.mainnet.klever.org/address/<contract>`: `CodeHash`, decoded from base64,
equals the hash above.
