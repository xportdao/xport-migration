//! Tests on the klever-sc mock VM.
//!
//! The mock VM runs Rust, not wasm, and misses part of the network's behaviour: KLV attached
//! alongside a KDA shows up as a `KLV` entry in the transfer list with `klv_value() == 0`, the
//! asset precision is not returned, payable flags are not enforced, and a failing on-chain
//! transfer cannot be reproduced. Those paths are checked on testnet.

use klever_sc::types::Address;
use klever_sc_scenario::imports::*;
use xport_migration_v2::*;

const WASM: &str = "output/xport-migration-v2.wasm";
const OLD: &[u8] = b"TPORT-278J";
const NEW: &[u8] = b"XPORT-2KLU";
const OTHER: &[u8] = b"OTHER-AAAA";
const BURN_BECH32: &str = "klv1000000000000000000000000000000000000000000000000000ql8r3r7";

const DAY: u64 = 24 * 3600;
const START: u64 = 1_800_000_000;
/// 151 days: 151 vested units unlock one unit a day.
const PERIOD: u64 = 151 * DAY;
const DEADLINE: u64 = START + PERIOD;
const UNIT: u64 = 1_000_000;
const USER_OLD: u64 = 1_000 * UNIT;
const OWNER_NEW: u64 = 500_000 * UNIT;
/// A cap above every swap: the tests that do not exercise vesting pay everything at once.
const BIG_CAP: u64 = 10_000_000 * UNIT;
const USER_CAP: u64 = 100 * UNIT;
const USER2_CAP: u64 = 30 * UNIT;

type Sc = xport_migration_v2::ContractObj<DebugApi>;

struct Setup<B>
where
    B: 'static + Copy + Fn() -> Sc,
{
    w: BlockchainStateWrapper,
    owner: Address,
    user: Address,
    user2: Address,
    stranger: Address,
    burn: Address,
    sc: ContractObjWrapper<Sc, B>,
}

/// Accounts and an uninitialised contract. The owner holds the new token, the others hold the
/// old one.
fn accounts() -> Setup<impl 'static + Copy + Fn() -> Sc> {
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
    w.set_kda_balance(&stranger, OLD, &rust_biguint!(USER_OLD));
    w.set_kda_balance(&stranger, NEW, &rust_biguint!(USER_OLD));
    w.set_block_timestamp(START);

    let sc = w.create_sc_account(&zero, Some(&owner), xport_migration_v2::contract_obj, WASM);
    Setup { w, owner, user, user2, stranger, burn, sc }
}

impl<B> Setup<B>
where
    B: 'static + Copy + Fn() -> Sc,
{
    fn init(&mut self, old: &[u8], new: &[u8], old_dec: u32, new_dec: u32, deadline: u64) -> TxResult {
        self.init_with(old, new, old_dec, new_dec, deadline, &[])
    }

    fn init_with(
        &mut self,
        old: &[u8],
        new: &[u8],
        old_dec: u32,
        new_dec: u32,
        deadline: u64,
        caps: &[(Address, u64)],
    ) -> TxResult {
        let (old, new, caps) = (old.to_vec(), new.to_vec(), caps.to_vec());
        self.w.execute_tx(&self.owner, &self.sc, &rust_biguint!(0), |sc| {
            let mut list: MultiValueEncoded<DebugApi, MultiValue2<ManagedAddress<DebugApi>, BigUint<DebugApi>>> =
                MultiValueEncoded::new();
            for (address, cap) in &caps {
                list.push((managed_address!(address), managed_biguint!(*cap)).into());
            }
            sc.init(managed_token_id!(&old[..]), managed_token_id!(&new[..]), old_dec, new_dec, deadline, list);
        })
    }

    /// Deploys with `caps` at precision 6 → 6, funds the vault and opens the swap.
    fn open_caps(&mut self, caps: &[(Address, u64)], vault: u64) {
        self.init_with(OLD, NEW, 6, 6, DEADLINE, caps).assert_ok();
        if vault > 0 {
            self.fund(vault).assert_ok();
        }
        self.unpause();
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

    fn pause(&mut self) {
        let owner = self.owner.clone();
        self.call(&owner, |sc| sc.pause()).assert_ok();
    }

    fn migrate(&mut self, caller: &Address, amount: u64) -> TxResult {
        self.pay(caller, OLD, amount, |sc| {
            sc.migrate();
        })
    }

    fn claim(&mut self, caller: &Address) -> TxResult {
        self.call(caller, |sc| {
            sc.claim();
        })
    }

    fn query(&mut self, f: impl FnOnce(Sc)) {
        self.w.execute_query(&self.sc, f).assert_ok();
    }

    /// A view that returns an amount, as `u64`.
    fn read(&mut self, f: impl FnOnce(Sc) -> BigUint<DebugApi>) -> u64 {
        let mut out = 0;
        self.query(|sc| out = f(sc).to_u64().expect("fits u64"));
        out
    }

    fn claimable(&mut self, who: &Address) -> u64 {
        let who = who.clone();
        self.read(|sc| sc.get_claimable(managed_address!(&who)))
    }

    /// `quoteFor` as `(immediate, to_vest, paid now)`.
    fn quote_for(&mut self, who: &Address, amount_in: u64) -> (u64, u64, u64) {
        let who = who.clone();
        let mut out = (0, 0, 0);
        self.query(|sc| {
            let (a, b, c) = sc.quote_for(managed_address!(&who), managed_biguint!(amount_in)).into_tuple();
            out = (a.to_u64().unwrap(), b.to_u64().unwrap(), c.to_u64().unwrap());
        });
        out
    }

    fn balance(&self, address: &Address, token: &[u8]) -> num_bigint::BigUint {
        self.w.get_kda_balance(address, token, 0)
    }

    fn sc_address(&self) -> Address {
        self.sc.address_ref().clone()
    }
}

/// Deployed at precision 6 → 6 with a cap above every swap for `user` and `user2`, funded and open.
fn open(vault: u64) -> Setup<impl 'static + Copy + Fn() -> Sc> {
    open_with(6, 6, vault)
}

fn open_with(old_dec: u32, new_dec: u32, vault: u64) -> Setup<impl 'static + Copy + Fn() -> Sc> {
    let mut s = accounts();
    let caps = [(s.user.clone(), BIG_CAP), (s.user2.clone(), BIG_CAP)];
    s.init_with(OLD, NEW, old_dec, new_dec, DEADLINE, &caps).assert_ok();
    if vault > 0 {
        s.fund(vault).assert_ok();
    }
    s.unpause();
    s
}

/// Deployed with `USER_CAP` for `user` and `USER2_CAP` for `user2`; `stranger` is not on the list.
fn vesting(vault: u64) -> Setup<impl 'static + Copy + Fn() -> Sc> {
    let mut s = accounts();
    let caps = [(s.user.clone(), USER_CAP), (s.user2.clone(), USER2_CAP)];
    s.open_caps(&caps, vault);
    s
}

/// The contract's schedule, computed independently.
fn unlocked(vested: u64, at: u64) -> u64 {
    if at >= DEADLINE {
        vested
    } else if at <= START {
        0
    } else {
        (vested as u128 * (at - START) as u128 / PERIOD as u128) as u64
    }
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

/// Indexed topics of the first event with this name, without the name itself.
fn event_topics(result: &TxResult, name: &str) -> Vec<Vec<u8>> {
    let log = result
        .result_logs
        .iter()
        .find(|log| log.topics.first().map(|topic| topic.as_slice()) == Some(name.as_bytes()))
        .unwrap_or_else(|| panic!("no `{name}` event"));
    log.topics[1..].to_vec()
}

fn has_event(result: &TxResult, name: &str) -> bool {
    result
        .result_logs
        .iter()
        .any(|log| log.topics.first().map(|topic| topic.as_slice()) == Some(name.as_bytes()))
}

/// A number as an indexed topic: big-endian without leading zeros; zero is empty.
fn num_topic(value: u64) -> Vec<u8> {
    if value == 0 {
        return Vec::new();
    }
    rust_biguint!(value).to_bytes_be()
}

fn address_topic(address: &Address) -> Vec<u8> {
    address.as_bytes().to_vec()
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
        assert_eq!(sc.vesting_start().get(), START);
        assert_eq!(sc.total_caps().get(), managed_biguint!(0));
        assert_eq!(sc.admin().get(), managed_address!(&owner));
        assert_eq!(sc.pending_admin_or_zero(), ManagedAddress::zero());
        assert!(sc.is_paused());
        assert_eq!(sc.total_in().get(), managed_biguint!(0));
        assert_eq!(sc.total_out(), managed_biguint!(0));
        assert_eq!(sc.outstanding(), managed_biguint!(0));
        assert_eq!(sc.swap_count().get(), 0);
        assert_eq!(sc.vault_balance(), managed_biguint!(0));
    });

    // Closed until the admin opens it.
    s.fund(100 * UNIT).assert_ok();
    let user = s.user.clone();
    s.migrate(&user, UNIT).assert_user_error("migration is paused");
    s.claim(&user).assert_user_error("migration is paused");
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

#[test]
fn init_records_the_immediate_caps() {
    let mut s = accounts();
    let (owner, user, user2, stranger) = (s.owner.clone(), s.user.clone(), s.user2.clone(), s.stranger.clone());

    let result = s.init_with(OLD, NEW, 6, 6, DEADLINE, &[(user.clone(), USER_CAP), (user2.clone(), USER2_CAP)]);
    result.assert_ok();
    assert_eq!(
        event_topics(&result, "initialized"),
        vec![
            OLD.to_vec(),
            NEW.to_vec(),
            address_topic(&owner),
            num_topic(START),
            num_topic(DEADLINE),
            num_topic(2),
            num_topic(USER_CAP + USER2_CAP),
        ]
    );
    s.query(|sc| {
        assert_eq!(sc.immediate_left(&managed_address!(&user)).get(), managed_biguint!(USER_CAP));
        assert_eq!(sc.immediate_left(&managed_address!(&user2)).get(), managed_biguint!(USER2_CAP));
        assert!(sc.immediate_left(&managed_address!(&stranger)).is_empty());
        assert_eq!(sc.total_caps().get(), managed_biguint!(USER_CAP + USER2_CAP));
    });
}

#[test]
fn init_rejects_bad_caps() {
    let mut s = accounts();
    let (user, user2) = (s.user.clone(), s.user2.clone());

    s.init_with(OLD, NEW, 6, 6, DEADLINE, &[(Address::zero(), UNIT)])
        .assert_user_error("cap for zero address");
    s.init_with(OLD, NEW, 6, 6, DEADLINE, &[(user.clone(), UNIT), (user2.clone(), 0)])
        .assert_user_error("zero cap");
    s.init_with(OLD, NEW, 6, 6, DEADLINE, &[(user.clone(), UNIT), (user2.clone(), UNIT), (user.clone(), 2 * UNIT)])
        .assert_user_error("duplicate address");

    // The failed attempts left nothing behind.
    s.init_with(OLD, NEW, 6, 6, DEADLINE, &[(user.clone(), 3 * UNIT)]).assert_ok();
    s.query(|sc| {
        assert_eq!(sc.immediate_left(&managed_address!(&user)).get(), managed_biguint!(3 * UNIT));
        assert!(sc.immediate_left(&managed_address!(&user2)).is_empty());
        assert_eq!(sc.total_caps().get(), managed_biguint!(3 * UNIT));
    });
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
        assert_eq!(sc.total_out(), managed_biguint!(amount));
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
        assert_eq!(sc.total_out(), managed_biguint!(2 * USER_OLD));
        assert_eq!(sc.migrated_by(&managed_address!(&user)).get(), managed_biguint!(USER_OLD));
        assert_eq!(sc.migrated_by(&managed_address!(&user2)).get(), managed_biguint!(USER_OLD));
        assert_eq!(sc.swap_count().get(), 4);
    });
}

// ---- Immediate part and vesting ----

#[test]
fn a_swap_within_the_cap_is_paid_at_once() {
    let mut s = vesting(1_000 * UNIT);
    let user = s.user.clone();

    let result = s.migrate(&user, 40 * UNIT);
    result.assert_ok();
    assert_eq!(
        event_topics(&result, "migrated"),
        vec![address_topic(&user), num_topic(40 * UNIT), num_topic(40 * UNIT), num_topic(0)]
    );
    assert!(!has_event(&result, "claimed"));

    assert_eq!(s.balance(&user, NEW), rust_biguint!(USER_OLD + 40 * UNIT));
    s.query(|sc| {
        let a = managed_address!(&user);
        assert_eq!(sc.immediate_left(&a).get(), managed_biguint!(USER_CAP - 40 * UNIT));
        assert_eq!(sc.vested(&a).get(), managed_biguint!(0));
        assert_eq!(sc.total_immediate().get(), managed_biguint!(40 * UNIT));
        assert_eq!(sc.total_vested().get(), managed_biguint!(0));
        assert_eq!(sc.total_out(), managed_biguint!(40 * UNIT));
    });
}

#[test]
fn a_swap_above_the_cap_vests_the_rest() {
    let mut s = vesting(1_000 * UNIT);
    let (user, burn) = (s.user.clone(), s.burn.clone());

    let result = s.migrate(&user, 150 * UNIT);
    result.assert_ok();
    assert_eq!(
        event_topics(&result, "migrated"),
        vec![address_topic(&user), num_topic(150 * UNIT), num_topic(USER_CAP), num_topic(50 * UNIT)]
    );
    assert!(!has_event(&result, "claimed"), "nothing unlocks at the start");

    assert_eq!(s.balance(&user, NEW), rust_biguint!(USER_OLD + USER_CAP));
    assert_eq!(s.balance(&burn, OLD), rust_biguint!(150 * UNIT));
    s.query(|sc| {
        let a = managed_address!(&user);
        assert!(sc.immediate_left(&a).is_empty(), "a used cap is cleared");
        assert_eq!(sc.vested(&a).get(), managed_biguint!(50 * UNIT));
        assert_eq!(sc.claimed(&a).get(), managed_biguint!(0));
        assert_eq!(sc.migrated_by(&a).get(), managed_biguint!(150 * UNIT));
        assert_eq!(sc.total_vested().get(), managed_biguint!(50 * UNIT));
        assert_eq!(sc.outstanding(), managed_biguint!(50 * UNIT));
        assert_eq!(sc.total_out(), managed_biguint!(USER_CAP));
    });

    // With the cap used up, the next swap is vested whole.
    s.migrate(&user, 10 * UNIT).assert_ok();
    assert_eq!(s.balance(&user, NEW), rust_biguint!(USER_OLD + USER_CAP));
    s.query(|sc| assert_eq!(sc.vested(&managed_address!(&user)).get(), managed_biguint!(60 * UNIT)));
}

#[test]
fn an_address_not_on_the_list_is_vested_whole() {
    // An empty vault: nothing is paid at the start, so the swap still passes.
    let mut s = vesting(0);
    let (stranger, burn) = (s.stranger.clone(), s.burn.clone());

    let result = s.migrate(&stranger, 30 * UNIT);
    result.assert_ok();
    assert_eq!(
        event_topics(&result, "migrated"),
        vec![address_topic(&stranger), num_topic(30 * UNIT), num_topic(0), num_topic(30 * UNIT)]
    );

    assert_eq!(s.balance(&stranger, OLD), rust_biguint!(USER_OLD - 30 * UNIT));
    assert_eq!(s.balance(&stranger, NEW), rust_biguint!(USER_OLD));
    assert_eq!(s.balance(&burn, OLD), rust_biguint!(30 * UNIT));
    s.query(|sc| {
        let a = managed_address!(&stranger);
        assert!(sc.immediate_left(&a).is_empty());
        assert_eq!(sc.vested(&a).get(), managed_biguint!(30 * UNIT));
        assert_eq!(sc.total_immediate().get(), managed_biguint!(0));
    });
    assert_eq!(s.claimable(&stranger), 0);
}

#[test]
fn vesting_unlocks_linearly_until_the_deadline() {
    let mut s = vesting(1_000 * UNIT);
    let stranger = s.stranger.clone();
    s.migrate(&stranger, 151 * UNIT).assert_ok();
    assert_eq!(s.claimable(&stranger), 0);

    s.w.set_block_timestamp(START + 10 * DAY);
    assert_eq!(s.claimable(&stranger), 10 * UNIT);
    let result = s.claim(&stranger);
    result.assert_ok();
    assert_eq!(event_topics(&result, "claimed"), vec![address_topic(&stranger), num_topic(10 * UNIT)]);
    assert_eq!(s.balance(&stranger, NEW), rust_biguint!(USER_OLD + 10 * UNIT));
    s.claim(&stranger).assert_user_error("nothing to claim");

    s.w.set_block_timestamp(START + 10 * DAY + DAY / 2);
    assert_eq!(s.claimable(&stranger), UNIT / 2);

    // Rounded down, never above the schedule.
    s.w.set_block_timestamp(DEADLINE - 1);
    assert_eq!(s.claimable(&stranger), unlocked(151 * UNIT, DEADLINE - 1) - 10 * UNIT);
    assert!(unlocked(151 * UNIT, DEADLINE - 1) < 151 * UNIT);

    s.w.set_block_timestamp(DEADLINE);
    assert_eq!(s.claimable(&stranger), 141 * UNIT);
    s.claim(&stranger).assert_ok();
    assert_eq!(s.balance(&stranger, NEW), rust_biguint!(USER_OLD + 151 * UNIT));

    s.w.set_block_timestamp(DEADLINE + 365 * DAY);
    s.claim(&stranger).assert_user_error("nothing to claim");
    s.query(|sc| {
        let a = managed_address!(&stranger);
        assert_eq!(sc.claimed(&a).get(), managed_biguint!(151 * UNIT));
        assert_eq!(sc.total_claimed().get(), managed_biguint!(151 * UNIT));
        assert_eq!(sc.outstanding(), managed_biguint!(0));
        assert_eq!(sc.total_out(), managed_biguint!(151 * UNIT));
    });
}

#[test]
fn small_amounts_round_down_and_add_up_by_the_deadline() {
    let mut s = vesting(1_000 * UNIT);
    let stranger = s.stranger.clone();
    s.migrate(&stranger, 7).assert_ok();

    let mut paid = 0u64;
    for day in [1u64, 21, 22, 43, 100, 150] {
        s.w.set_block_timestamp(START + day * DAY);
        let due = unlocked(7, START + day * DAY) - paid;
        assert_eq!(s.claimable(&stranger), due);
        if due > 0 {
            s.claim(&stranger).assert_ok();
            paid += due;
        }
    }
    assert!(paid < 7);
    s.w.set_block_timestamp(DEADLINE);
    assert_eq!(s.claimable(&stranger), 7 - paid);
    s.claim(&stranger).assert_ok();
    assert_eq!(s.balance(&stranger, NEW), rust_biguint!(USER_OLD + 7));
}

#[test]
fn a_swap_also_pays_what_has_unlocked() {
    let mut s = vesting(1_000 * UNIT);
    let user = s.user.clone();
    s.migrate(&user, USER_CAP + 151 * UNIT).assert_ok();

    s.w.set_block_timestamp(START + 30 * DAY);
    // 302 vested × 30/151 = 60 unlocked, none paid yet.
    assert_eq!(s.quote_for(&user, 151 * UNIT), (0, 151 * UNIT, 60 * UNIT));

    let before = s.balance(&user, NEW);
    let result = s.migrate(&user, 151 * UNIT);
    result.assert_ok();
    assert_eq!(s.balance(&user, NEW), before + rust_biguint!(60 * UNIT));
    assert_eq!(
        event_topics(&result, "migrated"),
        vec![address_topic(&user), num_topic(151 * UNIT), num_topic(0), num_topic(151 * UNIT)]
    );
    assert_eq!(event_topics(&result, "claimed"), vec![address_topic(&user), num_topic(60 * UNIT)]);
    s.query(|sc| {
        let a = managed_address!(&user);
        assert_eq!(sc.vested(&a).get(), managed_biguint!(302 * UNIT));
        assert_eq!(sc.claimed(&a).get(), managed_biguint!(60 * UNIT));
        assert_eq!(sc.total_claimed().get(), managed_biguint!(60 * UNIT));
    });
    assert_eq!(s.claimable(&user), 0);
}

#[test]
fn quote_for_matches_the_swap() {
    let mut s = vesting(1_000 * UNIT);
    let (user, user2, stranger) = (s.user.clone(), s.user2.clone(), s.stranger.clone());
    let cases = [
        (user.clone(), 60 * UNIT, START),
        (user.clone(), 60 * UNIT, START + DAY),
        (user2.clone(), 50 * UNIT, START + 2 * DAY),
        (stranger.clone(), 7 * UNIT, START + 3 * DAY),
        (stranger.clone(), 1, START + 50 * DAY),
        (user.clone(), 3, DEADLINE - 1),
    ];
    for (who, amount, at) in cases {
        s.w.set_block_timestamp(at);
        let (immediate, to_vest, pay) = s.quote_for(&who, amount);
        assert_eq!(immediate + to_vest, amount);

        let before = s.balance(&who, NEW);
        let result = s.migrate(&who, amount);
        result.assert_ok();
        assert_eq!(s.balance(&who, NEW) - before, rust_biguint!(pay));
        assert_eq!(
            event_topics(&result, "migrated"),
            vec![address_topic(&who), num_topic(amount), num_topic(immediate), num_topic(to_vest)]
        );
    }
}

// ---- claim ----

#[test]
fn claim_guards_leave_state_unchanged() {
    let mut s = vesting(0);
    let (user, stranger) = (s.user.clone(), s.stranger.clone());

    s.claim(&user).assert_user_error("nothing to claim");
    s.migrate(&stranger, 151 * UNIT).assert_ok();
    s.claim(&stranger).assert_user_error("nothing to claim");

    s.w.set_block_timestamp(START + 10 * DAY);
    s.claim(&stranger).assert_user_error("not enough new token in vault");
    s.fund(5 * UNIT).assert_ok();
    s.claim(&stranger).assert_user_error("not enough new token in vault");
    s.query(|sc| {
        assert_eq!(sc.claimed(&managed_address!(&stranger)).get(), managed_biguint!(0));
        assert_eq!(sc.total_claimed().get(), managed_biguint!(0));
    });

    s.fund(5 * UNIT).assert_ok();
    s.pause();
    s.claim(&stranger).assert_user_error("migration is paused");
    s.unpause();
    s.claim(&stranger).assert_ok();
    assert_eq!(s.balance(&stranger, NEW), rust_biguint!(USER_OLD + 10 * UNIT));
    s.query(|sc| assert_eq!(sc.vault_balance(), managed_biguint!(0)));
}

// ---- migrate: pause and deadline ----

#[test]
fn pause_stops_migrate_and_claim_and_unpause_reopens() {
    let mut s = vesting(1_000 * UNIT);
    let (user, stranger) = (s.user.clone(), s.stranger.clone());
    s.migrate(&stranger, 151 * UNIT).assert_ok();
    s.w.set_block_timestamp(START + DAY);

    s.pause();
    s.query(|sc| assert!(sc.is_paused()));
    s.migrate(&user, UNIT).assert_user_error("migration is paused");
    s.claim(&stranger).assert_user_error("migration is paused");
    assert_eq!(s.balance(&user, OLD), rust_biguint!(USER_OLD));

    s.unpause();
    s.migrate(&user, UNIT).assert_ok();
    s.claim(&stranger).assert_ok();
}

#[test]
fn deadline_ends_swaps_but_not_claims_funding_or_withdrawal() {
    let mut s = vesting(1_000 * UNIT);
    let (owner, user, stranger) = (s.owner.clone(), s.user.clone(), s.stranger.clone());
    s.migrate(&stranger, 151 * UNIT).assert_ok();

    s.w.set_block_timestamp(DEADLINE - 1);
    s.migrate(&user, UNIT).assert_ok();
    s.fund(UNIT).assert_ok();

    s.w.set_block_timestamp(DEADLINE);
    s.migrate(&user, UNIT).assert_user_error("migration ended");
    s.migrate(&stranger, UNIT).assert_user_error("migration ended");
    s.fund(UNIT).assert_ok();

    s.w.set_block_timestamp(DEADLINE + 365 * DAY);
    s.migrate(&user, UNIT).assert_user_error("migration ended");
    s.claim(&stranger).assert_ok();
    assert_eq!(s.balance(&stranger, NEW), rust_biguint!(USER_OLD + 151 * UNIT));

    // The admin collects the remainder.
    let left = 1_002 * UNIT - UNIT - 151 * UNIT;
    s.query(|sc| assert_eq!(sc.vault_balance(), managed_biguint!(left)));
    let before = s.balance(&owner, NEW);
    s.call(&owner, |sc| sc.withdraw_new(managed_biguint!(left))).assert_ok();
    assert_eq!(s.balance(&owner, NEW), before + rust_biguint!(left));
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
fn short_vault_keeps_the_cap_and_defers_the_unlocked_part() {
    let mut s = vesting(50 * UNIT);
    let (user, stranger, burn) = (s.user.clone(), s.stranger.clone(), s.burn.clone());

    s.migrate(&user, 80 * UNIT).assert_user_error("not enough new token in vault");
    assert_eq!(s.balance(&user, OLD), rust_biguint!(USER_OLD));
    assert_eq!(s.balance(&burn, OLD), rust_biguint!(0));
    s.query(|sc| {
        assert_eq!(sc.immediate_left(&managed_address!(&user)).get(), managed_biguint!(USER_CAP));
        assert_eq!(sc.total_immediate().get(), managed_biguint!(0));
        assert_eq!(sc.total_in().get(), managed_biguint!(0));
        assert_eq!(sc.swap_count().get(), 0);
    });

    // The vault cannot cover what has unlocked: the swap passes, the unlocked part waits.
    s.migrate(&stranger, 151 * UNIT).assert_ok();
    s.w.set_block_timestamp(START + 60 * DAY);
    let released = unlocked(152 * UNIT, START + 60 * DAY);
    assert!(released > 50 * UNIT);
    assert_eq!(s.quote_for(&stranger, UNIT), (0, UNIT, 0));
    let result = s.migrate(&stranger, UNIT);
    result.assert_ok();
    assert!(!has_event(&result, "claimed"));
    assert_eq!(s.balance(&stranger, NEW), rust_biguint!(USER_OLD));
    s.query(|sc| {
        let a = managed_address!(&stranger);
        assert_eq!(sc.vested(&a).get(), managed_biguint!(152 * UNIT));
        assert_eq!(sc.claimed(&a).get(), managed_biguint!(0));
        assert_eq!(sc.vault_balance(), managed_biguint!(50 * UNIT));
    });
    assert_eq!(s.claimable(&stranger), released);
    s.claim(&stranger).assert_user_error("not enough new token in vault");

    s.fund(20 * UNIT).assert_ok();
    s.claim(&stranger).assert_ok();
    assert_eq!(s.balance(&stranger, NEW), rust_biguint!(USER_OLD + released));
}

#[test]
fn a_late_swap_with_a_short_vault_is_not_lost() {
    let mut s = vesting(0);
    let (user, stranger) = (s.user.clone(), s.stranger.clone());

    // A second before the deadline almost everything unlocks at once; the empty vault cannot pay
    // it, yet the swap is recorded and the vesting is claimed after a top-up.
    s.w.set_block_timestamp(DEADLINE - 1);
    s.migrate(&stranger, 100 * UNIT).assert_ok();
    // The immediate part must be covered: a listed holder's swap waits for funding.
    s.migrate(&user, UNIT).assert_user_error("not enough new token in vault");

    s.w.set_block_timestamp(DEADLINE + DAY);
    s.migrate(&stranger, UNIT).assert_user_error("migration ended");
    s.fund(100 * UNIT).assert_ok();
    s.claim(&stranger).assert_ok();
    assert_eq!(s.balance(&stranger, NEW), rust_biguint!(USER_OLD + 100 * UNIT));
    s.query(|sc| assert_eq!(sc.outstanding(), managed_biguint!(0)));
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
fn fund_rejects_a_zero_amount() {
    let mut s = open(0);
    let user = s.user.clone();
    s.pay(&user, NEW, 0, |sc| sc.fund()).assert_user_error("zero amount");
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
    s.query(|sc| assert_eq!(sc.total_out(), managed_biguint!(60 * UNIT)));
}

#[test]
fn withdraw_can_take_what_is_owed_and_outstanding_shows_the_debt() {
    let mut s = vesting(200 * UNIT);
    let (owner, stranger) = (s.owner.clone(), s.stranger.clone());
    s.migrate(&stranger, 151 * UNIT).assert_ok();

    // The emergency lever is not limited by the vesting debt.
    s.call(&owner, |sc| sc.withdraw_new(managed_biguint!(200 * UNIT))).assert_ok();
    s.query(|sc| {
        assert_eq!(sc.vault_balance(), managed_biguint!(0));
        assert_eq!(sc.outstanding(), managed_biguint!(151 * UNIT));
    });

    s.w.set_block_timestamp(DEADLINE);
    s.claim(&stranger).assert_user_error("not enough new token in vault");
    s.fund(151 * UNIT).assert_ok();
    s.claim(&stranger).assert_ok();
    s.query(|sc| assert_eq!(sc.outstanding(), managed_biguint!(0)));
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
        assert_eq!(sc.total_out(), managed_biguint!(123));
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
fn caps_are_in_new_token_units() {
    // 8 → 6: 12,300 old raw units pay 123 new raw units; a cap of 100 covers 100 of them.
    let mut s = accounts();
    let user = s.user.clone();
    s.init_with(OLD, NEW, 8, 6, DEADLINE, &[(user.clone(), 100)]).assert_ok();
    s.fund(1_000 * UNIT).assert_ok();
    s.unpause();

    let result = s.migrate(&user, 12_300);
    result.assert_ok();
    assert_eq!(
        event_topics(&result, "migrated"),
        vec![address_topic(&user), num_topic(12_300), num_topic(100), num_topic(23)]
    );
    assert_eq!(s.balance(&user, NEW), rust_biguint!(USER_OLD + 100));
    s.query(|sc| {
        let a = managed_address!(&user);
        assert_eq!(sc.migrated_by(&a).get(), managed_biguint!(12_300));
        assert_eq!(sc.vested(&a).get(), managed_biguint!(23));
    });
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
        assert_eq!(sc.total_out(), managed_biguint!(500));
    });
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
    let mut s = vesting(1_000 * UNIT);
    let (owner, user, stranger) = (s.owner.clone(), s.user.clone(), s.stranger.clone());
    s.migrate(&user, 3 * UNIT).assert_ok();
    s.migrate(&stranger, 151 * UNIT).assert_ok();
    s.w.set_block_timestamp(START + DAY);

    s.call(&owner, |sc| sc.upgrade()).assert_ok();

    s.migrate(&user, UNIT).assert_user_error("migration is paused");
    s.claim(&stranger).assert_user_error("migration is paused");
    s.query(|sc| {
        assert!(sc.is_paused());
        assert_eq!(sc.old_token().get(), managed_token_id!(OLD));
        assert_eq!(sc.new_token().get(), managed_token_id!(NEW));
        assert_eq!(sc.deadline().get(), DEADLINE);
        assert_eq!(sc.vesting_start().get(), START);
        assert_eq!(sc.admin().get(), managed_address!(&owner));
        assert_eq!(sc.total_in().get(), managed_biguint!(154 * UNIT));
        assert_eq!(sc.immediate_left(&managed_address!(&user)).get(), managed_biguint!(USER_CAP - 3 * UNIT));
        assert_eq!(sc.vested(&managed_address!(&stranger)).get(), managed_biguint!(151 * UNIT));
        assert_eq!(sc.swap_count().get(), 2);
        assert_eq!(sc.vault_balance(), managed_biguint!(997 * UNIT));
    });

    s.unpause();
    s.migrate(&user, UNIT).assert_ok();
    s.claim(&stranger).assert_ok();
}

// ---- Events ----

#[test]
fn money_events_carry_the_address_and_the_amounts() {
    // Unequal precision, so that `migrated` shows which amount is which.
    let mut s = open_with(8, 6, 0);
    let (owner, user) = (s.owner.clone(), s.user.clone());

    let funded = s.fund(1_000 * UNIT);
    funded.assert_ok();
    assert_eq!(event_topics(&funded, "funded"), vec![address_topic(&owner), num_topic(1_000 * UNIT)]);

    let migrated = s.migrate(&user, 12_300);
    migrated.assert_ok();
    assert_eq!(
        event_topics(&migrated, "migrated"),
        vec![address_topic(&user), num_topic(12_300), num_topic(123), num_topic(0)]
    );

    let withdrawn = s.call(&owner, |sc| sc.withdraw_new(managed_biguint!(7 * UNIT)));
    withdrawn.assert_ok();
    assert_eq!(event_topics(&withdrawn, "withdrawn"), vec![address_topic(&owner), num_topic(7 * UNIT)]);
}

// ---- Invariants ----

/// What the contract should hold for one address, computed independently.
#[derive(Clone, Copy, Default)]
struct Holder {
    left: u64,
    vested: u64,
    claimed: u64,
    immediate: u64,
}

#[test]
fn a_mixed_sequence_matches_an_independent_model() {
    const MIGRATE: u8 = 0;
    const CLAIM: u8 = 1;
    const FUND: u8 = 2;
    const WITHDRAW: u8 = 3;
    const PAUSE: u8 = 4;
    const UNPAUSE: u8 = 5;
    const TIME: u8 = 6;

    let mut s = vesting(300 * UNIT);
    let who = [s.user.clone(), s.user2.clone(), s.stranger.clone()];
    let (burn, sc_addr) = (s.burn.clone(), s.sc_address());
    let mut model = [
        Holder { left: USER_CAP, ..Default::default() },
        Holder { left: USER2_CAP, ..Default::default() },
        Holder::default(),
    ];
    let (mut vault, mut burned, mut paused, mut now) = (300 * UNIT, 0u64, false, START);
    let (mut failed, mut deferred) = (0, 0);

    // (kind, holder index, amount or timestamp)
    let steps: [(u8, usize, u64); 31] = [
        (MIGRATE, 0, 60 * UNIT),
        (MIGRATE, 2, 151 * UNIT),
        (CLAIM, 2, 0), // nothing unlocked yet
        (TIME, 0, START + 10 * DAY),
        (CLAIM, 2, 0),
        (MIGRATE, 0, 70 * UNIT), // crosses the cap
        (MIGRATE, 1, 10 * UNIT),
        (WITHDRAW, 0, 178 * UNIT),
        (MIGRATE, 2, UNIT),      // the vault cannot pay the unlocked part: it waits
        (MIGRATE, 1, 40 * UNIT), // the vault is short for the immediate part
        (FUND, 0, 150 * UNIT),
        (MIGRATE, 1, 40 * UNIT),
        (TIME, 0, START + 75 * DAY + 3_333),
        (PAUSE, 0, 0),
        (CLAIM, 0, 0), // paused
        (MIGRATE, 2, UNIT), // paused
        (UNPAUSE, 0, 0),
        (CLAIM, 0, 0),
        (CLAIM, 0, 0), // nothing new
        (MIGRATE, 2, 77),
        (CLAIM, 1, 0),
        (WITHDRAW, 0, 0), // zero amount
        (TIME, 0, DEADLINE - 1),
        (MIGRATE, 0, 1),
        (TIME, 0, DEADLINE),
        (MIGRATE, 0, UNIT), // ended
        (FUND, 0, 61 * UNIT),
        (CLAIM, 0, 0),
        (CLAIM, 1, 0),
        (CLAIM, 2, 0),
        (CLAIM, 2, 0), // all paid
    ];

    for (kind, i, value) in steps {
        let address = who[i].clone();
        let before = s.balance(&address, NEW);
        let mut paid = 0u64;
        let (expect_ok, result) = match kind {
            MIGRATE => {
                let h = model[i];
                let immediate = value.min(h.left);
                let vested = h.vested + value - immediate;
                let mut released = unlocked(vested, now) - h.claimed;
                let ok = !paused && now < DEADLINE && vault >= immediate;
                if vault < immediate + released {
                    released = 0;
                    if ok {
                        deferred += 1;
                    }
                }
                let result = s.migrate(&address, value);
                if ok {
                    model[i] = Holder {
                        left: h.left - immediate,
                        vested,
                        claimed: h.claimed + released,
                        immediate: h.immediate + immediate,
                    };
                    paid = immediate + released;
                    burned += value;
                }
                (ok, result)
            }
            CLAIM => {
                let h = model[i];
                let released = unlocked(h.vested, now) - h.claimed;
                let ok = !paused && released > 0 && vault >= released;
                let result = s.claim(&address);
                if ok {
                    model[i].claimed += released;
                    paid = released;
                }
                (ok, result)
            }
            FUND => {
                vault += value;
                (true, s.fund(value))
            }
            WITHDRAW => {
                let owner = s.owner.clone();
                let ok = value > 0 && value <= vault;
                let result = s.call(&owner, |sc| sc.withdraw_new(managed_biguint!(value)));
                if ok {
                    vault -= value;
                }
                (ok, result)
            }
            PAUSE | UNPAUSE => {
                paused = kind == PAUSE;
                let owner = s.owner.clone();
                (true, s.call(&owner, |sc| if kind == PAUSE { sc.pause() } else { sc.unpause() }))
            }
            _ => {
                now = value;
                s.w.set_block_timestamp(now);
                continue;
            }
        };
        vault -= paid;
        assert_eq!(result.result_status == 0, expect_ok, "step ({kind}, {i}, {value})");
        if !expect_ok {
            failed += 1;
        }
        if kind == MIGRATE || kind == CLAIM {
            assert_eq!(s.balance(&address, NEW) - before, rust_biguint!(paid));
        }

        // After every step the contract agrees with the model.
        assert_eq!(s.balance(&sc_addr, OLD), rust_biguint!(0));
        assert_eq!(s.balance(&burn, OLD), rust_biguint!(burned));
        assert_eq!(s.balance(&sc_addr, NEW), rust_biguint!(vault));
        let (immediate, vested, claimed): (u64, u64, u64) = (
            model.iter().map(|h| h.immediate).sum(),
            model.iter().map(|h| h.vested).sum(),
            model.iter().map(|h| h.claimed).sum(),
        );
        s.query(|sc| {
            assert_eq!(sc.total_in().get(), managed_biguint!(burned));
            assert_eq!(sc.total_immediate().get(), managed_biguint!(immediate));
            assert_eq!(sc.total_vested().get(), managed_biguint!(vested));
            assert_eq!(sc.total_claimed().get(), managed_biguint!(claimed));
            assert_eq!(sc.total_out(), managed_biguint!(immediate + claimed));
            assert_eq!(sc.outstanding(), managed_biguint!(vested - claimed));
            for (address, h) in who.iter().zip(model.iter()) {
                let a = managed_address!(address);
                assert_eq!(sc.immediate_left(&a).get(), managed_biguint!(h.left));
                assert_eq!(sc.vested(&a).get(), managed_biguint!(h.vested));
                assert_eq!(sc.claimed(&a).get(), managed_biguint!(h.claimed));
            }
        });
    }

    assert_eq!(failed, 8);
    assert_eq!(deferred, 1);
    for h in &model {
        assert_eq!(h.claimed, h.vested, "everything vested is paid after the deadline");
    }
    assert_eq!(model[0].immediate, USER_CAP);
    assert_eq!(model[1].immediate, USER2_CAP);
    assert_eq!(model[2].immediate, 0);
}
