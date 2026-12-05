#![no_std]

//! One-way migration of an old token to a new one at 1:1, adjusted for token precision, with
//! part of the payout vested.
//!
//! The deploy carries a list of addresses with the amount each may receive at once (the
//! "immediate cap", in new-token units). A swap pays at once up to the caller's remaining cap;
//! the rest is vested. Vesting is one schedule for everyone: linear from the deploy to the
//! deadline. A swap also pays the part of the vested amount that has already unlocked, when the
//! vault covers it; otherwise that part waits for `claim`. The received old token goes to the burn
//! address right away, so the contract never holds it.
//!
//! Specification and rationale: `docs/DESIGN_V2.md`.

use klever_sc::imports::*;

/// The Klever "black hole": klv1000000000000000000000000000000000000000000000000000ql8r3r7.
/// An ordinary account with a patterned key: it has no outgoing transactions, and the API counts
/// its balance as removed from circulation (`voidedSupply`). It is not the zero address:
/// `is_zero()` does not match it.
pub const BURN_ADDRESS: [u8; 32] = [
    0x7b, 0xde, 0xf7, 0xbd, 0xef, 0x7b, 0xde, 0xf7, 0xbd, 0xef, 0x7b, 0xde, 0xf7, 0xbd, 0xef, 0x7b,
    0xde, 0xf7, 0xbd, 0xef, 0x7b, 0xde, 0xf7, 0xbd, 0xef, 0x7b, 0xde, 0xf7, 0xbd, 0xef, 0x7b, 0xde,
];

/// Highest asset precision the network allows (klever-go `core/constants.go`: `MaxNumberOfDecimals`).
pub const MAX_DECIMALS: u32 = 8;

/// Deadline bounds at deploy: no sooner than one day and no later than 155 days from now.
/// The upper bound catches a typo and milliseconds passed instead of seconds: five calendar
/// months are 150–153 days.
pub const MIN_PERIOD_SECS: u64 = 24 * 3600;
pub const MAX_PERIOD_SECS: u64 = 155 * 24 * 3600;

#[klever_sc::contract]
pub trait XportMigrationV2 {
    // ---- Lifecycle ----

    /// Tokens, precision, the deadline and the immediate caps are set once. The deployer becomes
    /// the admin. Vesting starts now and ends at the deadline. The swap starts closed.
    #[init]
    fn init(
        &self,
        old_token: TokenIdentifier,
        new_token: TokenIdentifier,
        old_decimals: u32,
        new_decimals: u32,
        deadline: u64,
        caps: MultiValueEncoded<MultiValue2<ManagedAddress, BigUint>>,
    ) {
        // `is_klv()` is also true for an empty identifier, hence two conditions.
        require!(
            old_token.is_valid_kda_identifier() && !old_token.is_klv(),
            "invalid old token"
        );
        require!(
            new_token.is_valid_kda_identifier() && !new_token.is_klv(),
            "invalid new token"
        );
        require!(old_token != new_token, "tokens must differ");
        require!(
            old_decimals <= MAX_DECIMALS && new_decimals <= MAX_DECIMALS,
            "decimals above 8"
        );
        self.require_chain_decimals(&old_token, old_decimals);
        self.require_chain_decimals(&new_token, new_decimals);

        let now = self.blockchain().get_block_timestamp();
        require!(deadline >= now + MIN_PERIOD_SECS, "deadline too close");
        require!(deadline <= now + MAX_PERIOD_SECS, "deadline too far");

        let mut total_caps = BigUint::zero();
        let mut count = 0u32;
        for entry in caps.into_iter() {
            let (address, cap) = entry.into_tuple();
            require!(!address.is_zero(), "cap for zero address");
            require!(cap > 0u32, "zero cap");
            require!(self.immediate_left(&address).is_empty(), "duplicate address");
            total_caps += &cap;
            count += 1;
            self.immediate_left(&address).set(&cap);
        }

        let admin = self.blockchain().get_caller();
        self.old_token().set(&old_token);
        self.new_token().set(&new_token);
        self.old_decimals().set(old_decimals);
        self.new_decimals().set(new_decimals);
        self.deadline().set(deadline);
        self.vesting_start().set(now);
        self.total_caps().set(&total_caps);
        self.admin().set(&admin);

        self.initialized_event(&old_token, &new_token, &admin, now, deadline, count, &total_caps);
    }

    /// An upgrade only closes the swap. On mainnet the contract is deployed without the
    /// upgradeable flag, so this code never runs there; it serves upgradeable testnet instances.
    #[upgrade]
    fn upgrade(&self) {
        self.active().clear();
        self.paused_changed_event(true);
    }

    // ---- Swap and claim ----

    /// Swap: exactly one transfer of the old token. The old token goes to the burn address. The
    /// caller receives at once the part within the remaining immediate cap; the vault must cover
    /// it. Everything of the vested amount that has already unlocked is paid too if the vault
    /// covers both; otherwise it stays claimable, so a late swap is never lost to a short vault.
    /// Returns the amount of new token paid now.
    #[payable("*")]
    #[endpoint(migrate)]
    fn migrate(&self) -> BigUint {
        // Read KLV first: KLV attached alongside a KDA would otherwise stay on the contract silently.
        require!(*self.call_value().klv_value() == 0u32, "KLV not accepted");
        require!(self.active().get(), "migration is paused");
        require!(
            self.blockchain().get_block_timestamp() < self.deadline().get(),
            "migration ended"
        );

        let old_token = self.old_token().get();
        let amount_in = self.single_payment_of(&old_token, "only the old token is accepted");
        let amount_out = self.convert(&amount_in);

        let caller = self.blockchain().get_caller();
        let (immediate, to_vest) = self.split(&caller, &amount_out);

        // State writes before transfers.
        if immediate > 0u32 {
            let left = self.immediate_left(&caller).get() - &immediate;
            if left == 0u32 {
                self.immediate_left(&caller).clear();
            } else {
                self.immediate_left(&caller).set(&left);
            }
            self.total_immediate().update(|v| *v += &immediate);
        }
        if to_vest > 0u32 {
            self.vested(&caller).update(|v| *v += &to_vest);
            self.total_vested().update(|v| *v += &to_vest);
        }
        let new_token = self.new_token().get();
        let vault = self.blockchain().get_sc_balance(&new_token, 0);
        require!(vault >= immediate, "not enough new token in vault");
        let released = self.releasable(&caller, &vault, &immediate);
        if released > 0u32 {
            self.claimed(&caller).update(|v| *v += &released);
            self.total_claimed().update(|v| *v += &released);
        }
        let pay = &immediate + &released;

        self.total_in().update(|v| *v += &amount_in);
        self.migrated_by(&caller).update(|v| *v += &amount_in);
        self.swap_count().update(|n| *n += 1);

        // A failed transfer reverts the whole call: the old token stays with the sender.
        let burn_address = ManagedAddress::from(BURN_ADDRESS);
        self.send().direct_kda(&burn_address, &old_token, 0, &amount_in);
        if pay > 0u32 {
            self.send().direct_kda(&caller, &new_token, 0, &pay);
        }

        self.migrated_event(&caller, &amount_in, &immediate, &to_vest);
        if released > 0u32 {
            self.claimed_event(&caller, &released);
        }
        pay
    }

    /// Pays the caller the vested amount unlocked so far and not yet paid. Works after the
    /// deadline too; stops only while the swap is paused.
    #[endpoint(claim)]
    fn claim(&self) -> BigUint {
        require!(self.active().get(), "migration is paused");
        let caller = self.blockchain().get_caller();
        let released = self.claimable(&caller);
        require!(released > 0u32, "nothing to claim");

        let new_token = self.new_token().get();
        require!(
            self.blockchain().get_sc_balance(&new_token, 0) >= released,
            "not enough new token in vault"
        );

        self.claimed(&caller).update(|v| *v += &released);
        self.total_claimed().update(|v| *v += &released);
        self.send().direct_kda(&caller, &new_token, 0, &released);

        self.claimed_event(&caller, &released);
        released
    }

    /// Funds the vault with the new token. Anyone may fund, also after the deadline, because
    /// vested amounts are claimed after it; only the admin can withdraw.
    #[payable("*")]
    #[endpoint(fund)]
    fn fund(&self) {
        require!(*self.call_value().klv_value() == 0u32, "KLV not accepted");
        let new_token = self.new_token().get();
        let amount = self.single_payment_of(&new_token, "only the new token is accepted");

        self.funded_event(&self.blockchain().get_caller(), &amount);
    }

    // ---- Admin ----

    /// Withdraws the new token from the vault to the admin. Allowed at any time: it is the
    /// emergency lever and the way to collect what is left once everything vested is paid.
    /// `getOutstanding` shows how much the vault still owes to holders.
    #[endpoint(withdrawNew)]
    fn withdraw_new(&self, amount: BigUint) {
        let admin = self.require_admin();
        require!(amount > 0u32, "zero amount");
        let new_token = self.new_token().get();
        require!(
            self.blockchain().get_sc_balance(&new_token, 0) >= amount,
            "not enough new token in vault"
        );

        self.send().direct_kda(&admin, &new_token, 0, &amount);
        self.withdrawn_event(&admin, &amount);
    }

    /// Closes `migrate` and `claim`.
    #[endpoint(pause)]
    fn pause(&self) {
        self.require_admin();
        self.active().clear();
        self.paused_changed_event(true);
    }

    #[endpoint(unpause)]
    fn unpause(&self) {
        self.require_admin();
        self.active().set(true);
        self.paused_changed_event(false);
    }

    /// Two-step admin handover: the candidate confirms with their own signature. Until
    /// `acceptAdmin` the current admin keeps the rights, so a typo in the address cannot lose them.
    #[endpoint(proposeAdmin)]
    fn propose_admin(&self, candidate: ManagedAddress) {
        let admin = self.require_admin();
        require!(!candidate.is_zero(), "candidate is zero address");
        require!(candidate != admin, "candidate is already admin");

        self.pending_admin().set(&candidate);
        self.admin_proposed_event(&candidate);
    }

    #[endpoint(cancelAdminProposal)]
    fn cancel_admin_proposal(&self) {
        self.require_admin();
        self.pending_admin().clear();
    }

    #[endpoint(acceptAdmin)]
    fn accept_admin(&self) {
        // Reading an unset `ManagedAddress` fails with `storage decode error`: check `is_empty()` first.
        require!(!self.pending_admin().is_empty(), "no admin proposal");
        let caller = self.blockchain().get_caller();
        require!(caller == self.pending_admin().get(), "only proposed admin");

        let previous = self.admin().get();
        self.admin().set(&caller);
        self.pending_admin().clear();
        self.admin_changed_event(&previous, &caller);
    }

    // ---- Views ----

    /// How much new token `migrate` gives for `amount_in`, before the split. Fails with the same
    /// message as the swap if the amount is zero or carries dust below the new token's precision.
    #[view(quote)]
    fn quote(&self, amount_in: BigUint) -> BigUint {
        self.convert(&amount_in)
    }

    /// What `migrate` would do for `address` sending `amount_in` now: the part paid from the
    /// immediate cap, the part that goes to vesting, and the total paid in this transaction
    /// (the immediate part plus the unlocked vesting, if the vault covers both). The swap fails if
    /// the vault holds less than the immediate part; pause and deadline are not checked here.
    #[view(quoteFor)]
    fn quote_for(
        &self,
        address: ManagedAddress,
        amount_in: BigUint,
    ) -> MultiValue3<BigUint, BigUint, BigUint> {
        let amount_out = self.convert(&amount_in);
        let (immediate, to_vest) = self.split(&address, &amount_out);
        let vested = self.vested(&address).get() + &to_vest;
        let unlocked = self.unlocked_of(&vested);
        let claimed = self.claimed(&address).get();
        let mut released = if unlocked > claimed { unlocked - claimed } else { BigUint::zero() };
        if self.vault_balance() < &immediate + &released {
            released = BigUint::zero();
        }
        (immediate.clone(), to_vest, immediate + released).into()
    }

    /// Vested amount unlocked for `address` and not yet paid.
    #[view(getClaimable)]
    fn get_claimable(&self, address: ManagedAddress) -> BigUint {
        self.claimable(&address)
    }

    /// Vested and not yet paid, over all addresses: what the vault still owes.
    #[view(getOutstanding)]
    fn outstanding(&self) -> BigUint {
        self.total_vested().get() - self.total_claimed().get()
    }

    /// New token paid out so far: immediate parts plus vested parts released.
    #[view(getTotalOut)]
    fn total_out(&self) -> BigUint {
        self.total_immediate().get() + self.total_claimed().get()
    }

    #[view(getVaultBalance)]
    fn vault_balance(&self) -> BigUint {
        self.blockchain().get_sc_balance(&self.new_token().get(), 0)
    }

    #[view(isPaused)]
    fn is_paused(&self) -> bool {
        !self.active().get()
    }

    #[view(getBurnAddress)]
    fn burn_address(&self) -> ManagedAddress {
        ManagedAddress::from(BURN_ADDRESS)
    }

    // ---- Internals ----

    fn require_admin(&self) -> ManagedAddress {
        let caller = self.blockchain().get_caller();
        require!(caller == self.admin().get(), "only admin");
        caller
    }

    /// Splits a payout into the part within the address's remaining immediate cap and the rest.
    fn split(&self, address: &ManagedAddress, amount_out: &BigUint) -> (BigUint, BigUint) {
        let left = self.immediate_left(address).get();
        if *amount_out <= left {
            (amount_out.clone(), BigUint::zero())
        } else {
            let to_vest = amount_out - &left;
            (left, to_vest)
        }
    }

    /// The unlocked vesting a swap pays along with `immediate`: all of it if the vault covers
    /// both, otherwise nothing (it stays claimable).
    fn releasable(&self, address: &ManagedAddress, vault: &BigUint, immediate: &BigUint) -> BigUint {
        let released = self.claimable(address);
        if *vault >= immediate + &released {
            released
        } else {
            BigUint::zero()
        }
    }

    /// Vested amount unlocked for `address` and not yet paid.
    fn claimable(&self, address: &ManagedAddress) -> BigUint {
        let unlocked = self.unlocked_of(&self.vested(address).get());
        let claimed = self.claimed(address).get();
        if unlocked > claimed {
            unlocked - claimed
        } else {
            BigUint::zero()
        }
    }

    /// Linear unlock from `vestingStart` to `deadline`, rounded down; everything from the deadline on.
    fn unlocked_of(&self, vested: &BigUint) -> BigUint {
        let start = self.vesting_start().get();
        let end = self.deadline().get();
        let now = self.blockchain().get_block_timestamp();
        if now >= end {
            return vested.clone();
        }
        if now <= start {
            return BigUint::zero();
        }
        vested * &BigUint::from(now - start) / &BigUint::from(end - start)
    }

    /// Exactly one transfer of the expected fungible token with a non-zero amount. The guard
    /// reads `all_kda_transfers()`: a KLV entry shows up in that list both on chain and in tests.
    fn single_payment_of(&self, token: &TokenIdentifier, wrong_token: &'static str) -> BigUint {
        let transfers = self.call_value().all_kda_transfers();
        require!(transfers.len() == 1, "send exactly one transfer");
        let payment = transfers.get(0);
        require!(&payment.token_identifier == token, wrong_token);
        require!(payment.token_nonce == 0, "only fungible token accepted");
        require!(payment.amount > 0u32, "zero amount");
        payment.amount.clone()
    }

    /// 1:1 adjusted for precision. Dust is rejected, never rounded in the contract's favour.
    fn convert(&self, amount_in: &BigUint) -> BigUint {
        require!(*amount_in > 0u32, "zero amount");
        let amount_out = self.scale(
            amount_in,
            self.old_decimals().get(),
            self.new_decimals().get(),
        );
        require!(amount_out > 0u32, "zero amount");
        amount_out
    }

    fn scale(&self, amount_in: &BigUint, old_decimals: u32, new_decimals: u32) -> BigUint {
        if new_decimals >= old_decimals {
            return amount_in * &BigUint::from(10u32).pow(new_decimals - old_decimals);
        }
        let divisor = BigUint::from(10u32).pow(old_decimals - new_decimals);
        require!(
            amount_in % &divisor == 0u32,
            "amount has dust below new token precision"
        );
        amount_in / &divisor
    }

    /// Cross-checks the declared precision against the chain. The node returns the asset data,
    /// and a mismatch aborts the deploy. The mock VM used in tests returns no asset data (empty
    /// `id`), so the check is skipped there.
    ///
    /// The hook reads the asset through an account, and that account must exist. The contract's
    /// own account does not exist yet during deploy, so the caller is passed instead. The caller
    /// does not need to hold the token.
    fn require_chain_decimals(&self, token: &TokenIdentifier, declared: u32) {
        let data = self.blockchain().get_kda_token_data(
            &self.blockchain().get_caller(),
            token,
            0,
        );
        if data.id.is_empty() {
            return;
        }
        require!(
            data.precision == BigUint::from(declared),
            "decimals do not match the chain"
        );
    }

    // ---- Storage ----

    #[view(getOldToken)]
    #[storage_mapper("oldToken")]
    fn old_token(&self) -> SingleValueMapper<TokenIdentifier>;

    #[view(getNewToken)]
    #[storage_mapper("newToken")]
    fn new_token(&self) -> SingleValueMapper<TokenIdentifier>;

    #[view(getOldDecimals)]
    #[storage_mapper("oldDecimals")]
    fn old_decimals(&self) -> SingleValueMapper<u32>;

    #[view(getNewDecimals)]
    #[storage_mapper("newDecimals")]
    fn new_decimals(&self) -> SingleValueMapper<u32>;

    /// End of the swap and of the vesting, Unix seconds. From this moment `migrate` is closed for
    /// good and everything vested is unlocked.
    #[view(getDeadline)]
    #[storage_mapper("deadline")]
    fn deadline(&self) -> SingleValueMapper<u64>;

    /// Start of the vesting: the deploy time, Unix seconds.
    #[view(getVestingStart)]
    #[storage_mapper("vestingStart")]
    fn vesting_start(&self) -> SingleValueMapper<u64>;

    /// What an address may still receive at once, in new-token units. Zero for an address that
    /// is not on the deploy list or has used its cap.
    #[view(getImmediateLeft)]
    #[storage_mapper("immediateLeft")]
    fn immediate_left(&self, address: &ManagedAddress) -> SingleValueMapper<BigUint>;

    /// Sum of the immediate caps set at deploy.
    #[view(getTotalCaps)]
    #[storage_mapper("totalCaps")]
    fn total_caps(&self) -> SingleValueMapper<BigUint>;

    /// New token credited to an address's vesting.
    #[view(getVested)]
    #[storage_mapper("vested")]
    fn vested(&self, address: &ManagedAddress) -> SingleValueMapper<BigUint>;

    /// Vested new token already paid to an address.
    #[view(getClaimed)]
    #[storage_mapper("claimed")]
    fn claimed(&self, address: &ManagedAddress) -> SingleValueMapper<BigUint>;

    #[view(getAdmin)]
    #[storage_mapper("admin")]
    fn admin(&self) -> SingleValueMapper<ManagedAddress>;

    #[storage_mapper("pendingAdmin")]
    fn pending_admin(&self) -> SingleValueMapper<ManagedAddress>;

    /// Proposed admin; the zero address means there is no proposal.
    #[view(getPendingAdmin)]
    fn pending_admin_or_zero(&self) -> ManagedAddress {
        if self.pending_admin().is_empty() {
            ManagedAddress::zero()
        } else {
            self.pending_admin().get()
        }
    }

    /// `true` means the swap and the claims are open. Unset reads as `false`: closed by default.
    #[storage_mapper("active")]
    fn active(&self) -> SingleValueMapper<bool>;

    /// Old token received and forwarded to the burn address.
    #[view(getTotalIn)]
    #[storage_mapper("totalIn")]
    fn total_in(&self) -> SingleValueMapper<BigUint>;

    /// New token paid at once from the immediate caps.
    #[view(getTotalImmediate)]
    #[storage_mapper("totalImmediate")]
    fn total_immediate(&self) -> SingleValueMapper<BigUint>;

    /// New token credited to vesting, over all addresses.
    #[view(getTotalVested)]
    #[storage_mapper("totalVested")]
    fn total_vested(&self) -> SingleValueMapper<BigUint>;

    /// Vested new token paid out, over all addresses.
    #[view(getTotalClaimed)]
    #[storage_mapper("totalClaimed")]
    fn total_claimed(&self) -> SingleValueMapper<BigUint>;

    /// Old token migrated by an address.
    #[view(getMigratedBy)]
    #[storage_mapper("migratedBy")]
    fn migrated_by(&self, address: &ManagedAddress) -> SingleValueMapper<BigUint>;

    #[view(getSwapCount)]
    #[storage_mapper("swapCount")]
    fn swap_count(&self) -> SingleValueMapper<u64>;

    // ---- Events ----
    // A klever-sc event allows at most one non-indexed argument, so everything goes into topics.

    #[event("initialized")]
    fn initialized_event(
        &self,
        #[indexed] old_token: &TokenIdentifier,
        #[indexed] new_token: &TokenIdentifier,
        #[indexed] admin: &ManagedAddress,
        #[indexed] vesting_start: u64,
        #[indexed] deadline: u64,
        #[indexed] cap_count: u32,
        #[indexed] total_caps: &BigUint,
    );

    /// `immediate` is paid now from the cap, `vested` goes to vesting; a `claimed` event follows
    /// when part of the vesting is paid in the same transaction.
    #[event("migrated")]
    fn migrated_event(
        &self,
        #[indexed] caller: &ManagedAddress,
        #[indexed] amount_in: &BigUint,
        #[indexed] immediate: &BigUint,
        #[indexed] vested: &BigUint,
    );

    #[event("claimed")]
    fn claimed_event(&self, #[indexed] caller: &ManagedAddress, #[indexed] amount: &BigUint);

    #[event("funded")]
    fn funded_event(&self, #[indexed] from: &ManagedAddress, #[indexed] amount: &BigUint);

    #[event("withdrawn")]
    fn withdrawn_event(&self, #[indexed] to: &ManagedAddress, #[indexed] amount: &BigUint);

    #[event("pausedChanged")]
    fn paused_changed_event(&self, #[indexed] paused: bool);

    #[event("adminProposed")]
    fn admin_proposed_event(&self, #[indexed] candidate: &ManagedAddress);

    #[event("adminChanged")]
    fn admin_changed_event(
        &self,
        #[indexed] previous: &ManagedAddress,
        #[indexed] next: &ManagedAddress,
    );
}
