// SPDX-License-Identifier: Apache-2.0

#![no_std]
use automint_common::accrual_math;
use soroban_sdk::{
    auth::{ContractContext, InvokerContractAuthEntry, SubContractInvocation},
    contract, contractclient, contracterror, contractimpl, contracttype, symbol_short, Address,
    BytesN, Env, IntoVal, String, Val, Vec,
};

/// The one bot_nft entry point accrual calls. Declared locally rather than
/// depending on `automint-bot-nft`: linking a second contract crate alongside
/// `automint-token` duplicates exported symbols (`admin`, `burn`, `transfer`)
/// and breaks the wasm32v1-none build.
#[contractclient(name = "BotNftClient")]
pub trait BotNftInterface {
    fn get_user_total_rate(env: Env, user: Address) -> u64;
}

/// The registry entry points accrual calls, declared locally for the same
/// reason as `BotNftInterface`: depending on `automint-registry` links the
/// registry's exported functions (`initialize`, ...) into this wasm and the
/// linker rejects the duplicate symbols. Return types are the unit type so a
/// typed error from the callee surfaces through `try_*` as
/// `soroban_sdk::Error`, whose code is the callee's error discriminant.
#[contractclient(name = "RegistryClient")]
pub trait RegistryInterface {
    fn is_registered(env: Env, user: Address) -> bool;
    fn add_points(env: Env, user: Address, points: u64);
    fn add_claimed_amt(env: Env, user: Address, amount: i128);
    fn get_referrer(env: Env, user: Address) -> Option<Address>;
}

/// The token entry points accrual calls; see `RegistryInterface`.
#[contractclient(name = "TokenClient")]
pub trait TokenInterface {
    fn mint(env: Env, to: Address, amount: i128);
    fn decimals(env: Env) -> u32;
    fn accept_admin(env: Env);
    fn set_mint_limit(env: Env, max_per_window: i128, window_ledgers: u32);
}

#[derive(Clone, Debug, PartialEq)]
#[contracttype]
pub struct AccrualState {
    pub last_claim_ts: u64,
    pub carry_points: u64,
    pub lifetime_points: u64,
    pub rate: u64,
    pub started_at: u64,
    pub leftover: u64,
}

#[derive(Clone)]
#[contracttype]
pub enum DataKey {
    Config,
    Admin,
    /// Administrator nominated by `propose_admin`.
    PendingAdmin,
    Initialized,
    BotNft,
    Registry,
    UserAccrual(Address),
    /// Set by the admin to block a user's accrual actions (#413).
    Frozen(Address),
    ReentrancyGuard,
    Token,
    AccrualPaused,
    MaxAccrualWindow,
    /// Points credited to a referrer per referred user's first reward
    /// (#1574). Absent = 0 (referral bonus disabled).
    ReferralBonus,
    /// Referral bonus points owed to a referrer, folded into their carry on
    /// their next `claim` (#1574).
    ReferralCredit(Address),
    /// Set once a user's first reward has been processed for the referral
    /// bonus, so a referrer is paid at most once per referred user (#1574).
    ReferralPaid(Address),
}

#[derive(Clone, Debug, PartialEq)]
#[contracttype]
pub struct Config {
    pub points_per_amt: u64,
    /// 10^token_decimals — every mint is multiplied by this so that
    /// "1 AMT" = `1 * amt_scale` base units (fixes #410).
    pub amt_scale: i128,
}

/// Most users a single `get_accrual_states` call accepts.
pub const MAX_BATCH_USERS: u32 = 50;

/// Most users a single `settle` call processes (#414). Lower than
/// `MAX_BATCH_USERS` because each user costs a registry cross-call.
pub const MAX_SETTLE_USERS: u32 = 25;

fn read_accrual_state(env: &Env, user: &Address) -> Option<AccrualState> {
    env.storage()
        .persistent()
        .get::<_, UserAccrual>(&DataKey::UserAccrual(user.clone()))
        .map(AccrualState::from)
}

#[derive(Clone)]
#[contracttype]
pub struct UserAccrual {
    pub user: Address,
    pub rate: u64,
    pub last_claim_ts: u64,
    pub carry_points: u64,
    pub lifetime_points: u64,
    pub started_at: u64,
    pub leftover: u64,
}

impl From<UserAccrual> for AccrualState {
    fn from(a: UserAccrual) -> Self {
        AccrualState {
            last_claim_ts: a.last_claim_ts,
            carry_points: a.carry_points,
            lifetime_points: a.lifetime_points,
            rate: a.rate,
            started_at: a.started_at,
            leftover: a.leftover,
        }
    }
}

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
pub enum AccrualError {
    AlreadyInitialized = 1,
    AlreadyStarted = 2,
    NotStarted = 3,
    Unauthorized = 4,
    NotInitialized = 5,
    RegistryCallFailed = 6,
    TokenMintFailed = 7,
    InvalidConfig = 8,
    NoBots = 9,
    TooManyUsers = 10,
    NotRegistered = 11,
    Frozen = 12,
    TokenConfigFailed = 13,
    BotNftCallFailed = 14,
    /// A forwarded admin-only token call failed at the token contract.
    TokenAdminCallFailed = 15,
    /// An overlapping (reentrant) claim reached the entry while an earlier
    /// claim was still in flight.
    OverlappingClaim = 16,
    /// No administrator transfer is waiting to be accepted.
    NoPendingAdmin = 17,
    Paused = 18,
    ArithmeticOverflow = 19,
    BatchTooLarge = 20,
}

/// Maximum number of users `freeze_batch` / `unfreeze_batch` accept in one
/// call (#1565), so a single admin call stays within the resource budget.
pub const MAX_FREEZE_BATCH: u32 = 50;

/// Upper bound for the configurable referral bonus (#1574), and for the
/// referral credit folded into a single claim, so one claim never exceeds the
/// registry's per-call points sanity bound.
pub const MAX_REFERRAL_BONUS: u64 = 1_000_000;

/// Take up to [`MAX_REFERRAL_BONUS`] points of referral credit owed to
/// `user`, leaving any remainder for a later claim (#1574).
fn take_referral_credit(env: &Env, user: &Address) -> u64 {
    let key = DataKey::ReferralCredit(user.clone());
    let owed: u64 = env.storage().persistent().get(&key).unwrap_or(0);
    if owed == 0 {
        return 0;
    }
    let taken = owed.min(MAX_REFERRAL_BONUS);
    let rest = owed - taken;
    if rest == 0 {
        env.storage().persistent().remove(&key);
    } else {
        env.storage().persistent().set(&key, &rest);
        env.storage()
            .persistent()
            .extend_ttl(&key, LEDGER_THRESHOLD, LEDGER_BUMP);
    }
    taken
}

/// On `user`'s first reward, credit their referrer (if any) the configured
/// referral bonus (#1574). Runs at most once per user; a failed registry
/// lookup never blocks the claim.
fn pay_referral_bonus(env: &Env, registry: &Address, user: &Address) {
    let paid_key = DataKey::ReferralPaid(user.clone());
    if env.storage().persistent().has(&paid_key) {
        return;
    }
    env.storage().persistent().set(&paid_key, &true);
    env.storage()
        .persistent()
        .extend_ttl(&paid_key, LEDGER_THRESHOLD, LEDGER_BUMP);

    let bonus: u64 = env
        .storage()
        .instance()
        .get(&DataKey::ReferralBonus)
        .unwrap_or(0);
    if bonus == 0 {
        return;
    }
    let referrer = match RegistryClient::new(env, registry).try_get_referrer(user) {
        Ok(Ok(Some(r))) => r,
        _ => return,
    };
    let credit_key = DataKey::ReferralCredit(referrer.clone());
    let owed: u64 = env.storage().persistent().get(&credit_key).unwrap_or(0);
    env.storage()
        .persistent()
        .set(&credit_key, &owed.saturating_add(bonus));
    env.storage()
        .persistent()
        .extend_ttl(&credit_key, LEDGER_THRESHOLD, LEDGER_BUMP);
    env.events()
        .publish((symbol_short!("ref_bonus"), referrer), (user.clone(), bonus));
}

/// Error code carried by a failed cross-contract call: `0` on success, the
/// callee's `#[contracterror]` discriminant on a typed failure, `999` when the
/// invocation itself failed (missing contract, trap, conversion error).
fn invoke_err_code(
    res: &Result<
        Result<(), soroban_sdk::ConversionError>,
        Result<soroban_sdk::Error, soroban_sdk::InvokeError>,
    >,
) -> u32 {
    match res {
        Ok(Ok(())) => 0,
        Err(Ok(e)) => e.get_code(),
        _ => 999,
    }
}

const DEFAULT_MAX_ACCRUAL_WINDOW: u64 = 30 * 24 * 60 * 60;

const LEDGER_BUMP: u32 = automint_common::LEDGER_BUMP;
const LEDGER_THRESHOLD: u32 = automint_common::LEDGER_THRESHOLD;

fn require_admin(env: &Env) -> Result<(), AccrualError> {
    let admin = require_admin_address(env)?;
    admin.require_auth();
    Ok(())
}

fn require_admin_address(env: &Env) -> Result<Address, AccrualError> {
    env
        .storage()
        .instance()
        .get(&DataKey::Admin)
        .ok_or(AccrualError::NotInitialized)
}

fn is_frozen(env: &Env, user: &Address) -> bool {
    env.storage()
        .persistent()
        .get(&DataKey::Frozen(user.clone()))
        .unwrap_or(false)
}

/// Set or clear the freeze flag for `user` and emit `freeze` with the new
/// state. Shared by the single and batch admin entry points.
///
/// Frozen time earns nothing (#1447). Freezing first settles what the user has
/// already earned (into `carry_points`/`lifetime_points`, so it is not lost),
/// and unfreezing restarts the accrual clock at the current time, so the frozen
/// period is never paid out at the old rate afterwards.
fn set_frozen(env: &Env, user: &Address, frozen: bool) -> Result<(), AccrualError> {
    let key = DataKey::Frozen(user.clone());
    let accrual_key = DataKey::UserAccrual(user.clone());
    let now = env.ledger().timestamp();
    if let Some(mut accrual) = env.storage().persistent().get::<_, UserAccrual>(&accrual_key) {
        if frozen && !is_frozen(env, user) {
            let (settled, leftover) = calculate_accrued_points(env, &accrual, now)?;
            accrual.leftover = leftover;
            accrual.carry_points = accrual.carry_points.saturating_add(settled);
            accrual.lifetime_points = accrual.lifetime_points.saturating_add(settled);
            accrual.last_claim_ts = now;
            env.storage().persistent().set(&accrual_key, &accrual);
        } else if !frozen && is_frozen(env, user) {
            accrual.last_claim_ts = now;
            env.storage().persistent().set(&accrual_key, &accrual);
        }
    }
    if frozen {
        env.storage().persistent().set(&key, &true);
        env.storage()
            .persistent()
            .extend_ttl(&key, LEDGER_THRESHOLD, LEDGER_BUMP);
    } else {
        env.storage().persistent().remove(&key);
    }
    env.events()
        .publish((symbol_short!("freeze"), user.clone()), frozen);
    Ok(())
}

fn calculate_accrued_points(
    env: &Env,
    accrual: &UserAccrual,
    now: u64,
) -> Result<(u64, u64), AccrualError> {
    let max_window: u64 = env
        .storage()
        .instance()
        .get(&DataKey::MaxAccrualWindow)
        .unwrap_or(DEFAULT_MAX_ACCRUAL_WINDOW);
    let elapsed = accrual_math::capped_elapsed(now, accrual.last_claim_ts, max_window);
    accrual_math::accrued_points(accrual.rate, elapsed, accrual.leftover)
        .ok_or(AccrualError::ArithmeticOverflow)
}

/// Settle `user`'s accrual at the stored rate, then switch to `rate`, or to
/// the rate read from bot_nft when `rate` is `None`. Shared by `sync_rate`
/// and `sync_rate_from_bot_nft`.
fn resync_rate(env: &Env, user: &Address, rate: Option<u64>) -> Result<u64, AccrualError> {
    require_unfrozen(env, user)?;
    let Some(mut accrual) = env
        .storage()
        .persistent()
        .get::<_, UserAccrual>(&DataKey::UserAccrual(user.clone()))
    else {
        return Ok(0);
    };
    let now = env.ledger().timestamp();
    let (settled, leftover) = calculate_accrued_points(env, &accrual, now)?;
    accrual.leftover = leftover;
    accrual.carry_points = accrual.carry_points.saturating_add(settled);
    accrual.lifetime_points = accrual.lifetime_points.saturating_add(settled);
    accrual.last_claim_ts = now;
    accrual.rate = match rate {
        Some(rate) => rate,
        None => {
            let bot_nft: Address = env
                .storage()
                .instance()
                .get(&DataKey::BotNft)
                .ok_or(AccrualError::NotInitialized)?;
            BotNftClient::new(env, &bot_nft).get_user_total_rate(user)
        }
    };

    if settled > 0 {
        let registry: Address = env
            .storage()
            .instance()
            .get(&DataKey::Registry)
            .ok_or(AccrualError::NotInitialized)?;
        RegistryClient::new(env, &registry).add_points(user, &settled);
    }

    env.storage()
        .persistent()
        .set(&DataKey::UserAccrual(user.clone()), &accrual);
    env.storage().persistent().extend_ttl(
        &DataKey::UserAccrual(user.clone()),
        LEDGER_THRESHOLD,
        LEDGER_BUMP,
    );
    Ok(settled)
}

fn require_accrual_unpaused(env: &Env) -> Result<(), AccrualError> {
    if env.storage().instance().get(&DataKey::AccrualPaused).unwrap_or(false) {
        return Err(AccrualError::Paused);
    }
    Ok(())
}

fn require_unfrozen(env: &Env, user: &Address) -> Result<(), AccrualError> {
    if is_frozen(env, user) {
        return Err(AccrualError::Frozen);
    }
    Ok(())
}

/// Forward an admin-only token call through this contract's contract auth.
///
/// In production the accrual contract *is* the token admin (see
/// `scripts/deploy.sh#wire_token_admin`). A contract can only authenticate its
/// own invocations from inside itself, so without an explicit forwarder no
/// address can call the token's `pause`, `unpause`, `upgrade`, `set_admin`,
/// `set_max_supply`, or `set_metadata` ever again — the token would be
/// un-pausable and un-upgradeable in an incident. Every forwarder below is
/// gated by `require_admin`, so the accrual admin stays in control.
fn forward_token_admin_call(
    env: &Env,
    fn_name: soroban_sdk::Symbol,
    args: Vec<Val>,
) -> Result<(), AccrualError> {
    require_admin(env)?;
    let token: Address = env
        .storage()
        .instance()
        .get(&DataKey::Token)
        .ok_or(AccrualError::NotInitialized)?;
    let mut auth_entries = Vec::new(env);
    auth_entries.push_back(InvokerContractAuthEntry::Contract(SubContractInvocation {
        context: ContractContext {
            contract: token.clone(),
            fn_name: fn_name.clone(),
            args: args.clone(),
        },
        sub_invocations: Vec::new(env),
    }));
    env.authorize_as_current_contract(auth_entries);
    let result = env.try_invoke_contract::<(), soroban_sdk::Error>(&token, &fn_name, args);
    if result.is_err() || matches!(&result, Ok(Err(_))) {
        let code = invoke_err_code(&result);
        env.events()
            .publish((symbol_short!("failadm"), fn_name), code);
        return Err(AccrualError::TokenAdminCallFailed);
    }
    Ok(())
}
#[contract]
pub struct AccrualContract;

#[contractimpl]
impl AccrualContract {
    /// Returns the contract crate version as a semver string.
    pub fn version(env: Env) -> String {
        String::from_str(&env, env!("CARGO_PKG_VERSION"))
    }

    /// One-time setup: stores the admin and the bot_nft / registry / token
    /// contract addresses, reads the token's decimals to derive `amt_scale`
    /// (#410), and wires itself into the bot_nft contract via `set_accrual`
    /// so future mints/transfers sync user rates.
    ///
    /// Auth: `admin.require_auth()`.
    ///
    /// Errors: `AlreadyInitialized` on a second call, `InvalidConfig` when
    /// `points_per_amt` is zero, `TokenConfigFailed` when the token's
    /// `decimals` call fails, `BotNftCallFailed` when the wiring call into
    /// bot_nft fails.
    pub fn initialize(
        env: Env,
        admin: Address,
        bot_nft: Address,
        registry: Address,
        token: Address,
        points_per_amt: u64,
    ) -> Result<(), AccrualError> {
        if env.storage().instance().has(&DataKey::Initialized) {
            return Err(AccrualError::AlreadyInitialized);
        }

        if points_per_amt == 0 {
            return Err(AccrualError::InvalidConfig);
        }

        admin.require_auth();

        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().set(&DataKey::BotNft, &bot_nft);
        env.storage().instance().set(&DataKey::Registry, &registry);
        env.storage().instance().set(&DataKey::Token, &token);

        // Read the token's decimal count and derive the scale factor (#410).
        // Cached here so claim() never needs a cross-contract call for it.
        let decimals: u32 = TokenClient::new(&env, &token)
            .try_decimals()
            .ok()
            .and_then(|r| r.ok())
            .ok_or(AccrualError::TokenConfigFailed)?;
        let amt_scale: i128 = 10_i128.pow(decimals);

        env.storage().instance().set(
            &DataKey::Config,
            &Config {
                points_per_amt,
                amt_scale,
            },
        );

        env.storage().instance().set(&DataKey::Initialized, &true);
        let mut args = Vec::new(&env);
        args.push_back(env.current_contract_address().into_val(&env));
        let wiring = env.try_invoke_contract::<(), soroban_sdk::Error>(
            &bot_nft,
            &soroban_sdk::Symbol::new(&env, "set_accrual"),
            args,
        );
        if wiring.is_err() || matches!(&wiring, Ok(Err(_))) {
            let code = invoke_err_code(&wiring);
            env.events().publish((symbol_short!("fail_bot"),), code);
            return Err(AccrualError::BotNftCallFailed);
        }

        env.storage()
            .instance()
            .extend_ttl(LEDGER_THRESHOLD, LEDGER_BUMP);

        Ok(())
    }

    /// Accepts a pending token-admin nomination for this accrual contract.
    /// Only the accrual admin may trigger the contract-authenticated call.
    pub fn accept_token_admin(env: Env) -> Result<(), AccrualError> {
        require_admin(&env)?;
        let token: Address = env
            .storage()
            .instance()
            .get(&DataKey::Token)
            .ok_or(AccrualError::NotInitialized)?;
        let mut auth_entries = Vec::new(&env);
        auth_entries.push_back(InvokerContractAuthEntry::Contract(SubContractInvocation {
            context: ContractContext {
                contract: token.clone(),
                fn_name: soroban_sdk::Symbol::new(&env, "accept_admin"),
                args: Vec::new(&env),
            },
            sub_invocations: Vec::new(&env),
        }));
        env.authorize_as_current_contract(auth_entries);
        TokenClient::new(&env, &token).accept_admin();
        Ok(())
    }

    /// Configures the token-level mint budget using the accrual admin's
    /// authority. The accrual contract is the token admin in production.
    pub fn set_mint_limit(
        env: Env,
        max_per_window: i128,
        window_ledgers: u32,
    ) -> Result<(), AccrualError> {
        if max_per_window < 0 || (max_per_window > 0 && window_ledgers == 0) {
            return Err(AccrualError::InvalidConfig);
        }
        require_admin(&env)?;
        let token: Address = env
            .storage()
            .instance()
            .get(&DataKey::Token)
            .ok_or(AccrualError::NotInitialized)?;
        let mut auth_entries = Vec::new(&env);
        auth_entries.push_back(InvokerContractAuthEntry::Contract(SubContractInvocation {
            context: ContractContext {
                contract: token.clone(),
                fn_name: soroban_sdk::Symbol::new(&env, "set_mint_limit"),
                args: (max_per_window, window_ledgers).into_val(&env),
            },
            sub_invocations: Vec::new(&env),
        }));
        env.authorize_as_current_contract(auth_entries);

        let result =
            TokenClient::new(&env, &token).try_set_mint_limit(&max_per_window, &window_ledgers);
        if result.is_err() || matches!(&result, Ok(Err(_))) {
            return Err(AccrualError::TokenConfigFailed);
        }
        env.events()
            .publish((symbol_short!("mint_lim"),), (max_per_window, window_ledgers));
        Ok(())
    }

    /// Admin-only global claim pause. Read-only views remain available.
    pub fn pause_accrual(env: Env) -> Result<(), AccrualError> {
        require_admin(&env)?;
        env.storage().instance().set(&DataKey::AccrualPaused, &true);
        env.events().publish((symbol_short!("ac_pause"),), true);
        Ok(())
    }

    pub fn unpause_accrual(env: Env) -> Result<(), AccrualError> {
        require_admin(&env)?;
        env.storage().instance().set(&DataKey::AccrualPaused, &false);
        env.events().publish((symbol_short!("ac_pause"),), false);
        Ok(())
    }

    pub fn accrual_paused(env: Env) -> bool {
        env.storage().instance().get(&DataKey::AccrualPaused).unwrap_or(false)
    }

    /// Maximum seconds of aggregate accrual that may accumulate between settlements.
    pub fn set_max_accrual_window(env: Env, seconds: u64) -> Result<(), AccrualError> {
        require_admin(&env)?;
        if seconds == 0 { return Err(AccrualError::InvalidConfig); }
        let old = env.storage().instance().get(&DataKey::MaxAccrualWindow)
            .unwrap_or(DEFAULT_MAX_ACCRUAL_WINDOW);
        env.storage().instance().set(&DataKey::MaxAccrualWindow, &seconds);
        env.events().publish((symbol_short!("max_win"),), (old, seconds));
        Ok(())
    }

    pub fn max_accrual_window(env: Env) -> u64 {
        env.storage().instance().get(&DataKey::MaxAccrualWindow)
            .unwrap_or(DEFAULT_MAX_ACCRUAL_WINDOW)
    }

    /// Admin-only: pause the token through this contract's contract auth.
    /// Needed because the accrual contract is the token admin in production.
    pub fn pause_token(env: Env) -> Result<(), AccrualError> {
        forward_token_admin_call(
            &env,
            soroban_sdk::Symbol::new(&env, "pause"),
            Vec::new(&env),
        )?;
        env.events().publish((symbol_short!("tok_pause"),), true);
        Ok(())
    }

    /// Admin-only: unpause the token through this contract's contract auth.
    pub fn unpause_token(env: Env) -> Result<(), AccrualError> {
        forward_token_admin_call(
            &env,
            soroban_sdk::Symbol::new(&env, "unpause"),
            Vec::new(&env),
        )?;
        env.events().publish((symbol_short!("tok_pause"),), false);
        Ok(())
    }

    /// Admin-only: upgrade the token wasm through this contract's contract
    /// auth, so a critical token fix can be shipped in an incident.
    pub fn upgrade_token(env: Env, new_wasm_hash: BytesN<32>) -> Result<(), AccrualError> {
        let mut args = Vec::new(&env);
        args.push_back(new_wasm_hash.into_val(&env));
        forward_token_admin_call(&env, soroban_sdk::Symbol::new(&env, "upgrade"), args)
    }

    /// Admin-only: nominate a new token admin. The nominee must still call
    /// the token's `accept_admin` themselves (or, if the nominee is this
    /// accrual contract, [`Self::accept_token_admin`]).
    pub fn set_token_admin(env: Env, new_admin: Address) -> Result<(), AccrualError> {
        let mut args = Vec::new(&env);
        args.push_back(new_admin.into_val(&env));
        forward_token_admin_call(&env, soroban_sdk::Symbol::new(&env, "set_admin"), args)
    }

    /// Admin-only: cancel a pending token-admin transfer through this
    /// contract's contract auth.
    pub fn cancel_token_admin_transfer(env: Env) -> Result<(), AccrualError> {
        forward_token_admin_call(
            &env,
            soroban_sdk::Symbol::new(&env, "cancel_admin_transfer"),
            Vec::new(&env),
        )
    }

    /// Admin-only: set (or clear with `None`) the token's max supply cap.
    pub fn set_token_max_supply(env: Env, new_cap: Option<i128>) -> Result<(), AccrualError> {
        let mut args = Vec::new(&env);
        args.push_back(new_cap.into_val(&env));
        forward_token_admin_call(&env, soroban_sdk::Symbol::new(&env, "set_max_supply"), args)
    }

    /// Admin-only: update the token's display name and symbol.
    pub fn set_token_metadata(
        env: Env,
        name: soroban_sdk::String,
        symbol: soroban_sdk::String,
    ) -> Result<(), AccrualError> {
        let mut args = Vec::new(&env);
        args.push_back(name.into_val(&env));
        args.push_back(symbol.into_val(&env));
        forward_token_admin_call(&env, soroban_sdk::Symbol::new(&env, "set_metadata"), args)
    }

    /// Admin-only: block `user` from syncing rates, claiming, or being
    /// settled until [`Self::unfreeze`] is called (#413). Emits `freeze`
    /// with `true`.
    ///
    /// Frozen time earns nothing (#1447): points earned so far are banked at
    /// freeze, and `unfreeze` restarts the accrual clock at the current time.
    ///
    /// Auth: admin only. Fails with `NotInitialized` when the contract has
    /// no admin.
    pub fn freeze(env: Env, user: Address) -> Result<(), AccrualError> {
        require_admin(&env)?;
        set_frozen(&env, &user, true)?;
        Ok(())
    }

    /// Admin-only: lift a freeze previously set by [`Self::freeze`].
    /// Emits `freeze` with `false`.
    ///
    /// Auth: admin only. Fails with `NotInitialized` when the contract has
    /// no admin.
    pub fn unfreeze(env: Env, user: Address) -> Result<(), AccrualError> {
        require_admin(&env)?;
        set_frozen(&env, &user, false)?;
        Ok(())
    }

    /// Admin-only: freeze every address in `users` in one call (#1565).
    /// Emits one `freeze` event (`true`) per address. All-or-nothing: an
    /// oversized batch is rejected before any user is touched.
    ///
    /// Errors: `BatchTooLarge` above [`MAX_FREEZE_BATCH`] entries,
    /// `NotInitialized` when the contract has no admin.
    pub fn freeze_batch(env: Env, users: Vec<Address>) -> Result<(), AccrualError> {
        require_admin(&env)?;
        if users.len() > MAX_FREEZE_BATCH {
            return Err(AccrualError::BatchTooLarge);
        }
        for user in users.iter() {
            set_frozen(&env, &user, true)?;
        }
        Ok(())
    }

    /// Admin-only: unfreeze every address in `users` in one call (#1565).
    /// Emits one `freeze` event (`false`) per address.
    ///
    /// Errors: `BatchTooLarge` above [`MAX_FREEZE_BATCH`] entries,
    /// `NotInitialized` when the contract has no admin.
    pub fn unfreeze_batch(env: Env, users: Vec<Address>) -> Result<(), AccrualError> {
        require_admin(&env)?;
        if users.len() > MAX_FREEZE_BATCH {
            return Err(AccrualError::BatchTooLarge);
        }
        for user in users.iter() {
            set_frozen(&env, &user, false)?;
        }
        Ok(())
    }

    /// Whether `user` is currently frozen by [`Self::freeze`] or
    /// [`Self::freeze_batch`]. Read-only.
    pub fn is_user_frozen(env: Env, user: Address) -> bool {
        is_frozen(&env, &user)
    }
    /// Settle points earned since `last_claim_ts` into `carry_points` and
    /// `lifetime_points`, then refresh `rate` from the bot_nft contract's
    /// `get_user_total_rate`. Permissionless; safe because it only banks
    /// what time has already earned. A sequence of short intervals is
    /// preserved via the sub-hour `leftover` remainder (#909).
    ///
    /// Returns the number of points settled (0 when there was nothing to
    /// settle or the user has never started accruing).
    ///
    /// Errors: `Frozen` for a frozen user, `NotInitialized` when the
    /// bot_nft address is missing.
    pub fn sync_rate(env: Env, user: Address) -> Result<u64, AccrualError> {
        resync_rate(&env, &user, None)
    }

    /// Same as `sync_rate`, but with the user's new combined rate supplied
    /// by the bot_nft contract itself. bot_nft calls this on every mint,
    /// transfer, burn and tier-rate change.
    ///
    /// It exists because bot_nft cannot use `sync_rate` from inside its own
    /// calls: `sync_rate` reads the rate back from bot_nft, and Soroban
    /// rejects that re-entry, so the old hook failed every time. Pending
    /// rewards kept accruing at the old rate, and a sold bot kept paying its
    /// seller (#1582).
    ///
    /// Auth: the configured bot_nft contract only, so no one else can set a
    /// rate.
    ///
    /// Errors: as `sync_rate`.
    pub fn sync_rate_from_bot_nft(env: Env, user: Address, rate: u64) -> Result<u64, AccrualError> {
        let bot_nft: Address = env
            .storage()
            .instance()
            .get(&DataKey::BotNft)
            .ok_or(AccrualError::NotInitialized)?;
        bot_nft.require_auth();
        resync_rate(&env, &user, Some(rate))
    }

    /// Starts accruing for `user` at the combined rate of the bots they own,
    /// read from the bot_nft contract — never from the caller (#319).
    ///
    /// The user must already be registered (#415): an unregistered address
    /// would otherwise accrue time it can never claim, failing later inside
    /// `registry.add_points` with no actionable error.
    pub fn start_accrual(env: Env, user: Address) -> Result<(), AccrualError> {
        user.require_auth();
        let now = env.ledger().timestamp();
        let bot_nft: Address = env
            .storage()
            .instance()
            .get(&DataKey::BotNft)
            .ok_or(AccrualError::NotInitialized)?;
        let rate = BotNftClient::new(&env, &bot_nft).get_user_total_rate(&user);
        // A second start is a rate re-sync, not an error.
        if let Some(mut accrual) = env
            .storage()
            .persistent()
            .get::<_, UserAccrual>(&DataKey::UserAccrual(user.clone()))
        {
            accrual.rate = rate;
            env.storage()
                .persistent()
                .set(&DataKey::UserAccrual(user.clone()), &accrual);
            env.storage().persistent().extend_ttl(
                &DataKey::UserAccrual(user.clone()),
                LEDGER_THRESHOLD,
                LEDGER_BUMP,
            );
            env.events().publish((symbol_short!("sync"), user), rate);
            return Ok(());
        }
        let registry: Address = env
            .storage()
            .instance()
            .get(&DataKey::Registry)
            .ok_or(AccrualError::NotInitialized)?;
        let reg_client = RegistryClient::new(&env, &registry);
        if !reg_client.is_registered(&user) {
            return Err(AccrualError::NotRegistered);
        }
        if rate == 0 {
            return Err(AccrualError::NoBots);
        }
        let accrual = UserAccrual {
            user: user.clone(),
            rate,
            last_claim_ts: now,
            carry_points: 0,
            lifetime_points: 0,
            started_at: now,
            leftover: 0,
        };
        env.storage()
            .persistent()
            .set(&DataKey::UserAccrual(user.clone()), &accrual);
        env.storage().persistent().extend_ttl(
            &DataKey::UserAccrual(user.clone()),
            LEDGER_THRESHOLD,
            LEDGER_BUMP,
        );
        env.events()
            .publish((symbol_short!("start"), user.clone()), now);
        Ok(())
    }

    /// Points the user has earned since their last claim/settle, including
    /// the carried sub-hour remainder. Read-only view of what a `claim` or
    /// `settle` would bank right now.
    ///
    /// Errors: `NotStarted` when the user has no accrual record.
    pub fn pending_points(env: Env, user: Address) -> Result<u128, AccrualError> {
        let accrual: UserAccrual = env
            .storage()
            .persistent()
            .get(&DataKey::UserAccrual(user))
            .ok_or(AccrualError::NotStarted)?;
        let (pending, _) = calculate_accrued_points(&env, &accrual, env.ledger().timestamp())?;
        Ok(pending as u128)
    }

    /// Pending AMT for the whole account (#1580): the sum, across every bot
    /// `user` owns, of the AMT a `claim` would mint right now, in token base
    /// units (whole tokens scaled by `amt_scale`).
    ///
    /// Accrual is tracked per user at the combined rate of their bots, so
    /// one read covers every bot. The total counts the carried points, the
    /// points earned since the last claim/settle (including the sub-hour
    /// remainder), and referral credit the next claim would fold in. Only
    /// whole tokens are counted; points below `points_per_amt` stay pending.
    ///
    /// Read-only. Returns 0 for a user who has never started accruing.
    ///
    /// Errors: `NotInitialized` when config is missing, `ArithmeticOverflow`
    /// when the amount does not fit.
    pub fn pending_rewards(env: Env, user: Address) -> Result<i128, AccrualError> {
        let config: Config = env
            .storage()
            .instance()
            .get(&DataKey::Config)
            .ok_or(AccrualError::NotInitialized)?;
        let Some(accrual) = env
            .storage()
            .persistent()
            .get::<_, UserAccrual>(&DataKey::UserAccrual(user.clone()))
        else {
            return Ok(0);
        };
        let (earned, _) = calculate_accrued_points(&env, &accrual, env.ledger().timestamp())?;
        let referral: u64 = env
            .storage()
            .persistent()
            .get::<_, u64>(&DataKey::ReferralCredit(user))
            .unwrap_or(0)
            .min(MAX_REFERRAL_BONUS);
        let points = accrual
            .carry_points
            .saturating_add(earned)
            .saturating_add(referral);
        let (whole_amt, _) = accrual_math::points_to_amt(points, config.points_per_amt)
            .ok_or(AccrualError::InvalidConfig)?;
        (whole_amt as i128)
            .checked_mul(config.amt_scale)
            .ok_or(AccrualError::ArithmeticOverflow)
    }

    /// Seconds until the next AMT token will be earned. Returns 0 if the user
    /// already has enough carry points for the next token or if their rate is 0.
    /// Computed from carry_points, pending points, points_per_amt, and accrual rate.
    pub fn seconds_to_next_amt(env: Env, user: Address) -> Result<u64, AccrualError> {
        let accrual: UserAccrual = env
            .storage()
            .persistent()
            .get(&DataKey::UserAccrual(user))
            .ok_or(AccrualError::NotStarted)?;

        let config: Config = env
            .storage()
            .instance()
            .get(&DataKey::Config)
            .ok_or(AccrualError::NotInitialized)?;

        if accrual.rate == 0 {
            return Ok(0);
        }

        let (pending, _) = calculate_accrued_points(&env, &accrual, env.ledger().timestamp())?;
        let total_points = accrual.carry_points.saturating_add(pending);

        let points_needed = config.points_per_amt.saturating_sub(total_points);

        if points_needed == 0 {
            return Ok(0);
        }

        let seconds = ((points_needed as u128 * accrual_math::SECONDS_PER_HOUR as u128)
            .saturating_add(accrual.rate as u128 - 1))
            / (accrual.rate as u128);
        Ok(seconds as u64)
    }

    /// The user's current accrual record (`last_claim_ts`, `carry_points`,
    /// `lifetime_points`, `rate`, `started_at`), or `None` if the user has
    /// never started accruing. Read-only; does not settle.
    pub fn get_accrual_state(env: Env, user: Address) -> Option<AccrualState> {
        read_accrual_state(&env, &user)
    }

    /// Accrual states for up to `MAX_BATCH_USERS` users in one call, in the
    /// same order as `users`. Addresses with no accrual record map to `None`.
    /// Lets a leaderboard poll one simulation instead of one per row (#420).
    pub fn get_accrual_states(
        env: Env,
        users: Vec<Address>,
    ) -> Result<Vec<Option<AccrualState>>, AccrualError> {
        if users.len() > MAX_BATCH_USERS {
            return Err(AccrualError::TooManyUsers);
        }
        let mut states: Vec<Option<AccrualState>> = Vec::new(&env);
        for user in users.iter() {
            states.push_back(read_accrual_state(&env, &user));
        }
        Ok(states)
    }

    /// Settle accrued points for up to `MAX_SETTLE_USERS` users in one call,
    /// without minting and without any user's signature (#414).
    ///
    /// For each user this does exactly what `claim` does up to the mint:
    /// the points earned since `last_claim_ts` (plus the carried sub-hour
    /// remainder) are credited to the registry, added to `carry_points` and
    /// `lifetime_points`, and `last_claim_ts` moves to now. The user's next
    /// `claim` then mints from the carried balance, so a settled user ends up
    /// with the same points and the same AMT as an unsettled one.
    ///
    /// Why this is safe to leave permissionless: settling never moves value
    /// out of the system and never reduces what a user is owed. The pending
    /// amount is a pure function of stored state and the ledger clock, it is
    /// credited to the user's own registry profile, and the only field a
    /// caller can influence is *when* the credit is recorded, which `claim`
    /// would record identically. There is nothing to gain by calling it early,
    /// late, or repeatedly (a repeat within the same second credits zero), and
    /// each call is bounded by the user cap. What it enables is a keeper
    /// refreshing accounts that would otherwise let their persistent entry
    /// age toward TTL expiry.
    ///
    /// Users with no accrual record, frozen users, users with nothing pending,
    /// and users whose registry credit fails (a `fail_reg` event names them)
    /// are skipped without touching their state, so one bad address cannot
    /// block a batch. Returns the number of users settled.
    pub fn settle(env: Env, users: Vec<Address>) -> Result<u32, AccrualError> {
        if users.len() > MAX_SETTLE_USERS {
            return Err(AccrualError::TooManyUsers);
        }
        let registry: Address = env
            .storage()
            .instance()
            .get(&DataKey::Registry)
            .ok_or(AccrualError::NotInitialized)?;
        let reg_client = RegistryClient::new(&env, &registry);
        let now = env.ledger().timestamp();
        let mut settled: u32 = 0;

        for user in users.iter() {
            if is_frozen(&env, &user) {
                continue;
            }
            let Some(accrual) = env
                .storage()
                .persistent()
                .get::<_, UserAccrual>(&DataKey::UserAccrual(user.clone()))
            else {
                continue;
            };
            let (pending, leftover) = calculate_accrued_points(&env, &accrual, now)?;
            if pending == 0 {
                continue;
            }
            let reg_res = reg_client.try_add_points(&user, &pending);
            if reg_res.is_err() || matches!(&reg_res, Ok(Err(_))) {
                let code = invoke_err_code(&reg_res);
                env.events()
                    .publish((symbol_short!("fail_reg"), user.clone()), code);
                continue;
            }
            let updated = UserAccrual {
                user: accrual.user,
                rate: accrual.rate,
                last_claim_ts: now,
                carry_points: accrual.carry_points.saturating_add(pending),
                lifetime_points: accrual.lifetime_points.saturating_add(pending),
                started_at: accrual.started_at,
                leftover,
            };
            env.storage()
                .persistent()
                .set(&DataKey::UserAccrual(user.clone()), &updated);
            env.storage().persistent().extend_ttl(
                &DataKey::UserAccrual(user.clone()),
                LEDGER_THRESHOLD,
                LEDGER_BUMP,
            );
            env.events().publish(
                (symbol_short!("settle"), user),
                (pending, updated.carry_points, updated.lifetime_points),
            );
            settled += 1;
        }
        env.storage()
            .instance()
            .extend_ttl(LEDGER_THRESHOLD, LEDGER_BUMP);
        Ok(settled)
    }

    /// Settle the user's earned points and mint AMT for every full
    /// `points_per_amt` worth. Points are credited to the registry, whole
    /// tokens are minted from `token_contract` (scaled by `amt_scale`, #410),
    /// and the sub-threshold carry is kept for the next claim.
    ///
    /// Auth: `user.require_auth()`. An overlapping claim returns
    /// `Err(AccrualError::OverlappingClaim)`.
    ///
    /// `token_contract` and `registry` are passed per call rather than read
    /// from storage for the token so a deployment can point claims at a
    /// rotated token while historical callers keep working.
    ///
    /// Returns the number of points settled (not tokens minted).
    ///
    /// Errors: `Frozen` for a frozen user, `NotStarted` when accrual never
    /// began, `NotInitialized` when config is missing, `RegistryCallFailed`
    /// when the registry credit fails (a `fail_reg` event carries the error
    /// code), `TokenMintFailed` when the mint fails (a `fail_mint` event
    /// carries the error code).
    pub fn claim(
        env: Env,
        user: Address,
        _token_contract: Address,
        _registry: Address,
    ) -> Result<i128, AccrualError> {
        // #1320: the real token/registry are stored at initialization. Never
        // trust caller-supplied addresses — a stub would advance counters and
        // emit a mint event without touching the real contracts. The parameter
        // names are kept (underscored) for ABI/client compatibility.
        user.require_auth();
        require_unfrozen(&env, &user)?;
        require_accrual_unpaused(&env)?;
        let token_contract: Address = env
            .storage()
            .instance()
            .get(&DataKey::Token)
            .ok_or(AccrualError::NotInitialized)?;
        let registry: Address = env
            .storage()
            .instance()
            .get(&DataKey::Registry)
            .ok_or(AccrualError::NotInitialized)?;

        if env.storage().temporary().has(&DataKey::ReentrancyGuard) {
            return Err(AccrualError::OverlappingClaim);
        }
        env.storage()
            .temporary()
            .set(&DataKey::ReentrancyGuard, &true);

        let accrual: UserAccrual = env
            .storage()
            .persistent()
            .get(&DataKey::UserAccrual(user.clone()))
            .ok_or(AccrualError::NotStarted)?;

        let current_ts = env.ledger().timestamp();
        // #1584: period bounds for this claim, so an indexer can reconstruct
        // the earnings window without re-deriving it from prior events.
        let period_start = accrual.last_claim_ts;
        let period_end = current_ts;
        let (earned, leftover) = calculate_accrued_points(&env, &accrual, current_ts)?;
        // #1574: referral bonus points this user earned as a referrer are
        // settled alongside their own accrual.
        let pending = earned.saturating_add(take_referral_credit(&env, &user));

        let config: Config = env
            .storage()
            .instance()
            .get(&DataKey::Config)
            .ok_or(AccrualError::NotInitialized)?;

        // Total redeemable carry points
        let updated_carry = accrual.carry_points.saturating_add(pending);

        // Number of AMT tokens to mint, and the points below the mint
        // threshold to carry forward; the sub-hour remainder of the accrual
        // is carried in `leftover`.
        let (amt_to_mint, remaining_carry) =
            accrual_math::points_to_amt(updated_carry, config.points_per_amt)
                .ok_or(AccrualError::InvalidConfig)?;

        // Lifetime points accumulation
        let updated_lifetime = accrual.lifetime_points.saturating_add(pending);

        let updated_accrual = UserAccrual {
            user: accrual.user,
            rate: accrual.rate,
            last_claim_ts: current_ts,
            carry_points: remaining_carry,
            lifetime_points: updated_lifetime,
            started_at: accrual.started_at,
            leftover,
        };
        env.storage()
            .persistent()
            .set(&DataKey::UserAccrual(user.clone()), &updated_accrual);

        let reg_client = RegistryClient::new(&env, &registry);

        let reg_res = reg_client.try_add_points(&user, &pending);
        if reg_res.is_err() || matches!(&reg_res, Ok(Err(_))) {
            let code = invoke_err_code(&reg_res);
            env.events()
                .publish((symbol_short!("fail_reg"), user.clone()), code);
            return Err(AccrualError::RegistryCallFailed);
        }

        // #1574: the first claim that earns this user a reward credits their
        // referrer the configured bonus.
        if earned > 0 {
            pay_referral_bonus(&env, &registry, &user);
        }

        if amt_to_mint > 0 {
            let token_client = TokenClient::new(&env, &token_contract);

            // Scale by token decimals so minting "1 AMT" = 10^decimals base units (#410).
            let mint_amount = (amt_to_mint as i128)
                .checked_mul(config.amt_scale)
                .ok_or(AccrualError::TokenMintFailed)?;
            let mint_res = token_client.try_mint(&user, &mint_amount);
            if mint_res.is_err() || matches!(&mint_res, Ok(Err(_))) {
                let code = invoke_err_code(&mint_res);
                env.events()
                    .publish((symbol_short!("fail_mint"), user.clone()), code);
                return Err(AccrualError::TokenMintFailed);
            }

            let claimed_res = reg_client.try_add_claimed_amt(&user, &(amt_to_mint as i128));
            if claimed_res.is_err() || matches!(&claimed_res, Ok(Err(_))) {
                let code = invoke_err_code(&claimed_res);
                env.events()
                    .publish((symbol_short!("fail_reg"), user.clone()), code);
                return Err(AccrualError::RegistryCallFailed);
            }

            env.events()
                .publish((symbol_short!("mint"), user.clone()), mint_amount);
        }

        env.storage().persistent().extend_ttl(
            &DataKey::UserAccrual(user.clone()),
            LEDGER_THRESHOLD,
            LEDGER_BUMP,
        );
        env.storage()
            .instance()
            .extend_ttl(LEDGER_THRESHOLD, LEDGER_BUMP);

        env.events().publish(
            (symbol_short!("claim"), user),
            (pending, remaining_carry, updated_lifetime, period_start, period_end),
        );

        // Release the guard on the success path; a failed invocation rolls
        // the temporary entry back on its own.
        env.storage().temporary().remove(&DataKey::ReentrancyGuard);
        Ok(pending as i128)
    }

    /// Claim all rewards accrued by the caller's owned bots (#1579).
    ///
    /// Accrual is intentionally maintained per user rather than per bot, so
    /// this entry point settles the caller's aggregate rate in one operation;
    /// it is equivalent to claiming every owned bot without repeated token
    /// and registry calls. The caller must authorize the operation exactly as
    /// with `claim`.
    pub fn claim_all(
        env: Env,
        user: Address,
        token_contract: Address,
        registry: Address,
    ) -> Result<i128, AccrualError> {
        Self::claim(env, user, token_contract, registry)
    }

    /// Admin-only: change how many points one whole AMT token costs. The
    /// new value must be non-zero and within a 2x jump of the current
    /// value, so a misconfiguration cannot silently devalue or revalue
    /// every user's carry. `amt_scale` is preserved. Emits `cfg_upd` with
    /// the old and new values.
    ///
    /// Auth: admin only.
    ///
    /// Errors: `NotInitialized`, `InvalidConfig` when `points_per_amt` is
    /// zero or moves more than 2x in either direction.
    pub fn set_points_per_amt(env: Env, points_per_amt: u64) -> Result<(), AccrualError> {
        let admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(AccrualError::NotInitialized)?;
        admin.require_auth();

        if points_per_amt == 0 {
            return Err(AccrualError::InvalidConfig);
        }

        let current_config: Config = env
            .storage()
            .instance()
            .get(&DataKey::Config)
            .ok_or(AccrualError::NotInitialized)?;
        let old_val = current_config.points_per_amt;

        // Bound changes to at most 2x jump in either direction
        if points_per_amt > old_val.saturating_mul(2) || points_per_amt.saturating_mul(2) < old_val
        {
            return Err(AccrualError::InvalidConfig);
        }

        // Preserve the token scale configured at initialize time (#410) while
        // updating the points-per-AMT threshold.
        let updated_config = Config {
            points_per_amt,
            amt_scale: current_config.amt_scale,
        };
        env.storage()
            .instance()
            .set(&DataKey::Config, &updated_config);

        env.events()
            .publish((symbol_short!("cfg_upd"), admin), (old_val, points_per_amt));

        Ok(())
    }

    /// Admin-only: set the referral bonus, in points, credited to a referrer
    /// when a user they referred claims their first reward (#1574). `0`
    /// disables the bonus. The referrer receives the points on their own next
    /// `claim`. Emits `ref_cfg` with the old and new values.
    ///
    /// Errors: `NotInitialized`, `InvalidConfig` above [`MAX_REFERRAL_BONUS`].
    pub fn set_referral_bonus(env: Env, points: u64) -> Result<(), AccrualError> {
        require_admin(&env)?;
        if points > MAX_REFERRAL_BONUS {
            return Err(AccrualError::InvalidConfig);
        }
        let old: u64 = env
            .storage()
            .instance()
            .get(&DataKey::ReferralBonus)
            .unwrap_or(0);
        env.storage()
            .instance()
            .set(&DataKey::ReferralBonus, &points);
        env.events()
            .publish((symbol_short!("ref_cfg"),), (old, points));
        Ok(())
    }

    /// The configured referral bonus in points (0 = disabled). Read-only.
    pub fn referral_bonus(env: Env) -> u64 {
        env.storage()
            .instance()
            .get(&DataKey::ReferralBonus)
            .unwrap_or(0)
    }

    /// Referral bonus points owed to `referrer`, not yet settled by a claim.
    /// Read-only.
    pub fn referral_credit(env: Env, referrer: Address) -> u64 {
        env.storage()
            .persistent()
            .get(&DataKey::ReferralCredit(referrer))
            .unwrap_or(0)
    }

    /// The accrual admin address recorded at initialization.
    ///
    /// Errors: `NotInitialized` before the contract is set up.
    pub fn admin(env: Env) -> Result<Address, AccrualError> {
        env.storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(AccrualError::NotInitialized)
    }

    /// Proposes a new accrual administrator. The current administrator remains
    /// active until the nominee calls [`Self::accept_admin`].
    pub fn propose_admin(env: Env, new_admin: Address) -> Result<(), AccrualError> {
        let current = require_admin_address(&env)?;
        if current == new_admin {
            return Err(AccrualError::Unauthorized);
        }
        env.storage().instance().set(&DataKey::PendingAdmin, &new_admin);
        env.events().publish((soroban_sdk::Symbol::new(&env, "admin_prop"), current), new_admin);
        Ok(())
    }

    /// Accepts the pending administrator nomination.
    pub fn accept_admin(env: Env) -> Result<(), AccrualError> {
        let pending: Address = env.storage().instance().get(&DataKey::PendingAdmin)
            .ok_or(AccrualError::NoPendingAdmin)?;
        pending.require_auth();
        env.storage().instance().set(&DataKey::Admin, &pending);
        env.storage().instance().remove(&DataKey::PendingAdmin);
        env.events().publish((symbol_short!("admin_upd"),), pending);
        Ok(())
    }

    /// Returns the nominated administrator, when a transfer is pending.
    pub fn pending_admin(env: Env) -> Option<Address> {
        env.storage().instance().get(&DataKey::PendingAdmin)
    }

    /// Settle `user`'s pending points to the registry, bank them into
    /// `carry_points`/`lifetime_points`, then zero the rate so accrual
    /// pauses. The record is kept (not deleted) so the carry and the
    /// sub-hour remainder stay claimable (#908); `start_accrual` resumes
    /// by re-syncing the rate from bot_nft.
    ///
    /// Auth: `user.require_auth()`.
    ///
    /// Errors: `NotStarted` when the user has no accrual record.
    pub fn stop_accrual(env: Env, user: Address, _registry: Address) -> Result<(), AccrualError> {
        // #1321: use the stored registry and block frozen users, matching
        // claim()/start_accrual(). The registry parameter is kept (underscored)
        // for ABI/client compatibility.
        user.require_auth();
        require_unfrozen(&env, &user)?;
        let registry: Address = env
            .storage()
            .instance()
            .get(&DataKey::Registry)
            .ok_or(AccrualError::NotInitialized)?;
        let mut accrual: UserAccrual = env
            .storage()
            .persistent()
            .get(&DataKey::UserAccrual(user.clone()))
            .ok_or(AccrualError::NotStarted)?;
        let current_ts = env.ledger().timestamp();
        let (pending, leftover) = calculate_accrued_points(&env, &accrual, current_ts)?;
        if pending > 0 {
            RegistryClient::new(&env, &registry).add_points(&user, &pending);
        }
        // Keep the record instead of deleting it so the carry (and the
        // sub-hour remainder) stays claimable (#908). A rate of 0 pauses
        // accrual until `start_accrual` re-syncs the rate.
        accrual.carry_points = accrual.carry_points.saturating_add(pending);
        accrual.lifetime_points = accrual.lifetime_points.saturating_add(pending);
        accrual.last_claim_ts = current_ts;
        accrual.leftover = leftover;
        accrual.rate = 0;
        env.storage()
            .persistent()
            .set(&DataKey::UserAccrual(user.clone()), &accrual);
        env.storage().persistent().extend_ttl(
            &DataKey::UserAccrual(user.clone()),
            LEDGER_THRESHOLD,
            LEDGER_BUMP,
        );
        env.events()
            .publish((symbol_short!("stopped"), user), pending);
        Ok(())
    }

    /// The accrual configuration (`points_per_amt`, `amt_scale`).
    ///
    /// Errors: `NotInitialized` before the contract is set up.
    pub fn config(env: Env) -> Result<Config, AccrualError> {
        env.storage()
            .instance()
            .get(&DataKey::Config)
            .ok_or(AccrualError::NotInitialized)
    }
}

#[cfg(test)]
extern crate std;

#[cfg(test)]
mod test {
    use super::*;
    use automint_bot_nft::{BotNFTContractClient, BotTier};
    use automint_testutils::{deploy_all, register_user};
    use automint_token::{DataKey as TokenDataKey, MintLimit as TokenMintLimit};
    use soroban_sdk::{testutils::Address as _, testutils::Ledger, Env};

    /// One hour in seconds. A Basic bot accrues 1 point per hour, so tests
    /// advance time in whole hours to get whole points.
    const HOUR: u64 = 3600;

    fn setup() -> (
        Env,
        Address,
        Address,
        Address,
        AccrualContractClient<'static>,
    ) {
        let (env, admin, registry, token, _bot_nft, client) = setup_with_bot_nft();
        (env, admin, registry, token, client)
    }

    fn setup_with_bot_nft() -> (
        Env,
        Address,
        Address,
        Address,
        BotNFTContractClient<'static>,
        AccrualContractClient<'static>,
    ) {
        let deployment = deploy_all(Env::default());
        let client = AccrualContractClient::new(&deployment.env, &deployment.accrual_id);
        let bot_nft = BotNFTContractClient::new(&deployment.env, &deployment.bot_nft_id);
        (
            deployment.env,
            deployment.admin,
            deployment.registry_id,
            deployment.token_id,
            bot_nft,
            client,
        )
    }

    #[test]
    fn admin_can_configure_the_token_mint_limit() {
        let (env, _admin, _registry, token, client) = setup();
        client.set_mint_limit(&1_000_i128, &100_u32);

        let limit: TokenMintLimit = env.as_contract(&token, || {
            env.storage()
                .instance()
                .get(&TokenDataKey::MintLimit)
                .unwrap()
        });
        assert_eq!(limit.max_per_window, 1_000);
        assert_eq!(limit.window_ledgers, 100);
    }

    #[test]
    fn non_admin_cannot_configure_the_token_mint_limit() {
        let (env, _admin, _registry, _token, client) = setup();
        env.mock_auths(&[]);

        assert!(client.try_set_mint_limit(&1_000_i128, &100_u32).is_err());
    }

    // --- Token-admin passthroughs: the accrual contract is the token admin in
    // production, so every admin-only token call has to be forwarded through
    // it with contract auth. Without these, pause/upgrade/admin rotation are
    // unreachable forever.

    #[test]
    fn admin_can_pause_and_unpause_token_through_accrual() {
        use automint_token::AMTTokenClient;
        let (env, _admin, _registry, token, client) = setup();
        let token_client = AMTTokenClient::new(&env, &token);

        assert!(!token_client.paused());
        client.pause_token();
        assert!(token_client.paused());
        client.unpause_token();
        assert!(!token_client.paused());
    }

    #[test]
    fn non_admin_cannot_forward_token_admin_calls() {
        let (env, _admin, _registry, _token, client) = setup();
        env.mock_auths(&[]);
        let hash = soroban_sdk::BytesN::from_array(&env, &[0u8; 32]);

        assert!(client.try_pause_token().is_err());
        assert!(client.try_unpause_token().is_err());
        assert!(client.try_upgrade_token(&hash).is_err());
        assert!(client
            .try_set_token_admin(&Address::generate(&env))
            .is_err());
        assert!(client.try_cancel_token_admin_transfer().is_err());
        assert!(client.try_set_token_max_supply(&Some(1_000_i128)).is_err());
    }

    #[test]
    fn admin_can_rotate_token_admin_through_accrual() {
        use automint_token::AMTTokenClient;
        let (env, _admin, _registry, token, client) = setup();
        let token_client = AMTTokenClient::new(&env, &token);
        let new_admin = Address::generate(&env);

        client.set_token_admin(&new_admin);
        assert_eq!(token_client.pending_admin(), Some(new_admin.clone()));
        // The accrual contract is still the active admin until the nominee accepts.
        assert_eq!(token_client.admin(), client.address);

        token_client.accept_admin();
        assert_eq!(token_client.admin(), new_admin);
        assert_eq!(token_client.pending_admin(), None);
    }

    #[test]
    fn admin_can_cancel_pending_token_admin_rotation() {
        use automint_token::AMTTokenClient;
        let (env, _admin, _registry, token, client) = setup();
        let token_client = AMTTokenClient::new(&env, &token);

        client.set_token_admin(&Address::generate(&env));
        assert!(token_client.pending_admin().is_some());
        client.cancel_token_admin_transfer();
        assert_eq!(token_client.pending_admin(), None);
    }

    #[test]
    fn admin_can_set_token_max_supply_and_metadata_through_accrual() {
        use automint_token::AMTTokenClient;
        let (env, _admin, _registry, token, client) = setup();
        let token_client = AMTTokenClient::new(&env, &token);

        client.set_token_max_supply(&Some(1_000_i128));
        assert_eq!(token_client.max_supply(), Some(1_000));
        client.set_token_max_supply(&None);
        assert_eq!(token_client.max_supply(), None);

        client.set_token_metadata(
            &soroban_sdk::String::from_str(&env, "AutoMint Token"),
            &soroban_sdk::String::from_str(&env, "AMT2"),
        );
        assert_eq!(
            token_client.symbol(),
            soroban_sdk::String::from_str(&env, "AMT2")
        );
    }

    static NEXT_AUTO_NAME: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    /// Registers `user` (if not already), mints a free Basic bot (rate 1)
    /// for them, and starts their accrual.
    ///
    /// `start_accrual` requires registration (#415), so the helper registers
    /// first with a unique auto-username; an explicit prior registration by
    /// the caller is kept (`AlreadyRegistered` is ignored).
    fn start_basic(env: &Env, client: &AccrualContractClient, user: &Address) {
        let registry_id: Address = env.as_contract(&client.address, || {
            env.storage().instance().get(&DataKey::Registry).unwrap()
        });
        let reg_client = automint_registry::RegistryContractClient::new(env, &registry_id);
        let n = NEXT_AUTO_NAME.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let auto_name = std::format!("autouser{n}");
        let _ = reg_client.try_register(user, &soroban_sdk::String::from_str(env, &auto_name));
        let bot_nft_id: Address = env.as_contract(&client.address, || {
            env.storage().instance().get(&DataKey::BotNft).unwrap()
        });
        BotNFTContractClient::new(env, &bot_nft_id).mint_basic(user);
        client.start_accrual(user);
    }

    #[test]
    fn test_initialize() {
        let (_env, _admin, _registry, _token, client) = setup();
        let config = client.config();
        assert_eq!(config.points_per_amt, 100);
    }

    #[test]
    fn test_double_initialize_fails() {
        let (_env, _admin, _registry, _token, client) = setup();
        let result = client.try_initialize(
            &_admin,
            &Address::generate(&_env),
            &_registry,
            &_token,
            &100_u64,
        );
        assert_eq!(result, Err(Ok(AccrualError::AlreadyInitialized)));
    }

    #[test]
    fn test_initialize_zero_points_per_amt_fails() {
        let env = Env::default();
        env.mock_all_auths();
        let id = env.register_contract(None, AccrualContract);
        let client = AccrualContractClient::new(&env, &id);
        let admin = Address::generate(&env);
        let result = client.try_initialize(
            &admin,
            &Address::generate(&env),
            &Address::generate(&env),
            &Address::generate(&env),
            &0_u64,
        );
        assert_eq!(result, Err(Ok(AccrualError::InvalidConfig)));
    }

    #[test]
    fn test_start_accrual() {
        let (env, _admin, _registry, _token, client) = setup();
        let user = Address::generate(&env);
        start_basic(&env, &client, &user);
        assert_eq!(client.pending_points(&user), 0);
    }

    #[test]
    fn test_start_accrual_initializes_correctly() {
        let (env, _admin, _registry, _token, client) = setup();
        let user = Address::generate(&env);
        let start_ts = env.ledger().timestamp();

        start_basic(&env, &client, &user);

        let state = client.get_accrual_state(&user).unwrap();
        assert_eq!(state.last_claim_ts, start_ts);
        assert_eq!(state.carry_points, 0);
        assert_eq!(state.lifetime_points, 0);
        // #418: the state carries everything the dashboard needs in one call.
        assert_eq!(state.rate, 1);
        assert_eq!(state.started_at, start_ts);
    }

    #[test]
    fn test_accrual_state_carries_rate_and_started_at() {
        let (env, _admin, _registry, _token, client) = setup();
        let user = Address::generate(&env);
        let start_ts = env.ledger().timestamp();
        start_basic(&env, &client, &user);

        // The returned projection matches the stored record's rate and
        // started_at instead of dropping them (#418).
        let state = client.get_accrual_state(&user).unwrap();
        assert_eq!(state.rate, 1);
        assert_eq!(state.started_at, start_ts);

        env.ledger().with_mut(|l| {
            l.timestamp += 10 * HOUR;
        });
        let state = client.get_accrual_state(&user).unwrap();
        assert_eq!(state.rate, 1);
        assert_eq!(state.started_at, start_ts);
    }

    #[test]
    fn test_double_start_accrual_resyncs_rate() {
        let (env, _admin, _registry, _token, client) = setup();
        let user = Address::generate(&env);
        start_basic(&env, &client, &user);
        // A second start is not an error: it re-syncs the rate from bot_nft.
        let result = client.try_start_accrual(&user);
        assert_eq!(result, Ok(Ok(())));
        env.ledger().with_mut(|ledger| ledger.timestamp += 3600);
        assert_eq!(client.pending_points(&user), 1);
    }

    #[test]
    fn test_pending_points_calculation() {
        let (env, _admin, _registry, _token, client) = setup();
        let user = Address::generate(&env);
        start_basic(&env, &client, &user);

        env.ledger().with_mut(|ledger| {
            ledger.sequence_number += 100;
            ledger.timestamp += 500 * HOUR;
        });

        let pending = client.pending_points(&user);
        assert!(pending > 0);
    }

    #[test]
    fn test_claim_resets_timestamp() {
        let (env, _admin, registry, token, client) = setup();
        let user = Address::generate(&env);
        register_user(&env, &registry, &user, "user1");
        start_basic(&env, &client, &user);

        env.ledger().with_mut(|ledger| {
            ledger.sequence_number += 10;
            ledger.timestamp += 50 * HOUR;
        });

        let _pending = client.claim(&user, &token, &registry);
        assert_eq!(client.pending_points(&user), 0);
    }

    #[test]
    fn test_claim_below_threshold_mints_nothing() {
        let (env, _admin, registry, token, client) = setup();
        let user = Address::generate(&env);
        register_user(&env, &registry, &user, "user1");
        // Basic bot = 1 point/hour, so 50h = 50 points < 100 threshold
        start_basic(&env, &client, &user);

        env.ledger().with_mut(|ledger| {
            ledger.sequence_number += 10;
            ledger.timestamp += 50 * HOUR;
        });

        let pending = client.claim(&user, &token, &registry);
        assert_eq!(pending, 50);
    }

    #[test]
    fn test_claim_accumulates_total_claimed() {
        let (env, _admin, registry, token, client) = setup();
        let user = Address::generate(&env);
        register_user(&env, &registry, &user, "user1");
        // Basic bot = 1 point/hour, stays below 100 threshold per claim
        start_basic(&env, &client, &user);

        env.ledger().with_mut(|ledger| {
            ledger.sequence_number += 10;
            ledger.timestamp += 30 * HOUR;
        });

        let pending = client.claim(&user, &token, &registry);
        assert_eq!(pending, 30);

        env.ledger().with_mut(|ledger| {
            ledger.sequence_number += 10;
            ledger.timestamp += 30 * HOUR;
        });

        let pending2 = client.claim(&user, &token, &registry);
        assert_eq!(pending2, 30);
    }

    #[test]
    fn test_claim_not_started_fails() {
        let (env, _admin, registry, token, client) = setup();
        let user = Address::generate(&env);
        let result = client.try_claim(&user, &token, &registry);
        assert_eq!(result, Err(Ok(AccrualError::NotStarted)));
    }

    #[test]
    fn test_pending_points_uses_hourly_rate() {
        let (env, _admin, _registry, _token, client) = setup();
        let user = Address::generate(&env);
        // Basic bot = 1 pt/hr, elapsed=3600h → exactly 3600 points
        start_basic(&env, &client, &user);
        env.ledger().with_mut(|l| {
            l.timestamp += 3600 * HOUR;
        });
        assert_eq!(client.pending_points(&user), 3600);
    }

    #[test]
    fn test_accrual_state_read() {
        let (env, _admin, _registry, _token, client) = setup();
        let user = Address::generate(&env);
        start_basic(&env, &client, &user);
        // pending_points returns 0 at t=0 (no elapsed)
        assert_eq!(client.pending_points(&user), 0);
    }

    #[test]
    fn test_get_accrual_state_returns_none_before_start() {
        let (env, _admin, _registry, _token, client) = setup();
        let user = Address::generate(&env);

        assert!(client.get_accrual_state(&user).is_none());
    }

    #[test]
    fn test_get_accrual_state_returns_started_state() {
        let (env, _admin, _registry, _token, client) = setup();
        let user = Address::generate(&env);
        start_basic(&env, &client, &user);

        let state = client.get_accrual_state(&user).unwrap();
        assert_eq!(state.last_claim_ts, env.ledger().timestamp());
        assert_eq!(state.carry_points, 0);
        assert_eq!(state.lifetime_points, 0);
        assert_eq!(state.rate, 1);
        assert_eq!(state.started_at, env.ledger().timestamp());
    }

    #[test]
    fn test_get_accrual_state_after_pending() {
        let (env, _admin, _registry, _token, client) = setup();
        let user = Address::generate(&env);
        start_basic(&env, &client, &user);

        // Advance time so pending_points > 0, but don't claim (avoids cross-contract auth)
        env.ledger().with_mut(|l| {
            l.timestamp += 7200 * HOUR;
        });

        let state = client.get_accrual_state(&user).unwrap();
        assert_eq!(state.carry_points, 0);
        assert_eq!(state.lifetime_points, 0);
        assert_eq!(state.last_claim_ts, env.ledger().timestamp() - 7200 * HOUR);
        assert_eq!(client.pending_points(&user), 7200);
    }

    #[test]
    fn test_get_accrual_state_multiple_users_independent() {
        let (env, _admin, _registry, _token, client) = setup();
        let u1 = Address::generate(&env);
        let u2 = Address::generate(&env);
        start_basic(&env, &client, &u1);
        start_basic(&env, &client, &u2);

        let s1 = client.get_accrual_state(&u1).unwrap();
        let s2 = client.get_accrual_state(&u2).unwrap();
        assert_eq!(s1.carry_points, 0);
        assert_eq!(s1.lifetime_points, 0);
        assert_eq!(s2.carry_points, 0);
        assert_eq!(s2.lifetime_points, 0);
        assert!(client.get_accrual_state(&Address::generate(&env)).is_none());
    }

    #[test]
    fn test_get_accrual_states_returns_one_entry_per_user_in_order() {
        let (env, _admin, _registry, _token, client) = setup();
        let started = Address::generate(&env);
        let unknown = Address::generate(&env);
        start_basic(&env, &client, &started);

        let users = soroban_sdk::vec![&env, unknown.clone(), started.clone()];
        let states = client.get_accrual_states(&users);

        assert_eq!(states.len(), 2);
        assert!(states.get(0).unwrap().is_none());
        assert!(states.get(1).unwrap().is_some());
    }

    #[test]
    fn test_get_accrual_states_rejects_more_than_the_cap() {
        let (env, _admin, _registry, _token, client) = setup();
        let mut users: Vec<Address> = Vec::new(&env);
        for _ in 0..(MAX_BATCH_USERS + 1) {
            users.push_back(Address::generate(&env));
        }
        assert_eq!(
            client.try_get_accrual_states(&users),
            Err(Ok(AccrualError::TooManyUsers))
        );
    }

    #[test]
    fn test_get_accrual_states_accepts_exactly_the_cap() {
        let (env, _admin, _registry, _token, client) = setup();
        let mut users: Vec<Address> = Vec::new(&env);
        for _ in 0..MAX_BATCH_USERS {
            users.push_back(Address::generate(&env));
        }
        assert_eq!(client.get_accrual_states(&users).len(), MAX_BATCH_USERS);
    }

    #[test]
    fn test_claim_with_zero_elapsed_returns_zero() {
        let (env, _admin, registry, token, client) = setup();
        let user = Address::generate(&env);
        register_user(&env, &registry, &user, "zeroelapsed");
        start_basic(&env, &client, &user);
        let pending = client.claim(&user, &token, &registry);
        assert_eq!(pending, 0);
    }

    #[test]
    fn test_claim_after_claim_with_no_elapsed_returns_zero() {
        let (env, _admin, registry, token, client) = setup();
        let user = Address::generate(&env);
        register_user(&env, &registry, &user, "noelapsed");
        start_basic(&env, &client, &user);

        env.ledger().with_mut(|l| {
            l.timestamp += 100 * HOUR;
        });
        let _ = client.claim(&user, &token, &registry);
        let pending2 = client.claim(&user, &token, &registry);
        assert_eq!(pending2, 0);
    }

    #[test]
    fn test_claim_carries_sub_hour_remainder_forward() {
        let (env, _admin, registry, token, client) = setup();
        let user = Address::generate(&env);
        register_user(&env, &registry, &user, "leftover");
        start_basic(&env, &client, &user);

        env.ledger().with_mut(|l| l.timestamp += HOUR / 2);
        assert_eq!(client.claim(&user, &token, &registry), 0);

        let saved: UserAccrual = env.as_contract(&client.address, || {
            env.storage()
                .persistent()
                .get(&DataKey::UserAccrual(user.clone()))
                .unwrap()
        });
        assert_eq!(saved.leftover, HOUR / 2);

        env.ledger().with_mut(|l| l.timestamp += HOUR / 2);
        assert_eq!(client.claim(&user, &token, &registry), 1);
    }

    #[test]
    fn test_claim_unregistered_user_fails() {
        let (env, _admin, _registry, _token, client) = setup();
        let user = Address::generate(&env);
        let result = client.try_claim(&user, &_token, &_registry);
        assert_eq!(result, Err(Ok(AccrualError::NotStarted)));
    }

    #[test]
    fn test_start_accrual_without_bots_fails() {
        let (env, _admin, _registry, _token, client) = setup();
        let user = Address::generate(&env);
        // Registration is checked before the bot rate (#415), so an
        // unregistered address without bots gets NotRegistered, not NoBots.
        let result = client.try_start_accrual(&user);
        assert_eq!(result, Err(Ok(AccrualError::NotRegistered)));
        assert!(client.get_accrual_state(&user).is_none());
    }

    #[test]
    fn test_start_accrual_registered_without_bots_fails_with_no_bots() {
        let (env, _admin, registry, _token, client) = setup();
        let user = Address::generate(&env);
        register_user(&env, &registry, &user, "nobotuser");
        // Registered but owns no bots: the error is NoBots, proving
        // NotRegistered and NoBots are distinguishable (#415).
        let result = client.try_start_accrual(&user);
        assert_eq!(result, Err(Ok(AccrualError::NoBots)));
        assert!(client.get_accrual_state(&user).is_none());
    }

    #[test]
    fn test_start_accrual_unregistered_with_bot_fails_then_succeeds_after_register() {
        let (env, _admin, registry, _token, bot_nft, client) = setup_with_bot_nft();
        let user = Address::generate(&env);
        // Give the user a bot so the rate check would pass; the failure must
        // still be NotRegistered because registration comes first (#415).
        bot_nft.mint_basic(&user);
        let result = client.try_start_accrual(&user);
        assert_eq!(result, Err(Ok(AccrualError::NotRegistered)));
        assert!(client.get_accrual_state(&user).is_none());
        // Registering then starting works.
        register_user(&env, &registry, &user, "latebloomer");
        client.start_accrual(&user);
        assert!(client.get_accrual_state(&user).is_some());
    }

    #[test]
    fn test_start_accrual_basic_bot_rate_is_one() {
        let (env, _admin, _registry, _token, client) = setup();
        let user = Address::generate(&env);
        start_basic(&env, &client, &user);

        env.ledger().with_mut(|l| l.timestamp += HOUR);
        assert_eq!(client.pending_points(&user), 1);
    }

    #[test]
    fn test_start_accrual_basic_plus_gold_rate() {
        let (env, _admin, registry, _token, bot_nft, client) = setup_with_bot_nft();
        let user = Address::generate(&env);
        register_user(&env, &registry, &user, "goldrate");
        bot_nft.mint_basic(&user);
        let gold = bot_nft.get_bot(&bot_nft.admin_mint(&user, &BotTier::Gold));
        client.start_accrual(&user);

        // Basic (1) + Gold (100 plus a 0-5% rarity bonus) = 101..=106.
        let expected = 1 + gold.accrual_rate;
        assert!((101..=106).contains(&expected));
        env.ledger().with_mut(|l| l.timestamp += HOUR);
        assert_eq!(client.pending_points(&user), expected as u128);
    }

    #[test]
    fn test_pending_points_not_started_fails() {
        let (env, _admin, _registry, _token, client) = setup();
        let user = Address::generate(&env);
        let result = client.try_pending_points(&user);
        assert_eq!(result, Err(Ok(AccrualError::NotStarted)));
    }

    #[test]
    fn test_pending_points_zero_elapsed() {
        let (env, _admin, _registry, _token, client) = setup();
        let user = Address::generate(&env);
        start_basic(&env, &client, &user);
        assert_eq!(client.pending_points(&user), 0);
    }

    #[test]
    fn test_pending_points_correct_calculation() {
        let (env, _admin, _registry, _token, client) = setup();
        let user = Address::generate(&env);
        start_basic(&env, &client, &user);

        env.ledger().with_mut(|l| {
            l.timestamp += 1800 * HOUR;
        });

        assert_eq!(client.pending_points(&user), 1800);
    }

    #[test]
    fn test_config_returns_correct_values() {
        let (_env, _admin, _registry, _token, client) = setup();
        let config = client.config();
        assert_eq!(config.points_per_amt, 100);
        assert_eq!(config.amt_scale, 10_000_000);
    }

    #[test]
    fn test_set_points_per_amt_preserves_amt_scale() {
        let (_env, _admin, _registry, _token, client) = setup();
        client.set_points_per_amt(&200);
        let config = client.config();
        assert_eq!(config.points_per_amt, 200);
        assert_eq!(config.amt_scale, 10_000_000);
    }

    #[test]
    fn test_config_fails_before_initialize() {
        let env = Env::default();
        env.mock_all_auths();
        let id = env.register_contract(None, AccrualContract);
        let client = AccrualContractClient::new(&env, &id);
        let result = client.try_config();
        assert_eq!(result, Err(Ok(AccrualError::NotInitialized)));
    }

    #[test]
    fn test_claim_missing_config_fails_with_not_initialized() {
        let env = Env::default();
        env.mock_all_auths();
        let id = env.register_contract(None, AccrualContract);
        let client = AccrualContractClient::new(&env, &id);
        let user = Address::generate(&env);
        let token = Address::generate(&env);
        let registry = Address::generate(&env);
        // start_accrual needs an initialized contract, so seed the entry directly.
        env.as_contract(&id, || {
            env.storage().persistent().set(
                &DataKey::UserAccrual(user.clone()),
                &UserAccrual {
                    user: user.clone(),
                    rate: 1,
                    last_claim_ts: 0,
                    carry_points: 0,
                    lifetime_points: 0,
                    started_at: 0,
                    leftover: 0,
                },
            );
        });
        let result = client.try_claim(&user, &token, &registry);
        assert_eq!(result, Err(Ok(AccrualError::NotInitialized)));
    }

    #[test]
    fn test_config_persists_across_calls() {
        let (_env, _admin, _registry, _token, client) = setup();
        let c1 = client.config();
        let c2 = client.config();
        assert_eq!(c1.points_per_amt, c2.points_per_amt);
    }

    #[test]
    fn test_claim_updates_registry_total_points_and_claimed_amt() {
        let (env, _admin, registry, token, accrual) = setup();
        let user = Address::generate(&env);
        let reg_client = automint_registry::RegistryContractClient::new(&env, &registry);

        // Register user in registry
        register_user(&env, &registry, &user, "claimtest");

        // Start accrual with a Basic bot: 1 point per hour
        start_basic(&env, &accrual, &user);

        // Advance time by 3600 hours → pending = 3600 points
        // With points_per_amt=100: amt_to_mint = 3600/100 = 36, remaining = 0
        env.ledger().with_mut(|l| {
            l.timestamp += 3600 * HOUR;
            l.sequence_number += 1;
        });

        let pending = accrual.claim(&user, &token, &registry);
        assert_eq!(pending, 3600);

        // Verify registry state updated via cross-contract calls
        let profile = reg_client.get_user(&user);
        assert_eq!(profile.total_points, 3600);
        assert_eq!(profile.claimed_amt, 36);
    }

    #[test]
    fn test_claim_below_threshold_updates_registry_points_only() {
        let (env, _admin, registry, token, accrual) = setup();
        let user = Address::generate(&env);
        let reg_client = automint_registry::RegistryContractClient::new(&env, &registry);

        register_user(&env, &registry, &user, "belowthresh");

        // Basic bot → 1 pt/hr, advance 50h → 50 points < 100 threshold
        start_basic(&env, &accrual, &user);

        env.ledger().with_mut(|l| {
            l.timestamp += 50 * HOUR;
            l.sequence_number += 1;
        });

        let pending = accrual.claim(&user, &token, &registry);
        assert_eq!(pending, 50);

        let profile = reg_client.get_user(&user);
        // Points added to registry even when below mint threshold
        assert_eq!(profile.total_points, 50);
        // No tokens minted, so claimed_amt stays 0
        assert_eq!(profile.claimed_amt, 0);
    }

    #[test]
    fn test_claim_twice_accumulates_registry_state() {
        let (env, _admin, registry, token, accrual) = setup();
        let user = Address::generate(&env);
        let reg_client = automint_registry::RegistryContractClient::new(&env, &registry);

        register_user(&env, &registry, &user, "twice");

        // Basic bot → 1 pt/hr
        start_basic(&env, &accrual, &user);

        // First claim: 80 hours → 80 points (below threshold, no mint)
        env.ledger().with_mut(|l| {
            l.timestamp += 80 * HOUR;
            l.sequence_number += 1;
        });
        let pending1 = accrual.claim(&user, &token, &registry);
        assert_eq!(pending1, 80);

        // Second claim: 120 more hours → 120 points
        // Carry-forward from first claim: 80 % 100 = 80
        // updated_points = 80 + 120 = 200 → amt_to_mint = 200/100 = 2, remaining = 0
        env.ledger().with_mut(|l| {
            l.timestamp += 120 * HOUR;
            l.sequence_number += 1;
        });
        let pending2 = accrual.claim(&user, &token, &registry);
        assert_eq!(pending2, 120);

        let profile = reg_client.get_user(&user);
        // total_points accumulates both claims: 80 + 120 = 200
        assert_eq!(profile.total_points, 200);
        // Only the second claim crosses the threshold: 200/100 = 2
        assert_eq!(profile.claimed_amt, 2);
    }

    // --- Issue #417: the mint path (total >= points_per_amt) had zero
    // coverage because every claim test stayed below the threshold.
    // `deploy_all` wires the accrual contract as the token admin (mirroring
    // `scripts/deploy.sh#wire_token_admin`), so these claims mint for real.
    // Mint amounts are raw AMT units (`pending / points_per_amt`, AM-093).

    #[test]
    fn test_claim_exactly_at_threshold_mints_one() {
        use automint_token::AMTTokenClient;
        let (env, _admin, registry, token, accrual) = setup();
        let token_client = AMTTokenClient::new(&env, &token);
        let user = Address::generate(&env);
        register_user(&env, &registry, &user, "exactthresh");
        // Basic bot → 1 pt/hr; 100h → exactly 100 points = points_per_amt.
        start_basic(&env, &accrual, &user);
        env.ledger().with_mut(|l| {
            l.timestamp += 100 * HOUR;
            l.sequence_number += 1;
        });

        let pending = accrual.claim(&user, &token, &registry);
        assert_eq!(pending, 100);
        // 100 / 100 = 1 AMT minted, carry fully consumed.
        assert_eq!(token_client.balance(&user), 10_000_000);
        let state = accrual.get_accrual_state(&user).unwrap();
        assert_eq!(state.carry_points, 0);
        assert_eq!(state.lifetime_points, 100);
    }

    #[test]
    fn test_claim_just_over_threshold_mints_one_with_carry() {
        use automint_token::AMTTokenClient;
        let (env, _admin, registry, token, accrual) = setup();
        let token_client = AMTTokenClient::new(&env, &token);
        let user = Address::generate(&env);
        register_user(&env, &registry, &user, "justover");
        // 101h → 101 points: 1 AMT minted, 1 point carried.
        start_basic(&env, &accrual, &user);
        env.ledger().with_mut(|l| {
            l.timestamp += 101 * HOUR;
            l.sequence_number += 1;
        });

        let pending = accrual.claim(&user, &token, &registry);
        assert_eq!(pending, 101);
        assert_eq!(token_client.balance(&user), 10_000_000);
        let state = accrual.get_accrual_state(&user).unwrap();
        assert_eq!(state.carry_points, 1);
        assert_eq!(state.lifetime_points, 101);
    }

    #[test]
    fn test_claim_several_multiples_mints_multiple() {
        use automint_token::AMTTokenClient;
        let (env, _admin, registry, token, accrual) = setup();
        let token_client = AMTTokenClient::new(&env, &token);
        let user = Address::generate(&env);
        register_user(&env, &registry, &user, "multiples");
        // 350h → 350 points: 3 AMT minted, 50 carried.
        start_basic(&env, &accrual, &user);
        env.ledger().with_mut(|l| {
            l.timestamp += 350 * HOUR;
            l.sequence_number += 1;
        });

        let pending = accrual.claim(&user, &token, &registry);
        assert_eq!(pending, 350);
        assert_eq!(token_client.balance(&user), 30_000_000);
        let state = accrual.get_accrual_state(&user).unwrap();
        assert_eq!(state.carry_points, 50);
        assert_eq!(state.lifetime_points, 350);
        let profile =
            automint_registry::RegistryContractClient::new(&env, &registry).get_user(&user);
        assert_eq!(profile.claimed_amt, 3);
    }

    #[test]
    fn test_claim_carry_pushes_next_claim_over_threshold() {
        use automint_token::AMTTokenClient;
        let (env, _admin, registry, token, accrual) = setup();
        let token_client = AMTTokenClient::new(&env, &token);
        let user = Address::generate(&env);
        register_user(&env, &registry, &user, "carryover");
        start_basic(&env, &accrual, &user);

        // First claim: 80h → 80 points, below threshold: no mint, carry 80.
        env.ledger().with_mut(|l| {
            l.timestamp += 80 * HOUR;
            l.sequence_number += 1;
        });
        assert_eq!(accrual.claim(&user, &token, &registry), 80);
        assert_eq!(token_client.balance(&user), 0);
        assert_eq!(accrual.get_accrual_state(&user).unwrap().carry_points, 80);

        // Second claim: 30h → 30 pending; 80 carry + 30 = 110 → 1 AMT, carry 10.
        env.ledger().with_mut(|l| {
            l.timestamp += 30 * HOUR;
            l.sequence_number += 1;
        });
        assert_eq!(accrual.claim(&user, &token, &registry), 30);
        assert_eq!(token_client.balance(&user), 10_000_000);
        let state = accrual.get_accrual_state(&user).unwrap();
        assert_eq!(state.carry_points, 10);
        assert_eq!(state.lifetime_points, 110);
    }

    // --- Issue #544: storage TTL / archival coverage ---
    //
    // UserAccrual is persistent storage bumped via
    // `extend_ttl(LEDGER_THRESHOLD, LEDGER_BUMP)` on `start_accrual` and
    // `claim`. These tests simulate ledger advancement with
    // `automint_testutils::advance_ledger` to exercise that TTL/archival
    // behaviour directly.

    // Control case: accrual state started well within the TTL window is
    // still readable.
    #[test]
    fn test_accrual_state_survives_before_ttl_expiry() {
        let (env, _admin, _registry, _token, client) = setup();
        let user = Address::generate(&env);
        start_basic(&env, &client, &user);

        automint_testutils::advance_ledger(&env, LEDGER_BUMP / 2);

        let state = client.get_accrual_state(&user);
        assert!(state.is_some());
    }

    // An accrual entry whose TTL is never refreshed becomes archived once
    // the ledger sequence passes its live_until_ledger_seq. As with the
    // other contracts, the whole contract instance shares the same TTL
    // bump window here, so accessing anything past that point is rejected
    // with a hard panic caught via `catch_unwind`.
    #[test]
    fn test_accrual_state_archived_after_ttl_expiry() {
        let (env, _admin, _registry, _token, client) = setup();
        let user = Address::generate(&env);
        start_basic(&env, &client, &user);

        automint_testutils::advance_past_ttl(&env, LEDGER_BUMP);

        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            client.get_accrual_state(&user)
        }));
        assert!(outcome.is_err(), "expected archived entry access to fail");
    }

    // #544 fix verification: `claim` now also renews the contract
    // instance's TTL (previously only `initialize` did). Advancing to just
    // before the original expiry, claiming (which renews both the
    // UserAccrual entry's TTL and the instance's), then advancing well past
    // the original expiry ledger must still leave the accrual state
    // readable.
    //
    // Verified manually that this test exercises the renewal (not just Env
    // defaults) by temporarily removing the two `extend_ttl` calls at the
    // end of `claim`: with them removed, this test fails with an
    // archived-entry panic at the final `get_accrual_state` call.
    #[test]
    fn test_claim_extends_ttl_restores_access_near_expiry() {
        let (env, _admin, registry, token, client) = setup();
        let user = Address::generate(&env);
        register_user(&env, &registry, &user, "ttluser");
        start_basic(&env, &client, &user);

        automint_testutils::advance_ledger(&env, LEDGER_BUMP - 1);
        client.claim(&user, &token, &registry);

        automint_testutils::advance_ledger(&env, LEDGER_BUMP);

        let state = client.get_accrual_state(&user);
        assert!(state.is_some());
    }

    #[test]
    fn test_claim_unregistered_user_returns_registry_call_failed() {
        let (env, _admin, registry, token, client) = setup();
        let user = Address::generate(&env);
        // `start_accrual` now rejects unregistered users up front (#415), so
        // seed the accrual record directly to still cover the claim-time
        // registry failure for a record whose user has no registry profile.
        env.as_contract(&client.address, || {
            env.storage().persistent().set(
                &DataKey::UserAccrual(user.clone()),
                &UserAccrual {
                    user: user.clone(),
                    rate: 1,
                    last_claim_ts: env.ledger().timestamp(),
                    carry_points: 0,
                    lifetime_points: 0,
                    started_at: env.ledger().timestamp(),
                    leftover: 0,
                },
            );
        });
        env.ledger().with_mut(|l| {
            l.timestamp += 100 * HOUR;
        });

        let result = client.try_claim(&user, &token, &registry);
        assert_eq!(result, Err(Ok(AccrualError::RegistryCallFailed)));
    }

    #[test]
    fn test_three_claims_lifetime_and_carry_points() {
        let (env, _admin, registry, token, client) = setup();
        let user = Address::generate(&env);
        register_user(&env, &registry, &user, "threeclaims");
        // Basic bot → 1 point per hour
        start_basic(&env, &client, &user);

        // Claim 1: 100 hours → 100 points. (100 / 100 = 1 AMT, carry = 0, lifetime = 100)
        env.ledger().with_mut(|l| l.timestamp += 100 * HOUR);
        let _ = client.claim(&user, &token, &registry);

        // Claim 2: 100 hours → 100 points. (100 / 100 = 1 AMT, carry = 0, lifetime = 200)
        env.ledger().with_mut(|l| l.timestamp += 100 * HOUR);
        let _ = client.claim(&user, &token, &registry);

        // Claim 3: 50 hours → 50 points. (50 / 100 = 0 AMT, carry = 50, lifetime = 250)
        env.ledger().with_mut(|l| l.timestamp += 50 * HOUR);
        let _ = client.claim(&user, &token, &registry);

        let state = client.get_accrual_state(&user).unwrap();
        assert_eq!(state.lifetime_points, 250);
        assert_eq!(state.carry_points, 50);
    }
}

// ── Issue #543: explicit authorization tests ──────────────────────────────
//
// The module above uses `mock_all_auths()`, which makes every
// `require_auth()` call succeed unconditionally and therefore cannot catch a
// missing or incorrect auth check. Each test here exercises one
// `require_auth()` call site directly: the call must fail when the required
// signer has not authorized it, and succeed when that signer's authorization
// is explicitly mocked for exactly that invocation.
#[cfg(test)]
mod auth_tests {
    use super::*;
    use soroban_sdk::testutils::{Address as _, MockAuth, MockAuthInvoke};
    use soroban_sdk::{Env, IntoVal, String};

    struct Ctx {
        env: Env,
        id: Address,
        client: AccrualContractClient<'static>,
        registry_id: Address,
        token_id: Address,
        bot_nft_id: Address,
    }

    fn mint_basic(ctx: &Ctx, user: &Address) {
        ctx.env.mock_all_auths();
        automint_bot_nft::BotNFTContractClient::new(&ctx.env, &ctx.bot_nft_id).mint_basic(user);
    }

    fn setup() -> Ctx {
        let env = Env::default();
        let id = env.register_contract(None, AccrualContract);
        let client = AccrualContractClient::new(&env, &id);
        let admin = Address::generate(&env);

        let registry_id = env.register_contract(None, automint_registry::RegistryContract);
        let reg_client = automint_registry::RegistryContractClient::new(&env, &registry_id);
        let token_id = env.register_contract(None, automint_token::AMTToken);
        let token_client = automint_token::AMTTokenClient::new(&env, &token_id);
        let bot_nft_id = env.register_contract(None, automint_bot_nft::BotNFTContract);
        let bot_nft = automint_bot_nft::BotNFTContractClient::new(&env, &bot_nft_id);

        env.mock_all_auths();
        reg_client.initialize(&admin);
        token_client.initialize(
            &admin,
            &7u32,
            &String::from_str(&env, "AutoMint Token"),
            &String::from_str(&env, "AMT"),
        );
        bot_nft.initialize(&admin, &registry_id, &token_id);
        client.initialize(&admin, &bot_nft_id, &registry_id, &token_id, &100_u64);
        // Registry writes fail closed until writers are set (#1341).
        reg_client.set_writers(&id, &bot_nft_id);

        Ctx {
            env,
            id,
            client,
            registry_id,
            token_id,
            bot_nft_id,
        }
    }

    #[test]
    fn test_initialize_fails_without_admin_auth() {
        let env = Env::default();
        let id = env.register_contract(None, AccrualContract);
        let client = AccrualContractClient::new(&env, &id);
        let admin = Address::generate(&env);
        let bot_nft = Address::generate(&env);
        let registry = Address::generate(&env);
        let token = Address::generate(&env);

        let result = client.try_initialize(&admin, &bot_nft, &registry, &token, &100_u64);
        assert!(result.is_err());
    }

    #[test]
    fn test_initialize_succeeds_with_admin_auth() {
        let env = Env::default();
        let id = env.register_contract(None, AccrualContract);
        let client = AccrualContractClient::new(&env, &id);
        let admin = Address::generate(&env);
        let bot_nft = env.register_contract(None, automint_bot_nft::BotNFTContract);
        let bot_nft_client = automint_bot_nft::BotNFTContractClient::new(&env, &bot_nft);
        let registry = Address::generate(&env);
        // `initialize` reads the token's decimals (#410), so the token must
        // be a real, initialized contract — a bare address fails with
        // `TokenConfigFailed` before the bot_nft wiring is ever attempted.
        let token = env.register_contract(None, automint_token::AMTToken);
        let token_client = automint_token::AMTTokenClient::new(&env, &token);
        env.mock_all_auths();
        token_client.initialize(
            &admin,
            &7u32,
            &String::from_str(&env, "AutoMint Token"),
            &String::from_str(&env, "AMT"),
        );
        bot_nft_client.initialize(&admin, &registry, &token);

        env.mock_auths(&[MockAuth {
            address: &admin,
            invoke: &MockAuthInvoke {
                contract: &id,
                fn_name: "initialize",
                args: (
                    admin.clone(),
                    bot_nft.clone(),
                    registry.clone(),
                    token.clone(),
                    100_u64,
                )
                    .into_val(&env),
                sub_invokes: &[MockAuthInvoke {
                    contract: &bot_nft,
                    fn_name: "set_accrual",
                    args: (id.clone(),).into_val(&env),
                    sub_invokes: &[],
                }],
            },
        }]);
        let result = client.try_initialize(&admin, &bot_nft, &registry, &token, &100_u64);
        assert!(result.is_ok());
    }

    #[test]
    fn test_initialize_fails_when_bot_nft_wiring_fails() {
        let env = Env::default();
        let id = env.register_contract(None, AccrualContract);
        let client = AccrualContractClient::new(&env, &id);
        let admin = Address::generate(&env);
        // Left uninitialized on purpose: its `set_accrual` call will fail,
        // exercising the `BotNftCallFailed` path.
        let bot_nft = env.register_contract(None, automint_bot_nft::BotNFTContract);
        let registry = Address::generate(&env);
        // The token decimals check (#410) runs before the bot_nft wiring, so
        // a real initialized token is required to reach that path at all.
        let token = env.register_contract(None, automint_token::AMTToken);
        let token_client = automint_token::AMTTokenClient::new(&env, &token);
        env.mock_all_auths();
        token_client.initialize(
            &admin,
            &7u32,
            &String::from_str(&env, "AutoMint Token"),
            &String::from_str(&env, "AMT"),
        );

        let result = client.try_initialize(&admin, &bot_nft, &registry, &token, &100_u64);
        assert_eq!(result, Err(Ok(AccrualError::BotNftCallFailed)));
    }

    fn register(ctx: &Ctx, user: &Address) {
        ctx.env.mock_all_auths();
        automint_registry::RegistryContractClient::new(&ctx.env, &ctx.registry_id)
            .register(user, &String::from_str(&ctx.env, "authuser"));
    }

    #[test]
    fn test_start_accrual_fails_without_user_auth() {
        let ctx = setup();
        let user = Address::generate(&ctx.env);
        register(&ctx, &user);
        mint_basic(&ctx, &user);

        ctx.env.mock_auths(&[]);
        let result = ctx.client.try_start_accrual(&user);
        assert!(result.is_err());
    }

    #[test]
    fn test_start_accrual_succeeds_with_user_auth() {
        let ctx = setup();
        let user = Address::generate(&ctx.env);
        register(&ctx, &user);
        mint_basic(&ctx, &user);

        ctx.env.mock_auths(&[MockAuth {
            address: &user,
            invoke: &MockAuthInvoke {
                contract: &ctx.id,
                fn_name: "start_accrual",
                args: (user.clone(),).into_val(&ctx.env),
                sub_invokes: &[],
            },
        }]);
        let result = ctx.client.try_start_accrual(&user);
        assert!(result.is_ok());
    }

    #[test]
    fn test_claim_fails_without_user_auth() {
        let ctx = setup();
        let user = Address::generate(&ctx.env);
        register(&ctx, &user);
        mint_basic(&ctx, &user);
        ctx.env.mock_all_auths();
        ctx.client.start_accrual(&user);

        ctx.env.mock_auths(&[]);
        let result = ctx.client.try_claim(&user, &ctx.token_id, &ctx.registry_id);
        assert!(result.is_err());
    }

    #[test]
    fn test_claim_succeeds_with_user_auth() {
        let ctx = setup();
        let user = Address::generate(&ctx.env);
        ctx.env.mock_all_auths();
        let registry = automint_registry::RegistryContractClient::new(&ctx.env, &ctx.registry_id);
        registry.register(&user, &String::from_str(&ctx.env, "claim-auth"));
        mint_basic(&ctx, &user);
        ctx.client.start_accrual(&user);

        ctx.env.mock_auths(&[MockAuth {
            address: &user,
            invoke: &MockAuthInvoke {
                contract: &ctx.id,
                fn_name: "claim",
                args: (user.clone(), ctx.token_id.clone(), ctx.registry_id.clone())
                    .into_val(&ctx.env),
                sub_invokes: &[],
            },
        }]);
        let result = ctx.client.try_claim(&user, &ctx.token_id, &ctx.registry_id);
        assert!(result.is_ok());
    }
}

// ── Issue #414: permissionless batch settlement ──────────────────────────
#[cfg(test)]
mod settle_tests {
    use super::*;
    use automint_bot_nft::BotNFTContractClient;
    use automint_registry::RegistryContractClient;
    use automint_testutils::{deploy_all, register_user, Deployment};
    use automint_token::AMTTokenClient;
    use soroban_sdk::testutils::{Address as _, Events, Ledger};
    use soroban_sdk::{Env, Symbol, TryFromVal};

    const HOUR: u64 = 3600;
    /// One whole AMT in base units: the shared deployment's token has 7 decimals.
    const AMT: i128 = 10_000_000;

    fn advance(env: &Env, seconds: u64) {
        env.ledger().with_mut(|l| {
            l.timestamp += seconds;
            l.sequence_number += 1;
        });
    }

    /// Registers `name`, mints one Basic bot (rate 1 point/hour) and starts
    /// accrual. Every user in this module accrues at the same rate.
    fn accruing_user(d: &Deployment, name: &str) -> Address {
        let user = Address::generate(&d.env);
        register_user(&d.env, &d.registry_id, &user, name);
        BotNFTContractClient::new(&d.env, &d.bot_nft_id).mint_basic(&user);
        AccrualContractClient::new(&d.env, &d.accrual_id).start_accrual(&user);
        user
    }

    fn points_of(d: &Deployment, user: &Address) -> u64 {
        RegistryContractClient::new(&d.env, &d.registry_id)
            .get_user(user)
            .total_points
    }

    #[test]
    fn settle_credits_the_registry_like_claim_but_mints_nothing() {
        let d = deploy_all(Env::default());
        let accrual = AccrualContractClient::new(&d.env, &d.accrual_id);
        let token = AMTTokenClient::new(&d.env, &d.token_id);
        let settled_user = accruing_user(&d, "settled");
        let claiming_user = accruing_user(&d, "claiming");
        // 150 points each: one AMT (100 points) plus 50 carried.
        advance(&d.env, 150 * HOUR);

        let count = accrual.settle(&Vec::from_array(&d.env, [settled_user.clone()]));
        let claimed = accrual.claim(&claiming_user, &d.token_id, &d.registry_id);

        assert_eq!(count, 1);
        assert_eq!(claimed, 150);
        // Same registry credit for both users.
        assert_eq!(points_of(&d, &settled_user), 150);
        assert_eq!(points_of(&d, &claiming_user), 150);
        // Only the claimer minted (one AMT = 10^7 base units, #410).
        assert_eq!(token.balance(&settled_user), 0);
        assert_eq!(token.balance(&claiming_user), AMT);
        // The settled user carries the full amount; the clock moved for both.
        let s = accrual.get_accrual_state(&settled_user).unwrap();
        let c = accrual.get_accrual_state(&claiming_user).unwrap();
        assert_eq!(s.carry_points, 150);
        assert_eq!(c.carry_points, 50);
        assert_eq!(s.lifetime_points, 150);
        assert_eq!(c.lifetime_points, 150);
        assert_eq!(s.last_claim_ts, d.env.ledger().timestamp());
        assert_eq!(s.last_claim_ts, c.last_claim_ts);
        assert_eq!(accrual.pending_points(&settled_user), 0);
    }

    #[test]
    fn a_settled_users_next_claim_mints_the_correct_amount() {
        let d = deploy_all(Env::default());
        let accrual = AccrualContractClient::new(&d.env, &d.accrual_id);
        let token = AMTTokenClient::new(&d.env, &d.token_id);
        let user = accruing_user(&d, "settled");
        advance(&d.env, 150 * HOUR);
        accrual.settle(&Vec::from_array(&d.env, [user.clone()]));
        // Another 70 points accrue after settlement: 150 carried + 70 = 220
        // -> 2 AMT minted, 20 carried, registry credited only for the new 70.
        advance(&d.env, 70 * HOUR);

        let claimed = accrual.claim(&user, &d.token_id, &d.registry_id);

        assert_eq!(claimed, 70);
        assert_eq!(token.balance(&user), 2 * AMT);
        assert_eq!(points_of(&d, &user), 220);
        let state = accrual.get_accrual_state(&user).unwrap();
        assert_eq!(state.carry_points, 20);
        assert_eq!(state.lifetime_points, 220);
        // Settling first changed nothing about the outcome: an unsettled twin
        // claiming 220 hours in one go ends up identical.
        let twin = accruing_user(&d, "twin");
        advance(&d.env, 220 * HOUR);
        accrual.claim(&twin, &d.token_id, &d.registry_id);
        assert_eq!(token.balance(&twin), 2 * AMT);
        assert_eq!(points_of(&d, &twin), 220);
        assert_eq!(accrual.get_accrual_state(&twin).unwrap().carry_points, 20);
    }

    #[test]
    fn settle_carries_the_sub_hour_remainder_like_claim() {
        let d = deploy_all(Env::default());
        let accrual = AccrualContractClient::new(&d.env, &d.accrual_id);
        let user = accruing_user(&d, "fractional");
        // 2.5 hours at 1 point/hour: 2 points now, 1800 seconds carried.
        advance(&d.env, 2 * HOUR + 1800);
        assert_eq!(accrual.settle(&Vec::from_array(&d.env, [user.clone()])), 1);
        assert_eq!(points_of(&d, &user), 2);
        // Another 1800 seconds completes the third point.
        advance(&d.env, 1800);
        assert_eq!(accrual.settle(&Vec::from_array(&d.env, [user.clone()])), 1);
        assert_eq!(points_of(&d, &user), 3);
    }

    #[test]
    fn settle_needs_no_signature_from_the_users() {
        let d = deploy_all(Env::default());
        let accrual = AccrualContractClient::new(&d.env, &d.accrual_id);
        let a = accruing_user(&d, "keeper_a");
        let b = accruing_user(&d, "keeper_b");
        advance(&d.env, 10 * HOUR);
        // No authorization of any kind is mocked for this call.
        d.env.mock_auths(&[]);

        let count = accrual.settle(&Vec::from_array(&d.env, [a.clone(), b.clone()]));

        assert_eq!(count, 2);
        assert_eq!(points_of(&d, &a), 10);
        assert_eq!(points_of(&d, &b), 10);
    }

    #[test]
    fn settle_enforces_the_batch_cap() {
        let d = deploy_all(Env::default());
        let accrual = AccrualContractClient::new(&d.env, &d.accrual_id);
        let mut too_many: Vec<Address> = Vec::new(&d.env);
        for _ in 0..(MAX_SETTLE_USERS + 1) {
            too_many.push_back(Address::generate(&d.env));
        }
        assert_eq!(
            accrual.try_settle(&too_many),
            Err(Ok(AccrualError::TooManyUsers))
        );
        let mut at_cap: Vec<Address> = Vec::new(&d.env);
        for _ in 0..MAX_SETTLE_USERS {
            at_cap.push_back(Address::generate(&d.env));
        }
        // Unknown addresses are skipped, so the call succeeds with zero settled.
        assert_eq!(accrual.settle(&at_cap), 0);
    }

    #[test]
    fn settle_skips_users_without_accrual_and_reports_the_count() {
        let d = deploy_all(Env::default());
        let accrual = AccrualContractClient::new(&d.env, &d.accrual_id);
        let known = accruing_user(&d, "known");
        let unknown = Address::generate(&d.env);
        advance(&d.env, 5 * HOUR);
        let count = accrual.settle(&Vec::from_array(&d.env, [unknown.clone(), known.clone()]));
        assert_eq!(count, 1);
        assert_eq!(points_of(&d, &known), 5);
        assert!(accrual.get_accrual_state(&unknown).is_none());
    }

    #[test]
    fn settle_skips_frozen_users() {
        let d = deploy_all(Env::default());
        let accrual = AccrualContractClient::new(&d.env, &d.accrual_id);
        let user = accruing_user(&d, "frozen");
        advance(&d.env, 4 * HOUR);
        // Freezing banks the 4 hours already earned (#1447)...
        accrual.freeze(&user);
        let before = accrual.get_accrual_state(&user).unwrap();
        // ...and time spent frozen earns nothing, so nothing changes while frozen.
        advance(&d.env, 6 * HOUR);
        assert_eq!(accrual.settle(&Vec::from_array(&d.env, [user.clone()])), 0);
        assert_eq!(accrual.get_accrual_state(&user).unwrap(), before);
        assert_eq!(points_of(&d, &user), 0);
        accrual.unfreeze(&user);
        assert_eq!(accrual.settle(&Vec::from_array(&d.env, [user.clone()])), 1);
        // Only the 4 pre-freeze hours are paid, not the 6 frozen ones.
        assert_eq!(points_of(&d, &user), 4);
    }

    // #1447: the frozen period is never paid out at the old rate after unfreeze.
    #[test]
    fn frozen_time_is_not_paid_after_unfreeze() {
        let d = deploy_all(Env::default());
        let accrual = AccrualContractClient::new(&d.env, &d.accrual_id);
        let user = accruing_user(&d, "nofrozenpay");
        accrual.freeze(&user);
        advance(&d.env, 10 * HOUR);
        accrual.unfreeze(&user);
        assert_eq!(
            accrual.get_accrual_state(&user).unwrap().last_claim_ts,
            d.env.ledger().timestamp()
        );
        // Earning resumes from the unfreeze moment.
        advance(&d.env, 2 * HOUR);
        accrual.settle(&Vec::from_array(&d.env, [user.clone()]));
        assert_eq!(points_of(&d, &user), 2);
    }

    #[test]
    fn settling_twice_in_the_same_second_credits_nothing_the_second_time() {
        let d = deploy_all(Env::default());
        let accrual = AccrualContractClient::new(&d.env, &d.accrual_id);
        let user = accruing_user(&d, "twice");
        advance(&d.env, 3 * HOUR);
        assert_eq!(accrual.settle(&Vec::from_array(&d.env, [user.clone()])), 1);
        let after_first = accrual.get_accrual_state(&user).unwrap();
        assert_eq!(accrual.settle(&Vec::from_array(&d.env, [user.clone()])), 0);
        assert_eq!(accrual.get_accrual_state(&user).unwrap(), after_first);
        assert_eq!(points_of(&d, &user), 3);
    }

    #[test]
    fn settle_leaves_a_user_untouched_when_the_registry_rejects_the_credit() {
        let d = deploy_all(Env::default());
        let accrual = AccrualContractClient::new(&d.env, &d.accrual_id);
        let registry = RegistryContractClient::new(&d.env, &d.registry_id);
        let user = accruing_user(&d, "rejected");
        advance(&d.env, 8 * HOUR);
        let before = accrual.get_accrual_state(&user).unwrap();
        // Point another address as the registry's accrual writer, then stop
        // mocking signatures: the registry now demands that address's auth
        // for `add_points`, which this contract cannot provide, so the credit
        // is refused. `settle` itself needs no signature, so it still runs.
        registry.set_writers(&Address::generate(&d.env), &d.bot_nft_id);
        d.env.mock_auths(&[]);

        let count = accrual.settle(&Vec::from_array(&d.env, [user.clone()]));

        assert_eq!(count, 0);
        assert_eq!(accrual.get_accrual_state(&user).unwrap(), before);
        assert_eq!(points_of(&d, &user), 0);
        let events = d.env.events().all();
        let (_, topics, _) = events.last().unwrap();
        let topic: Symbol = Symbol::try_from_val(&d.env, &topics.get(0).unwrap()).unwrap();
        assert_eq!(topic, symbol_short!("fail_reg"));
        // The points are still pending for a later settle or claim.
        assert_eq!(accrual.pending_points(&user), 8);
    }

    #[test]
    fn settle_emits_one_event_per_settled_user() {
        let d = deploy_all(Env::default());
        let accrual = AccrualContractClient::new(&d.env, &d.accrual_id);
        let user = accruing_user(&d, "evented");
        advance(&d.env, 2 * HOUR);
        accrual.settle(&Vec::from_array(&d.env, [user.clone()]));
        let events = d.env.events().all();
        let (_, topics, data) = events.last().unwrap();
        let topic: Symbol = Symbol::try_from_val(&d.env, &topics.get(0).unwrap()).unwrap();
        assert_eq!(topic, symbol_short!("settle"));
        let (pending, carry, lifetime): (u64, u64, u64) =
            <(u64, u64, u64)>::try_from_val(&d.env, &data).unwrap();
        assert_eq!((pending, carry, lifetime), (2, 2, 2));
    }

    #[test]
    fn sub_point_accrual_survives_repeated_rate_syncs() {
        let d = deploy_all(Env::default());
        let accrual = AccrualContractClient::new(&d.env, &d.accrual_id);
        let user = accruing_user(&d, "syncfraction");
        // Each half-hour is under one point; the first two together make one.
        advance(&d.env, HOUR / 2);
        assert_eq!(accrual.sync_rate(&user), 0);
        advance(&d.env, HOUR / 2);
        assert_eq!(accrual.sync_rate(&user), 1);
        // Two more half-hours complete the next point, with no points lost.
        advance(&d.env, HOUR / 2);
        assert_eq!(accrual.sync_rate(&user), 0);
        advance(&d.env, HOUR / 2);
        assert_eq!(accrual.sync_rate(&user), 1);
        let state = accrual.get_accrual_state(&user).unwrap();
        assert_eq!(state.carry_points, 2);
        assert_eq!(state.lifetime_points, 2);
    }

    #[test]
    fn stop_keeps_carry_and_pending_rewards_claimable() {
        let d = deploy_all(Env::default());
        let accrual = AccrualContractClient::new(&d.env, &d.accrual_id);
        let user = accruing_user(&d, "stopcarry");
        // 80 points is under the 100-point mint threshold, so it all stays as carry.
        advance(&d.env, 80 * HOUR);
        accrual.stop_accrual(&user, &d.registry_id);
        assert_eq!(points_of(&d, &user), 80);
        let stopped = accrual.get_accrual_state(&user).unwrap();
        assert_eq!(stopped.carry_points, 80);
        assert_eq!(stopped.rate, 0);

        // Resuming keeps the carry; 20 more points completes the next AMT.
        accrual.start_accrual(&user);
        advance(&d.env, 20 * HOUR);
        assert_eq!(accrual.claim(&user, &d.token_id, &d.registry_id), 20);
        assert_eq!(accrual.get_accrual_state(&user).unwrap().carry_points, 0);
        assert_eq!(points_of(&d, &user), 100);
    }

    /// #905: the claim reentrancy guard lives in shared temporary storage, so
    /// it must be cleared on exit or every later claim (any user) returns 0.
    #[test]
    fn claim_guard_is_cleared_between_consecutive_claims() {
        let d = deploy_all(Env::default());
        let accrual = AccrualContractClient::new(&d.env, &d.accrual_id);
        let alice = accruing_user(&d, "alice");
        let bob = accruing_user(&d, "bob");

        advance(&d.env, 10 * HOUR);
        assert_eq!(accrual.claim(&alice, &d.token_id, &d.registry_id), 10);
        assert_eq!(accrual.claim(&bob, &d.token_id, &d.registry_id), 10);
        assert!(!d.env.as_contract(&d.accrual_id, || d
            .env
            .storage()
            .temporary()
            .has(&DataKey::ReentrancyGuard)));

        advance(&d.env, 5 * HOUR);
        assert_eq!(accrual.claim(&alice, &d.token_id, &d.registry_id), 5);
        assert_eq!(accrual.claim(&bob, &d.token_id, &d.registry_id), 5);
    }

    // #1565: admin can freeze and unfreeze several users in one call.
    #[test]
    fn freeze_batch_and_unfreeze_batch_toggle_every_user() {
        let d = deploy_all(Env::default());
        let accrual = AccrualContractClient::new(&d.env, &d.accrual_id);
        let a = accruing_user(&d, "batch_a");
        let b = accruing_user(&d, "batch_b");
        let users = Vec::from_array(&d.env, [a.clone(), b.clone()]);

        let before = d.env.events().all().len();
        accrual.freeze_batch(&users);
        assert_eq!(d.env.events().all().len(), before + 2);
        assert!(accrual.is_user_frozen(&a));
        assert!(accrual.is_user_frozen(&b));
        assert_eq!(accrual.try_sync_rate(&a), Err(Ok(AccrualError::Frozen)));

        accrual.unfreeze_batch(&users);
        assert!(!accrual.is_user_frozen(&a));
        assert!(!accrual.is_user_frozen(&b));
        accrual.sync_rate(&a);
    }

    // #1565: the batch size is capped and an oversized batch changes nothing.
    #[test]
    fn freeze_batch_rejects_more_than_cap() {
        let d = deploy_all(Env::default());
        let accrual = AccrualContractClient::new(&d.env, &d.accrual_id);
        let mut users = Vec::new(&d.env);
        for _ in 0..=MAX_FREEZE_BATCH {
            users.push_back(Address::generate(&d.env));
        }
        assert_eq!(
            accrual.try_freeze_batch(&users),
            Err(Ok(AccrualError::BatchTooLarge))
        );
        assert!(!accrual.is_user_frozen(&users.get(0).unwrap()));
        assert_eq!(
            accrual.try_unfreeze_batch(&users),
            Err(Ok(AccrualError::BatchTooLarge))
        );
    }

    // #1568: a freeze does not free the username; the name only becomes
    // available once the frozen user unregisters, and the newcomer who takes
    // it does not inherit the freeze, which stays on the original address.
    #[test]
    fn username_freed_by_frozen_user_can_be_reregistered_without_freeze() {
        let d = deploy_all(Env::default());
        let accrual = AccrualContractClient::new(&d.env, &d.accrual_id);
        let registry = RegistryContractClient::new(&d.env, &d.registry_id);
        let old = Address::generate(&d.env);
        register_user(&d.env, &d.registry_id, &old, "frozen_name");
        accrual.freeze(&old);

        let newcomer = Address::generate(&d.env);
        assert!(registry
            .try_register(
                &newcomer,
                &soroban_sdk::String::from_str(&d.env, "frozen_name")
            )
            .is_err());

        registry.unregister(&old);
        register_user(&d.env, &d.registry_id, &newcomer, "frozen_name");
        assert_eq!(registry.get_user(&newcomer).address, newcomer);
        assert!(!accrual.is_user_frozen(&newcomer));
        assert!(accrual.is_user_frozen(&old));
    }

    // #1568: a frozen user who unregisters and registers again stays frozen.
    #[test]
    fn frozen_user_reregistering_stays_frozen() {
        let d = deploy_all(Env::default());
        let accrual = AccrualContractClient::new(&d.env, &d.accrual_id);
        let registry = RegistryContractClient::new(&d.env, &d.registry_id);
        let user = Address::generate(&d.env);
        register_user(&d.env, &d.registry_id, &user, "comeback");
        accrual.freeze(&user);
        registry.unregister(&user);

        register_user(&d.env, &d.registry_id, &user, "comeback");
        assert!(accrual.is_user_frozen(&user));
        assert_eq!(accrual.try_sync_rate(&user), Err(Ok(AccrualError::Frozen)));
    }
    #[test]
    fn global_pause_blocks_claims_but_keeps_read_views_available() {
        let d = deploy_all(Env::default());
        let accrual = AccrualContractClient::new(&d.env, &d.accrual_id);
        let user = accruing_user(&d, "pause_read");
        advance(&d.env, 3 * HOUR);
        accrual.pause_accrual();
        assert!(accrual.accrual_paused());
        assert_eq!(accrual.try_claim(&user, &d.token_id, &d.registry_id), Err(Ok(AccrualError::Paused)));
        assert_eq!(accrual.pending_points(&user), 3);
        assert!(accrual.get_accrual_state(&user).is_some());
        accrual.unpause_accrual();
        assert_eq!(accrual.claim(&user, &d.token_id, &d.registry_id), 3);
    }

    #[test]
    fn max_accrual_window_caps_dormant_user_rewards() {
        let d = deploy_all(Env::default());
        let accrual = AccrualContractClient::new(&d.env, &d.accrual_id);
        let user = accruing_user(&d, "window_cap");
        accrual.set_max_accrual_window(&(2 * HOUR));
        advance(&d.env, 10 * HOUR);
        assert_eq!(accrual.max_accrual_window(), 2 * HOUR);
        assert_eq!(accrual.pending_points(&user), 2);
        assert_eq!(accrual.claim(&user, &d.token_id, &d.registry_id), 2);
    }

    #[test]
    fn maximum_ledger_gap_returns_arithmetic_overflow_instead_of_wrapping() {
        let d = deploy_all(Env::default());
        let accrual = AccrualContractClient::new(&d.env, &d.accrual_id);
        let user = accruing_user(&d, "max_gap");
        d.env.as_contract(&d.accrual_id, || {
            let key = DataKey::UserAccrual(user.clone());
            let mut state: UserAccrual = d.env.storage().persistent().get(&key).unwrap();
            state.rate = u64::MAX;
            d.env.storage().persistent().set(&key, &state);
        });
        d.env.ledger().with_mut(|ledger| {
            ledger.sequence_number = u32::MAX;
            ledger.timestamp = u64::MAX;
        });
        assert_eq!(
            accrual.try_claim(&user, &d.token_id, &d.registry_id),
            Err(Ok(AccrualError::ArithmeticOverflow))
        );
    }

}

/// Account-wide pending rewards (#1580), accrual across tier changes (#1581)
/// and across bot transfers mid-period (#1582), exercised against a full
/// deployment where bot_nft syncs accrual on every mint and transfer.
#[cfg(test)]
mod reward_tests {
    use super::*;
    use automint_bot_nft::{BotNFTContractClient, BotTier};
    use automint_registry::RegistryContractClient;
    use automint_testutils::{deploy_all, register_user, Deployment, DEFAULT_POINTS_PER_AMT};
    use automint_token::AMTTokenClient;
    use soroban_sdk::testutils::{Address as _, Ledger};
    use soroban_sdk::Env;

    const HOUR: u64 = 3600;
    /// One whole AMT in base units: the shared deployment's token has 7 decimals.
    const AMT: i128 = 10_000_000;
    /// bot_nft's `set_tier_rate` timelock.
    const TIMELOCK: u64 = 48 * HOUR;

    fn advance(env: &Env, seconds: u64) {
        env.ledger().with_mut(|l| {
            l.timestamp += seconds;
            l.sequence_number += 1;
        });
    }

    fn accrual<'a>(d: &Deployment<'a>) -> AccrualContractClient<'a> {
        AccrualContractClient::new(&d.env, &d.accrual_id)
    }

    fn bots<'a>(d: &Deployment<'a>) -> BotNFTContractClient<'a> {
        BotNFTContractClient::new(&d.env, &d.bot_nft_id)
    }

    fn registered(d: &Deployment, name: &str) -> Address {
        let user = Address::generate(&d.env);
        register_user(&d.env, &d.registry_id, &user, name);
        user
    }

    /// Registers `name`, mints one Basic bot and starts accrual.
    fn accruing_user(d: &Deployment, name: &str) -> Address {
        let user = registered(d, name);
        bots(d).mint_basic(&user);
        accrual(d).start_accrual(&user);
        user
    }

    /// Effective rate (tier base plus rarity bonus) of one bot.
    fn bot_rate(d: &Deployment, bot_id: u64) -> u64 {
        bots(d).get_bot(&bot_id).accrual_rate
    }

    fn lifetime(d: &Deployment, user: &Address) -> u64 {
        accrual(d).get_accrual_state(user).unwrap().lifetime_points
    }

    fn registry_points(d: &Deployment, user: &Address) -> u64 {
        RegistryContractClient::new(&d.env, &d.registry_id)
            .get_user(user)
            .total_points
    }

    fn amt_for(points: u64) -> i128 {
        (points / DEFAULT_POINTS_PER_AMT) as i128 * AMT
    }

    /// Claims for `user` and returns the AMT base units minted.
    fn claim_minted(d: &Deployment, user: &Address) -> i128 {
        let token = AMTTokenClient::new(&d.env, &d.token_id);
        let before = token.balance(user);
        accrual(d).claim(user, &d.token_id, &d.registry_id);
        token.balance(user) - before
    }

    // ── #1580: pending_rewards for a whole account ────────────────────────

    #[test]
    fn pending_rewards_is_zero_for_an_account_that_never_started() {
        let d = deploy_all(Env::default());
        let user = registered(&d, "idle");
        assert_eq!(accrual(&d).pending_rewards(&user), 0);
    }

    #[test]
    fn pending_rewards_sums_every_owned_bot() {
        let d = deploy_all(Env::default());
        let user = registered(&d, "fleet");
        let b1 = bots(&d).mint_basic(&user);
        let b2 = bots(&d).admin_mint(&user, &BotTier::Silver);
        let b3 = bots(&d).admin_mint(&user, &BotTier::Gold);
        accrual(&d).start_accrual(&user);
        let rate = bot_rate(&d, b1) + bot_rate(&d, b2) + bot_rate(&d, b3);
        assert_eq!(bots(&d).get_user_total_rate(&user), rate);

        advance(&d.env, 10 * HOUR);

        let expected = amt_for(10 * rate);
        assert!(expected > 0);
        assert_eq!(accrual(&d).pending_rewards(&user), expected);
    }

    #[test]
    fn pending_rewards_counts_only_whole_tokens() {
        let d = deploy_all(Env::default());
        let user = accruing_user(&d, "partial");
        let rate = bots(&d).get_user_total_rate(&user);
        // Just short of one token's worth of points.
        let hours = (DEFAULT_POINTS_PER_AMT - 1) / rate;
        advance(&d.env, hours * HOUR);
        assert_eq!(accrual(&d).pending_rewards(&user), 0);
    }

    #[test]
    fn pending_rewards_matches_what_claim_mints_and_resets_after_it() {
        let d = deploy_all(Env::default());
        let user = registered(&d, "claimer");
        bots(&d).mint_basic(&user);
        bots(&d).admin_mint(&user, &BotTier::Bronze);
        accrual(&d).start_accrual(&user);

        advance(&d.env, 37 * HOUR + 1234);
        // Settling banks points into carry; the read must still count them.
        accrual(&d).settle(&Vec::from_array(&d.env, [user.clone()]));
        advance(&d.env, 5 * HOUR);

        let pending = accrual(&d).pending_rewards(&user);
        assert!(pending > 0);
        assert_eq!(claim_minted(&d, &user), pending);
        assert_eq!(accrual(&d).pending_rewards(&user), 0);
    }

    #[test]
    fn pending_rewards_is_read_only() {
        let d = deploy_all(Env::default());
        let user = accruing_user(&d, "reader");
        advance(&d.env, 300 * HOUR);
        let before = accrual(&d).get_accrual_state(&user);
        let first = accrual(&d).pending_rewards(&user);
        assert_eq!(accrual(&d).pending_rewards(&user), first);
        assert_eq!(accrual(&d).get_accrual_state(&user), before);
    }

    // ── #1581: accrual across tier upgrades ───────────────────────────────

    #[test]
    fn upgrading_to_a_higher_tier_pays_each_period_at_its_own_rate() {
        let d = deploy_all(Env::default());
        let user = accruing_user(&d, "upgrader");
        let basic_rate = bots(&d).get_user_total_rate(&user);

        advance(&d.env, 10 * HOUR);
        // The mint syncs accrual: the first 10h are banked at the Basic rate.
        let gold = bots(&d).admin_mint(&user, &BotTier::Gold);
        let upgraded_rate = basic_rate + bot_rate(&d, gold);
        assert_eq!(
            accrual(&d).get_accrual_state(&user).unwrap().rate,
            upgraded_rate
        );
        assert_eq!(lifetime(&d, &user), 10 * basic_rate);

        advance(&d.env, 10 * HOUR);
        let expected = 10 * basic_rate + 10 * upgraded_rate;
        assert_eq!(amt_for(expected), accrual(&d).pending_rewards(&user));
        assert_eq!(claim_minted(&d, &user), amt_for(expected));
        assert_eq!(lifetime(&d, &user), expected);
        assert_eq!(registry_points(&d, &user), expected);
    }

    #[test]
    fn upgrade_mid_hour_keeps_the_sub_point_remainder() {
        let d = deploy_all(Env::default());
        let user = accruing_user(&d, "midhour");
        let basic_rate = bots(&d).get_user_total_rate(&user);

        // Half an hour at the Basic rate: no whole point yet, but not lost.
        advance(&d.env, HOUR / 2);
        let silver = bots(&d).admin_mint(&user, &BotTier::Silver);
        let upgraded_rate = basic_rate + bot_rate(&d, silver);

        advance(&d.env, 3 * HOUR + HOUR / 2);
        // Exact point-seconds across both periods, floored once.
        let expected = (basic_rate * (HOUR / 2) + upgraded_rate * (3 * HOUR + HOUR / 2)) / HOUR;
        accrual(&d).claim(&user, &d.token_id, &d.registry_id);
        assert_eq!(lifetime(&d, &user), expected);
    }

    #[test]
    fn tier_rate_change_pays_old_rate_before_and_new_rate_after() {
        let d = deploy_all(Env::default());
        let user = registered(&d, "holder");
        let bronze = bots(&d).admin_mint(&user, &BotTier::Bronze);
        accrual(&d).start_accrual(&user);
        let old_rate = bot_rate(&d, bronze);

        // Schedule a 2x Bronze rate; accrual keeps the old rate through the timelock.
        bots(&d).set_tier_rate(&BotTier::Bronze, &(BotTier::Bronze.rate() * 2));
        advance(&d.env, TIMELOCK);
        assert_eq!(accrual(&d).get_accrual_state(&user).unwrap().rate, old_rate);

        bots(&d).execute_tier_rate(&BotTier::Bronze);
        let new_rate = bot_rate(&d, bronze);
        assert!(new_rate > old_rate);
        assert_eq!(accrual(&d).get_accrual_state(&user).unwrap().rate, new_rate);
        // Everything before the change was banked at the old rate.
        assert_eq!(lifetime(&d, &user), 48 * old_rate);

        advance(&d.env, 20 * HOUR);
        let expected = 48 * old_rate + 20 * new_rate;
        assert_eq!(accrual(&d).pending_rewards(&user), amt_for(expected));
        assert_eq!(claim_minted(&d, &user), amt_for(expected));
        assert_eq!(lifetime(&d, &user), expected);
    }

    #[test]
    fn tier_rate_cut_pays_old_rate_before_and_new_rate_after() {
        let d = deploy_all(Env::default());
        let user = registered(&d, "cut");
        let gold = bots(&d).admin_mint(&user, &BotTier::Gold);
        accrual(&d).start_accrual(&user);
        let old_rate = bot_rate(&d, gold);

        bots(&d).set_tier_rate(&BotTier::Gold, &(BotTier::Gold.rate() / 2));
        advance(&d.env, TIMELOCK);
        bots(&d).execute_tier_rate(&BotTier::Gold);
        let new_rate = bot_rate(&d, gold);
        assert!(new_rate < old_rate);

        advance(&d.env, 10 * HOUR);
        accrual(&d).claim(&user, &d.token_id, &d.registry_id);
        assert_eq!(lifetime(&d, &user), 48 * old_rate + 10 * new_rate);
    }

    // ── #1582: accrual across transfers mid-period ────────────────────────

    #[test]
    fn direct_transfer_splits_rewards_at_the_transfer_time() {
        let d = deploy_all(Env::default());
        let seller = accruing_user(&d, "seller");
        let buyer = accruing_user(&d, "buyer");
        let seller_base = bots(&d).get_user_total_rate(&seller);
        let buyer_base = bots(&d).get_user_total_rate(&buyer);
        let gold = bots(&d).admin_mint(&seller, &BotTier::Gold);
        let gold_rate = bot_rate(&d, gold);

        advance(&d.env, 10 * HOUR);
        bots(&d).transfer(&gold, &seller, &buyer);
        advance(&d.env, 10 * HOUR);

        let seller_expected = 10 * (seller_base + gold_rate) + 10 * seller_base;
        let buyer_expected = 10 * buyer_base + 10 * (buyer_base + gold_rate);
        assert_eq!(
            accrual(&d).pending_rewards(&seller),
            amt_for(seller_expected)
        );
        assert_eq!(accrual(&d).pending_rewards(&buyer), amt_for(buyer_expected));
        assert_eq!(claim_minted(&d, &seller), amt_for(seller_expected));
        assert_eq!(claim_minted(&d, &buyer), amt_for(buyer_expected));
        assert_eq!(lifetime(&d, &seller), seller_expected);
        assert_eq!(lifetime(&d, &buyer), buyer_expected);
    }

    #[test]
    fn approved_transfer_from_splits_rewards_at_the_transfer_time() {
        let d = deploy_all(Env::default());
        let seller = accruing_user(&d, "owner");
        let buyer = accruing_user(&d, "receiver");
        let operator = Address::generate(&d.env);
        let seller_base = bots(&d).get_user_total_rate(&seller);
        let buyer_base = bots(&d).get_user_total_rate(&buyer);
        let silver = bots(&d).admin_mint(&seller, &BotTier::Silver);
        let silver_rate = bot_rate(&d, silver);
        bots(&d).approve(&seller, &operator, &silver, &u32::MAX);

        advance(&d.env, 7 * HOUR);
        bots(&d).transfer_from(&operator, &seller, &buyer, &silver);
        advance(&d.env, 9 * HOUR);

        accrual(&d).claim(&seller, &d.token_id, &d.registry_id);
        accrual(&d).claim(&buyer, &d.token_id, &d.registry_id);
        assert_eq!(
            lifetime(&d, &seller),
            7 * (seller_base + silver_rate) + 9 * seller_base
        );
        assert_eq!(
            lifetime(&d, &buyer),
            7 * buyer_base + 9 * (buyer_base + silver_rate)
        );
    }

    #[test]
    fn seller_keeps_rewards_earned_before_transferring_their_only_bot() {
        let d = deploy_all(Env::default());
        let seller = registered(&d, "exiting");
        let gold = bots(&d).admin_mint(&seller, &BotTier::Gold);
        accrual(&d).start_accrual(&seller);
        let gold_rate = bot_rate(&d, gold);
        let buyer = accruing_user(&d, "newowner");

        advance(&d.env, 12 * HOUR);
        bots(&d).transfer(&gold, &seller, &buyer);
        assert_eq!(accrual(&d).get_accrual_state(&seller).unwrap().rate, 0);
        // Time after the sale earns the seller nothing.
        advance(&d.env, 100 * HOUR);

        let expected = 12 * gold_rate;
        assert_eq!(accrual(&d).pending_rewards(&seller), amt_for(expected));
        assert_eq!(claim_minted(&d, &seller), amt_for(expected));
        assert_eq!(lifetime(&d, &seller), expected);
    }

    #[test]
    fn marketplace_sale_pays_seller_until_listing_and_buyer_from_purchase() {
        let d = deploy_all(Env::default());
        let seller = accruing_user(&d, "lister");
        let buyer = accruing_user(&d, "shopper");
        let seller_base = bots(&d).get_user_total_rate(&seller);
        let buyer_base = bots(&d).get_user_total_rate(&buyer);
        let gold = bots(&d).admin_mint(&seller, &BotTier::Gold);
        let gold_rate = bot_rate(&d, gold);

        let price = 1000 * AMT;
        d.token.mint(&buyer, &price);

        // 10h owned by the seller, 5h in escrow, 10h owned by the buyer.
        advance(&d.env, 10 * HOUR);
        let listing = d
            .marketplace
            .list_bot(&seller, &gold, &price, &d.token_id, &(7 * 24 * HOUR));
        advance(&d.env, 5 * HOUR);
        d.marketplace.buy_bot(&buyer, &listing);
        assert_eq!(bots(&d).get_bot(&gold).owner, buyer);
        advance(&d.env, 10 * HOUR);

        // While escrowed the bot earns nobody anything.
        let seller_expected = 10 * (seller_base + gold_rate) + 15 * seller_base;
        let buyer_expected = 15 * buyer_base + 10 * (buyer_base + gold_rate);
        assert_eq!(
            accrual(&d).pending_rewards(&seller),
            amt_for(seller_expected)
        );
        assert_eq!(accrual(&d).pending_rewards(&buyer), amt_for(buyer_expected));

        accrual(&d).claim(&seller, &d.token_id, &d.registry_id);
        accrual(&d).claim(&buyer, &d.token_id, &d.registry_id);
        assert_eq!(lifetime(&d, &seller), seller_expected);
        assert_eq!(lifetime(&d, &buyer), buyer_expected);
        assert_eq!(registry_points(&d, &seller), seller_expected);
        assert_eq!(registry_points(&d, &buyer), buyer_expected);
    }

    #[test]
    fn cancelled_listing_returns_accrual_to_the_seller_from_cancellation() {
        let d = deploy_all(Env::default());
        let seller = accruing_user(&d, "relister");
        let seller_base = bots(&d).get_user_total_rate(&seller);
        let gold = bots(&d).admin_mint(&seller, &BotTier::Gold);
        let gold_rate = bot_rate(&d, gold);

        advance(&d.env, 4 * HOUR);
        let listing =
            d.marketplace
                .list_bot(&seller, &gold, &(1000 * AMT), &d.token_id, &(7 * 24 * HOUR));
        advance(&d.env, 6 * HOUR);
        d.marketplace.cancel_listing(&seller, &listing);
        advance(&d.env, 8 * HOUR);

        accrual(&d).claim(&seller, &d.token_id, &d.registry_id);
        assert_eq!(
            lifetime(&d, &seller),
            4 * (seller_base + gold_rate) + 6 * seller_base + 8 * (seller_base + gold_rate)
        );
    }
}
