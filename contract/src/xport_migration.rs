#![no_std]

//! One-way migration of an old token to a new one at 1:1, adjusted for token precision.
//!
//! The owner funds the vault with the new token (`fund`). A holder sends the old token to
//! `migrate` and receives the new token in the same transaction. The contract forwards the
//! received old token to the burn address right away, so it never holds the old token.
//!
//! Specification and rationale: `docs/DESIGN.md`.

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
/// months are 150–153 days. The lower bound is loose on purpose, so that a replacement contract
/// can carry the same announced end date.
pub const MIN_PERIOD_SECS: u64 = 24 * 3600;
pub const MAX_PERIOD_SECS: u64 = 155 * 24 * 3600;

#[klever_sc::contract]
pub trait XportMigration {
    // ---- Lifecycle ----

    /// Tokens, precision and the deadline are set once. The deployer becomes the admin, so the
    /// admin address is never typed by hand. The swap starts closed; `unpause` opens it.
    #[init]
    fn init(
        &self,
        old_token: TokenIdentifier,
        new_token: TokenIdentifier,
        old_decimals: u32,
        new_decimals: u32,
        deadline: u64,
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

        let admin = self.blockchain().get_caller();
        self.old_token().set(&old_token);
        self.new_token().set(&new_token);
        self.old_decimals().set(old_decimals);
        self.new_decimals().set(new_decimals);
        self.deadline().set(deadline);
        self.admin().set(&admin);

        self.initialized_event(&old_token, &new_token, &admin, deadline);
    }

    /// An upgrade only closes the swap. On mainnet the contract is deployed without the
    /// upgradeable flag, so this code never runs there; it serves upgradeable testnet instances.
    #[upgrade]
    fn upgrade(&self) {
        self.active().clear();
        self.paused_changed_event(true);
    }

    // ---- Swap ----

    /// Swap: exactly one transfer of the old token. The old token goes to the burn address and
    /// the new token to the caller, in the same transaction. Returns the amount of new token paid.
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

        let new_token = self.new_token().get();
        require!(
            self.blockchain().get_sc_balance(&new_token, 0) >= amount_out,
            "not enough new token in vault"
        );

        // State writes before transfers.
        let caller = self.blockchain().get_caller();
        self.total_in().update(|v| *v += &amount_in);
        self.total_out().update(|v| *v += &amount_out);
        self.migrated_by(&caller).update(|v| *v += &amount_in);
        self.swap_count().update(|n| *n += 1);

        // A failed transfer reverts the whole call: the old token stays with the sender.
        let burn_address = ManagedAddress::from(BURN_ADDRESS);
        self.send().direct_kda(&burn_address, &old_token, 0, &amount_in);
        self.send().direct_kda(&caller, &new_token, 0, &amount_out);

        self.migrated_event(&caller, &amount_in, &amount_out);
        amount_out
    }

    /// Funds the vault with the new token. Anyone may fund; only the admin can withdraw.
    #[payable("*")]
    #[endpoint(fund)]
    fn fund(&self) {
        require!(*self.call_value().klv_value() == 0u32, "KLV not accepted");
        require!(
            self.blockchain().get_block_timestamp() < self.deadline().get(),
            "migration ended"
        );
        let new_token = self.new_token().get();
        let amount = self.single_payment_of(&new_token, "only the new token is accepted");

        self.funded_event(&self.blockchain().get_caller(), &amount);
    }

    // ---- Admin ----

    /// Withdraws the new token from the vault to the admin. Allowed at any time: it is the
    /// emergency lever and the way to collect the remainder after the deadline. The contract
    /// holds no old token, so there is nothing else to withdraw.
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

    /// How much new token `migrate` pays for `amount_in`. Fails with the same message as the
    /// swap if the amount is zero or carries dust below the new token's precision.
    #[view(quote)]
    fn quote(&self, amount_in: BigUint) -> BigUint {
        self.convert(&amount_in)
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
    /// `id`), so the check is skipped there. See `docs/DESIGN.md`, "Precision".
    ///
    /// The hook reads the asset through an account, and that account must exist. The contract's
    /// own account does not exist yet during deploy (on testnet the hook failed with
    /// `argument out of range` when given the contract address), so the caller is passed
    /// instead. The caller does not need to hold the token.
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

    /// End of the migration, Unix seconds. From this moment `migrate` and `fund` are closed for good.
    #[view(getDeadline)]
    #[storage_mapper("deadline")]
    fn deadline(&self) -> SingleValueMapper<u64>;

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

    /// `true` means the swap is open. Unset reads as `false`: the swap is closed by default.
    #[storage_mapper("active")]
    fn active(&self) -> SingleValueMapper<bool>;

    /// Old token received and forwarded to the burn address.
    #[view(getTotalIn)]
    #[storage_mapper("totalIn")]
    fn total_in(&self) -> SingleValueMapper<BigUint>;

    /// New token paid out.
    #[view(getTotalOut)]
    #[storage_mapper("totalOut")]
    fn total_out(&self) -> SingleValueMapper<BigUint>;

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
        #[indexed] deadline: u64,
    );

    #[event("migrated")]
    fn migrated_event(
        &self,
        #[indexed] caller: &ManagedAddress,
        #[indexed] amount_in: &BigUint,
        #[indexed] amount_out: &BigUint,
    );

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
