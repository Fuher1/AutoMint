# Bot NFT Contract API Reference

The Bot NFT contract mints, tracks, and transfers bot NFTs. Each bot has a `BotTier` that determines its point-accrual rate, and the contract notifies the Registry contract when a user's bot count changes.

## Public Functions

### initialize

```rust
pub fn initialize(env: Env, admin: Address, registry: Address, payment_token: Address) -> Result<(), BotNFTError>
```

Initialize the contract with an admin address, the Registry contract address, and the payment token used for paid-tier mints. Must be called once before minting.

- `admin`: The contract administrator address.
- `registry`: Address of the deployed Registry contract used for bot-count callbacks.
- `payment_token`: Address of the SEP-41 token contract used to charge for paid tiers.

> **Note:** The older two-argument signature `initialize(admin, registry)` is no longer valid. The payment token must be supplied at initialization and is read from storage by `mint_tier` — it is not passed on each mint call.

Errors:

- `AlreadyInitialized`: The contract has already been initialized.

Example:

```rust
bot_nft_client.initialize(&admin, &registry_id, &payment_token_id);
```

---

### mint_basic

```rust
pub fn mint_basic(env: Env, owner: Address) -> Result<u64, BotNFTError>
```

Mint a free `BotTier::Basic` bot for `owner`. Requires authorization from `owner`. Increments `owner`'s bot count in the Registry contract (failures there are swallowed, not propagated).

Returns the new bot ID.

Errors:

- `NotInitialized`: The contract has not been initialized.

Example:

```rust
let bot_id = bot_nft_client.mint_basic(&owner);
```

---

### mint_tier

```rust
pub fn mint_tier(env: Env, owner: Address, tier: BotTier) -> Result<u64, BotNFTError>
```

Mint a bot at the given `BotTier`, charging `tier.price()` in the payment token that was configured during `initialize`. The token address is read from storage — it is **not** passed as a parameter. Requires authorization from `owner`.

> **Tier naming:** The parameter type is `BotTier` (`Basic`, `Bronze`, `Silver`, `Gold`, `Diamond`). This differs from the UI concept of `Tier` (`Basic`, `Advanced`, `Premium`) — do not confuse the two when constructing client calls.

- `tier`: The bot tier to mint.

> **Note:** The older signature `mint_tier(owner, tier, token)` is no longer valid. Remove any `token` argument from existing call sites.

Returns the new bot ID.

Errors:

- `NotInitialized`: The contract has not been initialized.
- The underlying token `transfer` call panics (surfaced as an error by `try_mint_tier`) if `owner` has insufficient balance.

Example:

```rust
let bot_id = bot_nft_client.mint_tier(&owner, &BotTier::Gold);
```

---

### Tier rate changes and existing accrual records

`set_tier_rate` updates the tier rate used by BotNFT immediately and emits
`rate_set`. Accrual records are stored separately, so a keeper should process
that event to refresh current holders without losing points earned at the old
rate:

1. Enumerate bot IDs for the changed tier with `get_bots_by_tier`, paging until
   the returned page is empty.
2. Read each bot with `get_bot` and collect its current owner address.
3. Call the permissionless Accrual `sync_rate(owner)` once per unique owner.

`sync_rate` settles elapsed time using the previously stored rate before it
reads the holder's new combined rate from BotNFT.

---

### transfer

```rust
pub fn transfer(env: Env, bot_id: u64, from: Address, to: Address) -> Result<(), BotNFTError>
```

Transfer ownership of `bot_id` from `from` to `to`. Requires authorization from `from`. If `from == to`, this is a no-op that returns `Ok(())`.

Errors:

- `BotNotFound`: `bot_id` does not exist.
- `NotOwner`: `from` is not the current owner of `bot_id`.

Example:

```rust
bot_nft_client.transfer(&bot_id, &from, &to);
```

---

### get_bot

```rust
pub fn get_bot(env: Env, bot_id: u64) -> Result<BotNFT, BotNFTError>
```

Fetch the `BotNFT` record for `bot_id`.

Errors:

- `BotNotFound`: `bot_id` does not exist.

Example:

```rust
let bot = bot_nft_client.get_bot(&bot_id);
```

---

### get_user_bots

```rust
pub fn get_user_bots(env: Env, user: Address) -> Vec<u64>
```

Return the list of bot IDs owned by `user`. Returns an empty vector if `user` owns no bots.

Example:

```rust
let ids = bot_nft_client.get_user_bots(&user);
```

---

### get_user_bots_detailed

```rust
pub fn get_user_bots_detailed(env: Env, user: Address) -> Vec<BotNFT>
```

Return the full `BotNFT` records for up to the first `MAX_DETAILED_BOTS` (50)
bots owned by `user`, in ownership order. One simulation replaces an N+1
fan-out of `get_user_bots` + `get_bot` for dashboards. The cap is enforced
contract-side; callers needing more paginate with `get_user_bots` +
`get_bot`.

Example:

```rust
let bots = bot_nft_client.get_user_bots_detailed(&user);
```

---

### balance_of / bots_of_owner

```rust
pub fn balance_of(env: Env, user: Address) -> u32
pub fn bots_of_owner(env: Env, user: Address, start: u32, limit: u32) -> Result<Vec<u64>, BotNFTError>
```

Bounded enumeration of an owner's bots (#1590). `balance_of` is how many bots `user` owns. `bots_of_owner` returns up to `limit` ids from position `start` (0-based) of the owner's list, in ownership order; a `start` at or past the end returns an empty page. `limit` above `MAX_OWNER_PAGE_LIMIT` (50) fails with `RangeLimitExceeded`, so one call costs the same however many bots the owner holds.

```rust
let mut start = 0;
loop {
    let page = bot_nft_client.bots_of_owner(&user, &start, &50);
    // ...
    if page.len() < 50 { break; }
    start += 50;
}
```

---

### get_user_total_rate

```rust
pub fn get_user_total_rate(env: Env, user: Address) -> u64
```

Sum the `accrual_rate` of every bot owned by `user`. Used by the Accrual contract to compute pending points.

Example:

```rust
let rate = bot_nft_client.get_user_total_rate(&user);
```

---

### Tier supply caps

```rust
pub fn tier_supply(env: Env, tier: BotTier) -> u64
pub fn tier_max_supply(env: Env, tier: BotTier) -> u64
pub fn tier_remaining(env: Env, tier: BotTier) -> u64
pub fn tier_cap(env: Env, tier: BotTier) -> u64
pub fn set_tier_cap(env: Env, tier: BotTier, cap: u64) -> Result<(), BotNFTError>
```

Every paid tier (Bronze, Silver, Gold, Diamond) has a hard maximum live supply of `MAX_TIER_SUPPLY` (50), enforced on every mint path and on `upgrade_bot` (`SupplyCapExceeded`). Basic has no hard maximum, so the free onboarding mint is never blocked. The admin can set a lower cap per tier with `set_tier_cap` (`TierSoldOut` once reached); `0` removes it, and a value above the hard maximum fails with `CapAboveMaxSupply` (#1592).

- `tier_max_supply`: the cap that applies, the lower of the hard maximum and the admin cap. `u64::MAX` means uncapped (Basic with no admin cap).
- `tier_remaining`: `tier_max_supply - tier_supply`, or `u64::MAX` when uncapped. It now counts the hard maximum even when no admin cap is set.
- `tier_cap`: the raw admin cap, `0` when unset.

Burning a bot, or upgrading it out of a tier, frees its slot.

---

### get_tier_info

```rust
pub fn get_tier_info(env: Env, tier: BotTier) -> (String, u64, i128)
```

Return `(name, accrual_rate, price)` for a given `BotTier`.

Example:

```rust
let (name, rate, price) = bot_nft_client.get_tier_info(&BotTier::Gold);
```

---

### admin

```rust
pub fn admin(env: Env) -> Result<Address, BotNFTError>
```

Return the current admin address.

Errors:

- `NotInitialized`: The contract has not been initialized.

Example:

```rust
let admin = bot_nft_client.admin();
```

---

### burn

```rust
pub fn burn(env: Env, bot_id: u64, owner: Address) -> Result<(), BotNFTError>
```

Burn an existing bot NFT. Requires authorization from `owner`. Removes the bot from storage, decrements tier and total supply (freeing the slot for a new mint), updates the owner's bot list and tier index, decrements the registry count, and emits a `burn` event.

Pending accrual is settled first (#1589): accrual's `sync_rate_from_bot_nft` credits everything earned at the owner's old rate, this bot included, up to the burn, then switches to the new rate. Unlike the best-effort sync on mint and transfer, a failed settlement reverts the whole burn, so a bot is never destroyed while it still counts toward the owner's rate.

Errors:

- `BotNotFound`: `bot_id` does not exist.
- `NotOwner`: `owner` does not match the current owner of `bot_id`.
- `AccrualSyncFailed`: accrual is wired but could not settle the owner (for example, the owner is frozen).

Example:

```rust
bot_nft_client.burn(&bot_id, &owner);
```

---

### upgrade_bot

```rust
pub fn upgrade_bot(env: Env, bot_id: u64, owner: Address) -> Result<BotTier, BotNFTError>
```

Upgrade a bot to the next tier (Basic → Bronze → Silver → Gold → Diamond) for the difference between the two tiers' prices, paid in the payment token (AMT) to this contract, instead of buying a new bot (#1591). The bot keeps its id, owner, minter, mint time, nickname and rolled traits; only the tier, and with it the base accrual rate, changes. The new tier's supply cap is checked before any payment, the old tier's slot is released, the tier index is updated, and the owner's accrual is settled at the old rate before the new one applies. Emits `upgrade` with `(bot_id, old_tier, new_tier, cost)`. Returns the new tier.

Requires authorization from `owner`. A bot escrowed in a marketplace listing is owned by the marketplace and cannot be upgraded.

| From | To | Cost (AMT) |
| --- | --- | --- |
| Basic | Bronze | 500 |
| Bronze | Silver | 1,500 |
| Silver | Gold | 5,500 |
| Gold | Diamond | 17,500 |

Errors: `NotInitialized`, `BotNotFound`, `NotOwner`, `MaxTierReached` (already Diamond), `SupplyCapExceeded` / `TierSoldOut` (next tier full), `AccrualSyncFailed`, or a token transfer failure when `owner` cannot cover the cost.

---

### bump_bot

```rust
pub fn bump_bot(env: Env, bot_id: u64) -> Result<(), BotNFTError>
```

Permissionlessly refresh the persistent storage TTL of `bot_id` and contract instance. Extends the TTL by `LEDGER_BUMP` (3,110,400 ledgers, ~180 days) when remaining TTL drops below `LEDGER_THRESHOLD` (103,680 ledgers, ~6 days).

Errors:

- `BotNotFound`: `bot_id` does not exist.

Example:

```rust
bot_nft_client.bump_bot(&bot_id);
```

---

### bump_user_bots

```rust
pub fn bump_user_bots(env: Env, user: Address) -> Result<(), BotNFTError>
```

Permissionlessly refresh the persistent storage TTL of `user`'s bot list, every bot owned by `user`, and the contract instance.

Errors:

- `NotFound`: `user` has no bot records.

Example:

```rust
bot_nft_client.bump_user_bots(&user);
```

---

### get_bots_by_tier

```rust
pub fn get_bots_by_tier(env: Env, tier: BotTier, page: u32) -> Vec<u64>
```

Return a page of bot IDs for the specified `tier`. Results are paged in buckets of `TIER_PAGE_SIZE` (10), 0-indexed. The index is updated on mint and burn, and is unaffected by transfers.

Example:

```rust
let page_zero = bot_nft_client.get_bots_by_tier(&BotTier::Diamond, &0);
```

---

## Storage TTL and Retention Window

The contract uses Soroban persistent storage with an active archival prevention policy:

- **`LEDGER_THRESHOLD`**: `103680` ledgers (~6 days at 5s/ledger)
- **`LEDGER_BUMP`**: `3110400` ledgers (~180 days at 5s/ledger, network maximum)

Every write path (`initialize`, `mint_basic`, `mint_tier`, `admin_mint`, `transfer`, `burn`) extends the TTL of all modified storage entries (`Bot(id)`, `UserBots(user)`, `TierSupply(tier)`, `TierIndex(tier)`) as well as the contract instance. In addition, `bump_bot` and `bump_user_bots` provide permissionless endpoints so callers or frontends can keep entries alive before the ~180-day window expires without transferring or burning bots.
