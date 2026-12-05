//! Tests on the klever-sc mock VM (rows marked "M" in the test matrix, docs/DESIGN.md §7).
//!
//! The mock VM runs Rust, not wasm, and misses part of the network's behaviour: KLV attached
//! alongside a KDA shows up as a `KLV` entry in the transfer list with `klv_value() == 0`, the
//! asset precision is not returned, and a failing on-chain transfer cannot be reproduced. Those
//! paths are checked on testnet.

use klever_sc::types::Address;
use klever_sc_scenario::imports::*;
use xport_migration::*;

const WASM: &str = "output/xport-migration.wasm";
const OLD: &[u8] = b"TPORT-278J";
const NEW: &[u8] = b"XPORT-2KLU";
const OTHER: &[u8] = b"OTHER-AAAA";
const BURN_BECH32: &str = "klv1000000000000000000000000000000000000000000000000000ql8r3r7";

const DAY: u64 = 24 * 3600;
const START: u64 = 1_800_000_000;
const DEADLINE: u64 = START + 151 * DAY;
const UNIT: u64 = 1_000_000;
const USER_OLD: u64 = 1_000 * UNIT;
const OWNER_NEW: u64 = 500_000 * UNIT;

struct Setup<B>
where
    B: 'static + Copy + Fn() -> xport_migration::ContractObj<DebugApi>,
{
    w: BlockchainStateWrapper,
    owner: Address,
    user: Address,
    user2: Address,
    stranger: Address,
    burn: Address,
    sc: ContractObjWrapper<xport_migration::ContractObj<DebugApi>, B>,
}

/// Accounts and an uninitialised contract. The owner holds the new token, users hold the old one.
fn accounts() -> Setup<impl 'static + Copy + Fn() -> xport_migration::ContractObj<DebugApi>> {
    let mut w = BlockchainStateWrapper::new();
    let zero = rust_biguint!(0);
    let owner = w.create_user_account(&zero);
    let user = w.create_user_account(&rust_biguint!(10 * UNIT));
    let user2 = w.create_user_account(&zero);
    let stranger = w.create_user_account(&zero);
    let burn = Address::from(BURN_ADDRESS);
    w.create_user_account_fixed_address(&burn, &zero);

    w.set_kda_balance(&owner, NEW, &rust_biguint!(OWNER_NEW));
    w.set_kda_balance(&owner, OLD, &rust_biguint!(USER_OLD));
    w.set_kda_balance(&user, OLD, &rust_biguint!(USER_OLD));
    w.set_kda_balance(&user, OTHER, &rust_biguint!(USER_OLD));
    w.set_kda_balance(&user, NEW, &rust_biguint!(USER_OLD));
    w.set_kda_balance(&user2, OLD, &rust_biguint!(USER_OLD));
    w.set_kda_balance(&stranger, NEW, &rust_biguint!(USER_OLD));
    w.set_block_timestamp(START);

    let sc = w.create_sc_account(&zero, Some(&owner), xport_migration::contract_obj, WASM);
    Setup { w, owner, user, user2, stranger, burn, sc }
}

type Sc = xport_migration::ContractObj<DebugApi>;

impl<B> Setup<B>
where
    B: 'static + Copy + Fn() -> Sc,
{
    fn init(&mut self, old: &[u8], new: &[u8], old_dec: u32, new_dec: u32, deadline: u64) -> TxResult {
        let (old, new) = (old.to_vec(), new.to_vec());
        self.w.execute_tx(&self.owner, &self.sc, &rust_biguint!(0), |sc| {
            sc.init(managed_token_id!(&old[..]), managed_token_id!(&new[..]), old_dec, new_dec, deadline);
        })
    }

    fn call(&mut self, caller: &Address, f: impl FnOnce(Sc)) -> TxResult {
        self.w.execute_tx(caller, &self.sc, &rust_biguint!(0), f)
    }

    fn pay(&mut self, caller: &Address, token: &[u8], amount: u64, f: impl FnOnce(Sc)) -> TxResult {
        self.w.execute_kda_transfer(caller, &self.sc, token, 0, &rust_biguint!(amount), f)
    }

    fn pay_many(&mut self, caller: &Address, transfers: &[(&[u8], u64)], f: impl FnOnce(Sc)) -> TxResult {
        let transfers: Vec<TxTokenTransfer> = transfers
            .iter()
            .map(|(token, amount)| TxTokenTransfer {
                token_identifier: token.to_vec(),
                nonce: 0,
                value: rust_biguint!(*amount),
            })
            .collect();
        self.w.execute_kda_multi_transfer(caller, &self.sc, &transfers, f)
    }

    fn fund(&mut self, amount: u64) -> TxResult {
        let owner = self.owner.clone();
        self.pay(&owner, NEW, amount, |sc| sc.fund())
    }

    fn unpause(&mut self) {
        let owner = self.owner.clone();
        self.call(&owner, |sc| sc.unpause()).assert_ok();
    }

    fn migrate(&mut self, caller: &Address, amount: u64) -> TxResult {
        self.pay(caller, OLD, amount, |sc| {
            sc.migrate();
        })
    }

    fn query(&mut self, f: impl FnOnce(Sc)) {
        self.w.execute_query(&self.sc, f).assert_ok();
    }

    fn balance(&self, address: &Address, token: &[u8]) -> num_bigint::BigUint {
        self.w.get_kda_balance(address, token, 0)
    }

    fn sc_address(&self) -> Address {
        self.sc.address_ref().clone()
    }
}

/// A deployed contract with precision 6 → 6, funded and open.
fn open(vault: u64) -> Setup<impl 'static + Copy + Fn() -> Sc> {
    open_with(6, 6, vault)
}

fn open_with(old_dec: u32, new_dec: u32, vault: u64) -> Setup<impl 'static + Copy + Fn() -> Sc> {
    let mut s = accounts();
    s.init(OLD, NEW, old_dec, new_dec, DEADLINE).assert_ok();
    if vault > 0 {
        s.fund(vault).assert_ok();
    }
    s.unpause();
    s
}

fn bech32_decode(address: &str) -> Vec<u8> {
    const CHARSET: &str = "qpzry9x8gf2tvdw0s3jn54khce6mua7l";
    let (hrp, data) = address.split_once('1').expect("separator");
    let values: Vec<u32> = data.chars().map(|c| CHARSET.find(c).expect("charset") as u32).collect();

    // bech32 checksum.
    let mut expanded: Vec<u32> = hrp.bytes().map(|b| (b >> 5) as u32).collect();
    expanded.push(0);
    expanded.extend(hrp.bytes().map(|b| (b & 31) as u32));
    expanded.extend(&values);
    let mut chk: u32 = 1;
    for v in expanded {
        let top = chk >> 25;
        chk = ((chk & 0x1ff_ffff) << 5) ^ v;
        for (i, g) in [0x3b6a_57b2u32, 0x2650_8e6d, 0x1ea1_19fa, 0x3d42_33dd, 0x2a14_62b3].iter().enumerate() {
            if (top >> i) & 1 == 1 {
                chk ^= g;
            }
        }
    }
    assert_eq!(chk, 1, "bech32 checksum");

    let (mut acc, mut bits, mut out) = (0u32, 0u32, Vec::new());
    for v in &values[..values.len() - 6] {
        acc = (acc << 5) | v;
        bits += 5;
        while bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 0xff) as u8);
        }
    }
    out
}

// ---- Burn address ----

#[test]
fn burn_address_constant_is_the_klever_black_hole() {
    assert_eq!(bech32_decode(BURN_BECH32), BURN_ADDRESS.to_vec());
    assert_ne!(BURN_ADDRESS, [0u8; 32], "not the zero address");

    let mut s = open(0);
    s.query(|sc| assert_eq!(sc.burn_address(), managed_address!(&Address::from(BURN_ADDRESS))));
}

// ---- init ----

#[test]
fn init_sets_state_and_starts_closed() {
    let mut s = accounts();
    s.init(OLD, NEW, 6, 6, DEADLINE).assert_ok();
    let owner = s.owner.clone();
    s.query(|sc| {
        assert_eq!(sc.old_token().get(), managed_token_id!(OLD));
        assert_eq!(sc.new_token().get(), managed_token_id!(NEW));
        assert_eq!(sc.old_decimals().get(), 6);
        assert_eq!(sc.new_decimals().get(), 6);
        assert_eq!(sc.deadline().get(), DEADLINE);
        assert_eq!(sc.admin().get(), managed_address!(&owner));
        assert_eq!(sc.pending_admin_or_zero(), ManagedAddress::zero());
        assert!(sc.is_paused());
        assert_eq!(sc.total_in().get(), managed_biguint!(0));
        assert_eq!(sc.total_out().get(), managed_biguint!(0));
        assert_eq!(sc.swap_count().get(), 0);
        assert_eq!(sc.vault_balance(), managed_biguint!(0));
    });

    // Closed until the admin opens it.
    s.fund(100 * UNIT).assert_ok();
    let user = s.user.clone();
    s.migrate(&user, UNIT).assert_user_error("migration is paused");
}

#[test]
fn init_rejects_bad_tokens_and_decimals() {
    accounts().init(OLD, OLD, 6, 6, DEADLINE).assert_user_error("tokens must differ");
    accounts().init(b"KLV", NEW, 6, 6, DEADLINE).assert_user_error("invalid old token");
    accounts().init(OLD, b"KLV", 6, 6, DEADLINE).assert_user_error("invalid new token");
    accounts().init(b"", NEW, 6, 6, DEADLINE).assert_user_error("invalid old token");
    accounts().init(b"tport-278j", NEW, 6, 6, DEADLINE).assert_user_error("invalid old token");
    accounts().init(OLD, b"XPORT", 6, 6, DEADLINE).assert_user_error("invalid new token");
    accounts().init(OLD, NEW, 9, 6, DEADLINE).assert_user_error("decimals above 8");
    accounts().init(OLD, NEW, 6, 18, DEADLINE).assert_user_error("decimals above 8");
    accounts().init(OLD, NEW, 8, 0, DEADLINE).assert_ok();
}

#[test]
fn init_bounds_deadline_relative_to_now() {
    accounts().init(OLD, NEW, 6, 6, START).assert_user_error("deadline too close");
    accounts().init(OLD, NEW, 6, 6, 0).assert_user_error("deadline too close");
    accounts().init(OLD, NEW, 6, 6, START + DAY - 1).assert_user_error("deadline too close");
    accounts().init(OLD, NEW, 6, 6, START + DAY).assert_ok();
    accounts().init(OLD, NEW, 6, 6, START + 155 * DAY).assert_ok();
    accounts().init(OLD, NEW, 6, 6, START + 155 * DAY + 1).assert_user_error("deadline too far");
    // Milliseconds instead of seconds.
    accounts().init(OLD, NEW, 6, 6, DEADLINE * 1000).assert_user_error("deadline too far");
}

// ---- migrate: success ----

#[test]
fn migrate_burns_old_and_pays_new_one_to_one() {
    let mut s = open(100_000 * UNIT);
    let (user, burn, sc_addr) = (s.user.clone(), s.burn.clone(), s.sc_address());
    let amount = 123 * UNIT + 456_789;

    s.migrate(&user, amount).assert_ok();

    assert_eq!(s.balance(&user, OLD), rust_biguint!(USER_OLD - amount));
    assert_eq!(s.balance(&user, NEW), rust_biguint!(USER_OLD + amount));
    assert_eq!(s.balance(&burn, OLD), rust_biguint!(amount));
    assert_eq!(s.balance(&sc_addr, OLD), rust_biguint!(0), "the contract keeps no old token");
    assert_eq!(s.balance(&sc_addr, NEW), rust_biguint!(100_000 * UNIT - amount));
    s.query(|sc| {
        assert_eq!(sc.total_in().get(), managed_biguint!(amount));
        assert_eq!(sc.total_out().get(), managed_biguint!(amount));
        assert_eq!(sc.migrated_by(&managed_address!(&user)).get(), managed_biguint!(amount));
        assert_eq!(sc.swap_count().get(), 1);
        assert_eq!(sc.vault_balance(), managed_biguint!(100_000 * UNIT - amount));
    });
}

#[test]
fn migrate_in_parts_and_by_several_holders_adds_up() {
    let mut s = open(100_000 * UNIT);
    let (user, user2, burn, sc_addr) = (s.user.clone(), s.user2.clone(), s.burn.clone(), s.sc_address());

    s.migrate(&user, 1).assert_ok();
    s.migrate(&user, 400 * UNIT).assert_ok();
    s.migrate(&user2, USER_OLD).assert_ok();
    s.migrate(&user, USER_OLD - 400 * UNIT - 1).assert_ok();

    assert_eq!(s.balance(&user, OLD), rust_biguint!(0));
    assert_eq!(s.balance(&user2, OLD), rust_biguint!(0));
    assert_eq!(s.balance(&user2, NEW), rust_biguint!(USER_OLD));
    assert_eq!(s.balance(&burn, OLD), rust_biguint!(2 * USER_OLD));
    assert_eq!(s.balance(&sc_addr, OLD), rust_biguint!(0));
    s.query(|sc| {
        assert_eq!(sc.total_in().get(), managed_biguint!(2 * USER_OLD));
        assert_eq!(sc.total_out().get(), managed_biguint!(2 * USER_OLD));
        assert_eq!(sc.migrated_by(&managed_address!(&user)).get(), managed_biguint!(USER_OLD));
        assert_eq!(sc.migrated_by(&managed_address!(&user2)).get(), managed_biguint!(USER_OLD));
        assert_eq!(sc.swap_count().get(), 4);
    });
}

// ---- migrate: pause and deadline ----

#[test]
fn pause_stops_migrate_and_unpause_reopens() {
    let mut s = open(1_000 * UNIT);
    let (owner, user) = (s.owner.clone(), s.user.clone());

    s.call(&owner, |sc| sc.pause()).assert_ok();
    s.query(|sc| assert!(sc.is_paused()));
    s.migrate(&user, UNIT).assert_user_error("migration is paused");
    assert_eq!(s.balance(&user, OLD), rust_biguint!(USER_OLD));

    s.unpause();
    s.migrate(&user, UNIT).assert_ok();
}

#[test]
fn deadline_closes_migrate_and_fund_but_not_withdraw() {
    let mut s = open(1_000 * UNIT);
    let (owner, user) = (s.owner.clone(), s.user.clone());

    s.w.set_block_timestamp(DEADLINE - 1);
    s.migrate(&user, UNIT).assert_ok();
    s.fund(UNIT).assert_ok();

    s.w.set_block_timestamp(DEADLINE);
    s.migrate(&user, UNIT).assert_user_error("migration ended");
    s.fund(UNIT).assert_user_error("migration ended");

    s.w.set_block_timestamp(DEADLINE + 365 * DAY);
    s.migrate(&user, UNIT).assert_user_error("migration ended");

    // The admin collects the remainder after the deadline.
    let left = 1_000 * UNIT;
    let before = s.balance(&owner, NEW);
    s.call(&owner, |sc| sc.withdraw_new(managed_biguint!(left))).assert_ok();
    assert_eq!(s.balance(&owner, NEW), before + rust_biguint!(left));
    s.query(|sc| assert_eq!(sc.vault_balance(), managed_biguint!(0)));
}

// ---- migrate: payment guards ----

#[test]
fn migrate_rejects_wrong_tokens() {
    let mut s = open(1_000 * UNIT);
    let user = s.user.clone();

    s.pay(&user, OTHER, UNIT, |sc| {
        sc.migrate();
    })
    .assert_user_error("only the old token is accepted");
    s.pay(&user, NEW, UNIT, |sc| {
        sc.migrate();
    })
    .assert_user_error("only the old token is accepted");

    assert_eq!(s.balance(&user, OTHER), rust_biguint!(USER_OLD));
    assert_eq!(s.balance(&user, NEW), rust_biguint!(USER_OLD));
    s.query(|sc| assert_eq!(sc.swap_count().get(), 0));
}

#[test]
fn migrate_rejects_klv_and_missing_or_multiple_transfers() {
    let mut s = open(1_000 * UNIT);
    let user = s.user.clone();

    // KLV only.
    s.w.execute_tx(&user, &s.sc, &rust_biguint!(UNIT), |sc| {
        sc.migrate();
    })
    .assert_user_error("KLV not accepted");

    // No payment.
    s.call(&user, |sc| {
        sc.migrate();
    })
    .assert_user_error("send exactly one transfer");

    // Old token together with KLV. In the mock VM KLV arrives as an entry in the transfer list
    // with `klv_value() == 0`, so the transfer-count guard fires. On chain the `klv_value()`
    // guard answers first with "KLV not accepted"; that is checked on testnet.
    s.pay_many(&user, &[(OLD, UNIT), (b"KLV", UNIT)], |sc| {
        sc.migrate();
    })
    .assert_user_error("send exactly one transfer");

    // Two transfers of the old token.
    s.pay_many(&user, &[(OLD, UNIT), (OLD, UNIT)], |sc| {
        sc.migrate();
    })
    .assert_user_error("send exactly one transfer");

    // Old token together with an unrelated token.
    s.pay_many(&user, &[(OLD, UNIT), (OTHER, UNIT)], |sc| {
        sc.migrate();
    })
    .assert_user_error("send exactly one transfer");

    assert_eq!(s.balance(&user, OLD), rust_biguint!(USER_OLD));
    s.query(|sc| assert_eq!(sc.swap_count().get(), 0));
}

// ---- Vault ----

#[test]
fn short_vault_rejects_whole_swap_and_refill_recovers() {
    let mut s = open(10 * UNIT);
    let (user, burn) = (s.user.clone(), s.burn.clone());

    s.migrate(&user, 10 * UNIT + 1).assert_user_error("not enough new token in vault");
    assert_eq!(s.balance(&user, OLD), rust_biguint!(USER_OLD), "the old token stayed with the holder");
    assert_eq!(s.balance(&burn, OLD), rust_biguint!(0));

    // Exactly the whole remainder: passes.
    s.migrate(&user, 10 * UNIT).assert_ok();
    s.query(|sc| assert_eq!(sc.vault_balance(), managed_biguint!(0)));
    s.migrate(&user, 1).assert_user_error("not enough new token in vault");

    // Refilled: the swap works again.
    s.fund(5 * UNIT).assert_ok();
    s.migrate(&user, 5 * UNIT).assert_ok();
    assert_eq!(s.balance(&burn, OLD), rust_biguint!(15 * UNIT));
}

#[test]
fn fund_accepts_only_the_new_token_from_anyone() {
    let mut s = open(0);
    let (user, stranger, sc_addr) = (s.user.clone(), s.stranger.clone(), s.sc_address());

    s.pay(&user, OLD, UNIT, |sc| sc.fund()).assert_user_error("only the new token is accepted");
    s.pay(&user, OTHER, UNIT, |sc| sc.fund()).assert_user_error("only the new token is accepted");
    s.w.execute_tx(&user, &s.sc, &rust_biguint!(UNIT), |sc| sc.fund())
        .assert_user_error("KLV not accepted");
    s.call(&user, |sc| sc.fund()).assert_user_error("send exactly one transfer");
    s.pay_many(&user, &[(NEW, UNIT), (b"KLV", UNIT)], |sc| sc.fund())
        .assert_user_error("send exactly one transfer");
    s.pay_many(&user, &[(NEW, UNIT), (NEW, UNIT)], |sc| sc.fund())
        .assert_user_error("send exactly one transfer");
    assert_eq!(s.balance(&sc_addr, NEW), rust_biguint!(0));

    // A stranger may fund; only the admin can withdraw.
    s.pay(&stranger, NEW, 7 * UNIT, |sc| sc.fund()).assert_ok();
    assert_eq!(s.balance(&sc_addr, NEW), rust_biguint!(7 * UNIT));
    s.call(&stranger, |sc| sc.withdraw_new(managed_biguint!(UNIT))).assert_user_error("only admin");
}

#[test]
fn withdraw_is_admin_only_and_bounded_by_balance() {
    let mut s = open(100 * UNIT);
    let (owner, user) = (s.owner.clone(), s.user.clone());

    s.call(&user, |sc| sc.withdraw_new(managed_biguint!(UNIT))).assert_user_error("only admin");
    s.call(&owner, |sc| sc.withdraw_new(managed_biguint!(0))).assert_user_error("zero amount");
    s.call(&owner, |sc| sc.withdraw_new(managed_biguint!(100 * UNIT + 1)))
        .assert_user_error("not enough new token in vault");

    let before = s.balance(&owner, NEW);
    s.call(&owner, |sc| sc.withdraw_new(managed_biguint!(40 * UNIT))).assert_ok();
    assert_eq!(s.balance(&owner, NEW), before + rust_biguint!(40 * UNIT));
    s.query(|sc| assert_eq!(sc.vault_balance(), managed_biguint!(60 * UNIT)));

    // A withdrawal does not block swaps within the remainder and leaves the swap counters alone.
    s.migrate(&user, 60 * UNIT).assert_ok();
    s.query(|sc| assert_eq!(sc.total_out().get(), managed_biguint!(60 * UNIT)));
}

// ---- Precision ----

#[test]
fn equal_decimals_convert_one_to_one() {
    let mut s = open(0);
    s.query(|sc| {
        assert_eq!(sc.quote(managed_biguint!(1)), managed_biguint!(1));
        assert_eq!(sc.quote(managed_biguint!(UNIT)), managed_biguint!(UNIT));
        assert_eq!(sc.quote(managed_biguint!(426_169_705_892)), managed_biguint!(426_169_705_892));
    });
    s.w.execute_query(&s.sc, |sc| {
        sc.quote(managed_biguint!(0));
    })
    .assert_user_error("zero amount");
}

#[test]
fn higher_old_precision_divides_and_rejects_dust() {
    // 8 decimals → 6: 1 new raw unit = 100 old raw units.
    let mut s = open_with(8, 6, 1_000 * UNIT);
    let (user, burn) = (s.user.clone(), s.burn.clone());

    s.query(|sc| assert_eq!(sc.quote(managed_biguint!(12_300)), managed_biguint!(123)));
    for dust in [1u64, 99, 101, 12_345] {
        s.w.execute_query(&s.sc, |sc| {
            sc.quote(managed_biguint!(dust));
        })
        .assert_user_error("amount has dust below new token precision");
        s.migrate(&user, dust).assert_user_error("amount has dust below new token precision");
    }
    assert_eq!(s.balance(&user, OLD), rust_biguint!(USER_OLD));

    s.migrate(&user, 12_300).assert_ok();
    assert_eq!(s.balance(&user, NEW), rust_biguint!(USER_OLD + 123));
    assert_eq!(s.balance(&burn, OLD), rust_biguint!(12_300));
    s.query(|sc| {
        assert_eq!(sc.total_in().get(), managed_biguint!(12_300));
        assert_eq!(sc.total_out().get(), managed_biguint!(123));
    });
}

#[test]
fn lower_old_precision_multiplies() {
    // 4 decimals → 6: 1 old raw unit = 100 new raw units.
    let mut s = open_with(4, 6, 1_000 * UNIT);
    let (user, burn) = (s.user.clone(), s.burn.clone());

    s.query(|sc| assert_eq!(sc.quote(managed_biguint!(7)), managed_biguint!(700)));
    s.migrate(&user, 7).assert_ok();
    assert_eq!(s.balance(&user, NEW), rust_biguint!(USER_OLD + 700));
    assert_eq!(s.balance(&burn, OLD), rust_biguint!(7));

    // The vault covers exactly 10,000,000 old raw units.
    s.migrate(&user, 10 * UNIT).assert_user_error("not enough new token in vault");
}

#[test]
fn scale_covers_the_whole_precision_range() {
    let mut s = open(0);
    s.query(|sc| {
        let one = managed_biguint!(1);
        assert_eq!(sc.scale(&one, 0, 8), managed_biguint!(100_000_000));
        assert_eq!(sc.scale(&one, 8, 8), managed_biguint!(1));
        assert_eq!(sc.scale(&one, 0, 0), managed_biguint!(1));
        assert_eq!(sc.scale(&managed_biguint!(100_000_000), 8, 0), managed_biguint!(1));
        assert_eq!(sc.scale(&managed_biguint!(300_000_000), 8, 0), managed_biguint!(3));
        assert_eq!(sc.scale(&managed_biguint!(5_000), 6, 3), managed_biguint!(5));
        assert_eq!(sc.scale(&managed_biguint!(5), 3, 6), managed_biguint!(5_000));
    });
    s.w.execute_query(&s.sc, |sc| {
        sc.scale(&managed_biguint!(99_999_999), 8, 0);
    })
    .assert_user_error("amount has dust below new token precision");
}

// ---- Admin ----

#[test]
fn strangers_cannot_use_admin_endpoints() {
    let mut s = open(100 * UNIT);
    let stranger = s.stranger.clone();
    let candidate = s.user2.clone();

    s.call(&stranger, |sc| sc.pause()).assert_user_error("only admin");
    s.call(&stranger, |sc| sc.unpause()).assert_user_error("only admin");
    s.call(&stranger, |sc| sc.withdraw_new(managed_biguint!(1))).assert_user_error("only admin");
    s.call(&stranger, |sc| sc.propose_admin(managed_address!(&candidate))).assert_user_error("only admin");
    s.call(&stranger, |sc| sc.cancel_admin_proposal()).assert_user_error("only admin");
    s.call(&stranger, |sc| sc.accept_admin()).assert_user_error("no admin proposal");

    s.query(|sc| assert!(!sc.is_paused()));
}

#[test]
fn admin_handover_takes_two_steps() {
    let mut s = open(100 * UNIT);
    let (owner, next, stranger) = (s.owner.clone(), s.user2.clone(), s.stranger.clone());

    s.call(&owner, |sc| sc.propose_admin(ManagedAddress::zero())).assert_user_error("candidate is zero address");
    s.call(&owner, |sc| sc.propose_admin(managed_address!(&owner))).assert_user_error("candidate is already admin");
    s.call(&next, |sc| sc.accept_admin()).assert_user_error("no admin proposal");

    s.call(&owner, |sc| sc.propose_admin(managed_address!(&next))).assert_ok();
    s.query(|sc| assert_eq!(sc.pending_admin_or_zero(), managed_address!(&next)));

    // Until acceptance the previous admin keeps the rights.
    s.call(&stranger, |sc| sc.accept_admin()).assert_user_error("only proposed admin");
    s.call(&next, |sc| sc.pause()).assert_user_error("only admin");
    s.call(&owner, |sc| sc.pause()).assert_ok();
    s.call(&owner, |sc| sc.unpause()).assert_ok();

    s.call(&next, |sc| sc.accept_admin()).assert_ok();
    s.query(|sc| {
        assert_eq!(sc.admin().get(), managed_address!(&next));
        assert_eq!(sc.pending_admin_or_zero(), ManagedAddress::zero());
    });

    // The new admin is in control, the previous one is not; accepting twice is impossible.
    s.call(&owner, |sc| sc.pause()).assert_user_error("only admin");
    s.call(&owner, |sc| sc.withdraw_new(managed_biguint!(1))).assert_user_error("only admin");
    s.call(&next, |sc| sc.accept_admin()).assert_user_error("no admin proposal");
    s.call(&next, |sc| sc.pause()).assert_ok();
    s.call(&next, |sc| sc.withdraw_new(managed_biguint!(100 * UNIT))).assert_ok();
    assert_eq!(s.balance(&next, NEW), rust_biguint!(100 * UNIT));
}

#[test]
fn admin_proposal_can_be_cancelled_or_replaced() {
    let mut s = open(0);
    let (owner, first, second) = (s.owner.clone(), s.user2.clone(), s.stranger.clone());

    s.call(&owner, |sc| sc.propose_admin(managed_address!(&first))).assert_ok();
    s.call(&owner, |sc| sc.cancel_admin_proposal()).assert_ok();
    s.call(&first, |sc| sc.accept_admin()).assert_user_error("no admin proposal");

    s.call(&owner, |sc| sc.propose_admin(managed_address!(&first))).assert_ok();
    s.call(&owner, |sc| sc.propose_admin(managed_address!(&second))).assert_ok();
    s.call(&first, |sc| sc.accept_admin()).assert_user_error("only proposed admin");
    s.call(&second, |sc| sc.accept_admin()).assert_ok();
    s.query(|sc| assert_eq!(sc.admin().get(), managed_address!(&second)));
}

// ---- Upgrade (upgradeable testnet instances only) ----

#[test]
fn upgrade_closes_the_exchange_and_keeps_state() {
    let mut s = open(100 * UNIT);
    let (owner, user) = (s.owner.clone(), s.user.clone());
    s.migrate(&user, 3 * UNIT).assert_ok();

    s.call(&owner, |sc| sc.upgrade()).assert_ok();

    s.migrate(&user, UNIT).assert_user_error("migration is paused");
    s.query(|sc| {
        assert!(sc.is_paused());
        assert_eq!(sc.old_token().get(), managed_token_id!(OLD));
        assert_eq!(sc.new_token().get(), managed_token_id!(NEW));
        assert_eq!(sc.deadline().get(), DEADLINE);
        assert_eq!(sc.admin().get(), managed_address!(&owner));
        assert_eq!(sc.total_in().get(), managed_biguint!(3 * UNIT));
        assert_eq!(sc.swap_count().get(), 1);
        assert_eq!(sc.vault_balance(), managed_biguint!(97 * UNIT));
    });

    s.unpause();
    s.migrate(&user, UNIT).assert_ok();
}

// ---- Gaps found by the internal audit (report XM-I-4) ----

/// Indexed topics of the first event with this name, without the name itself.
fn event_topics(result: &TxResult, name: &str) -> Vec<Vec<u8>> {
    let log = result
        .result_logs
        .iter()
        .find(|log| log.topics.first().map(|topic| topic.as_slice()) == Some(name.as_bytes()))
        .unwrap_or_else(|| panic!("no `{name}` event"));
    log.topics[1..].to_vec()
}

/// An amount as an indexed topic: big-endian without leading zeros; zero is empty.
fn amount_topic(amount: u64) -> Vec<u8> {
    if amount == 0 {
        return Vec::new();
    }
    rust_biguint!(amount).to_bytes_be()
}

fn address_topic(address: &Address) -> Vec<u8> {
    address.as_bytes().to_vec()
}

#[test]
fn a_payment_with_a_nonce_is_rejected() {
    // Both tokens are fungible. A transfer that carries a nonce is refused even when the
    // identifier matches; a fungible asset on chain cannot produce one, so this is mock-only.
    let mut s = open(100 * UNIT);
    let (user, burn, sc_addr) = (s.user.clone(), s.burn.clone(), s.sc_address());
    s.w.set_nft_balance(&user, OLD, 1, &rust_biguint!(5 * UNIT), &Vec::<u8>::new());
    s.w.set_nft_balance(&user, NEW, 1, &rust_biguint!(5 * UNIT), &Vec::<u8>::new());

    s.w.execute_kda_transfer(&user, &s.sc, OLD, 1, &rust_biguint!(UNIT), |sc| {
        sc.migrate();
    })
    .assert_user_error("only fungible token accepted");
    s.w.execute_kda_transfer(&user, &s.sc, NEW, 1, &rust_biguint!(UNIT), |sc| sc.fund())
        .assert_user_error("only fungible token accepted");

    assert_eq!(s.w.get_kda_balance(&user, OLD, 1), rust_biguint!(5 * UNIT));
    assert_eq!(s.w.get_kda_balance(&user, NEW, 1), rust_biguint!(5 * UNIT));
    assert_eq!(s.balance(&burn, OLD), rust_biguint!(0));
    assert_eq!(s.balance(&sc_addr, NEW), rust_biguint!(100 * UNIT));
    s.query(|sc| assert_eq!(sc.swap_count().get(), 0));
}

#[test]
fn fund_rejects_a_zero_amount() {
    // In `migrate` a zero is caught twice (payment and conversion); in `fund` only the payment
    // check sees it.
    let mut s = open(0);
    let user = s.user.clone();
    s.pay(&user, NEW, 0, |sc| sc.fund()).assert_user_error("zero amount");
}

#[test]
fn migrated_by_records_the_old_token_amount_at_any_precision() {
    // 8 → 6: 12,300 old raw units pay 123 new raw units; the holder's record is the old amount.
    let mut s = open_with(8, 6, 1_000 * UNIT);
    let user = s.user.clone();
    s.migrate(&user, 12_300).assert_ok();
    s.query(|sc| {
        assert_eq!(sc.migrated_by(&managed_address!(&user)).get(), managed_biguint!(12_300));
    });

    // 6 → 8: 5 old raw units pay 500 new raw units.
    let mut s = open_with(6, 8, 1_000 * UNIT);
    let user = s.user.clone();
    s.migrate(&user, 5).assert_ok();
    assert_eq!(s.balance(&user, NEW), rust_biguint!(USER_OLD + 500));
    s.query(|sc| {
        assert_eq!(sc.migrated_by(&managed_address!(&user)).get(), managed_biguint!(5));
        assert_eq!(sc.total_in().get(), managed_biguint!(5));
        assert_eq!(sc.total_out().get(), managed_biguint!(500));
    });
}

#[test]
fn money_events_carry_the_address_and_the_amounts() {
    // Unequal precision, so that `migrated` shows which amount is which.
    let mut s = open_with(8, 6, 0);
    let (owner, user) = (s.owner.clone(), s.user.clone());

    let funded = s.fund(1_000 * UNIT);
    funded.assert_ok();
    assert_eq!(
        event_topics(&funded, "funded"),
        vec![address_topic(&owner), amount_topic(1_000 * UNIT)]
    );

    let migrated = s.migrate(&user, 12_300);
    migrated.assert_ok();
    assert_eq!(
        event_topics(&migrated, "migrated"),
        vec![address_topic(&user), amount_topic(12_300), amount_topic(123)]
    );

    let withdrawn = s.call(&owner, |sc| sc.withdraw_new(managed_biguint!(7 * UNIT)));
    withdrawn.assert_ok();
    assert_eq!(
        event_topics(&withdrawn, "withdrawn"),
        vec![address_topic(&owner), amount_topic(7 * UNIT)]
    );
}

// ---- Invariants ----

#[test]
fn invariants_hold_over_a_mixed_sequence() {
    let mut s = open(300 * UNIT);
    let (owner, user, user2, burn, sc_addr) =
        (s.owner.clone(), s.user.clone(), s.user2.clone(), s.burn.clone(), s.sc_address());
    let mut funded = 300 * UNIT;
    let mut withdrawn = 0u64;
    let mut swapped = 0u64;

    let steps: [(u8, u64); 12] = [
        (0, 10 * UNIT),
        (1, 250 * UNIT),
        (0, 50 * UNIT), // the vault is short
        (2, 100 * UNIT),
        (0, 50 * UNIT),
        (3, 20 * UNIT),
        (1, 1),
        (4, 0),
        (0, UNIT), // paused
        (5, 0),
        (0, 77),
        (1, 69 * UNIT),
    ];
    for (kind, amount) in steps {
        match kind {
            0 | 1 => {
                // A swap may fail (pause, short vault): count only the successful ones.
                let who = if kind == 0 { user.clone() } else { user2.clone() };
                if s.migrate(&who, amount).result_status == 0 {
                    swapped += amount;
                }
            }
            2 => {
                s.fund(amount).assert_ok();
                funded += amount;
            }
            3 => {
                s.call(&owner, |sc| sc.withdraw_new(managed_biguint!(amount))).assert_ok();
                withdrawn += amount;
            }
            4 => s.call(&owner, |sc| sc.pause()).assert_ok(),
            _ => s.unpause(),
        }

        // After every step: the contract holds no old token, everything received sits on the
        // burn address, exactly as much was paid out, and vault = funded − withdrawn − paid.
        assert_eq!(s.balance(&sc_addr, OLD), rust_biguint!(0));
        assert_eq!(s.balance(&burn, OLD), rust_biguint!(swapped));
        assert_eq!(s.balance(&sc_addr, NEW), rust_biguint!(funded - withdrawn - swapped));
        s.query(|sc| {
            assert_eq!(sc.total_in().get(), managed_biguint!(swapped));
            assert_eq!(sc.total_out().get(), managed_biguint!(swapped));
        });
    }
    assert_eq!(swapped, 10 * UNIT + 250 * UNIT + 50 * UNIT + 1 + 77 + 69 * UNIT);
}
