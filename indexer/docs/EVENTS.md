# AutoMint Event Schemas — Indexer Contract

This document is the **contract between the on-chain AutoMint contracts and the
indexer** (`indexer/`, issue #563). Every event type listed here is decoded,
persisted, and aggregated by the indexer. If a contract changes an event's
shape, this document and `indexer/src/__tests__/decode.test.ts` must change
together.

The indexer listens to events from the **five deployed contracts**:

| Contract    | Contract ID source                                                  |
| ----------- | -------------------------------------------------------------------- |
| `registry`  | `deployments/<network>.json` → `.contracts.registry.contract_id`     |
| `bot_nft`   | same, `.contracts.bot_nft.contract_id`                               |
| `accrual`   | same, `.contracts.accrual.contract_id`                               |
| `marketplace` | same, `.contracts.marketplace.contract_id`                         |
| `token`     | same, `.contracts.token.contract_id`                                 |

## Representation notes


## Token (AMT) contract

| Event | Topics (after name) | Data | Emitted in |
|-------|---------------------|------|-----------|
| `approve` | `[from: Address, spender: Address]` | `(amount: i128, expiration_ledger: u32)` | `approve()` |
| `burn` | `[from: Address]` | `amount: i128` | `burn()` / `burn_from()` |
| `mint` | `[admin: Address, to: Address]` | `amount: i128` | `mint()` (admin; SAC shape, #347) |
| `transfer` | `[from: Address, to: Address]` | `amount: i128` | `transfer()` / `transfer_from()` / `transfer_batch()` (one event per recipient) |
| `admin_proposed` | `[current_admin: Address]` | `new_admin: Address` | `set_admin()` (step 1 of the two-step transfer) |
| `set_admin` | `[previous_admin: Address]` | `new_admin: Address` | `accept_admin()` (step 2: the transfer takes effect) |
| `admin_cancel` | *(none)* | `pending_admin: Address` | `cancel_admin_transfer()` |
| `mintlim` | `[admin: Address]` | `(max_per_window: i128, window_ledgers: u32)` | `set_mint_limit()` |
| `limithit` | `[admin: Address]` | `(amount: i128, max_per_window: i128, minted_in_window: i128)` | `mint()` when the mint limit would be exceeded (see note) |
| `maxsup` | *(none)* | `new_cap: i128` (`-1` = cap removed) | `set_max_supply()` |
| `pause` | *(none)* | `true` (bool) | `pause()` (#336) |
| `unpause` | *(none)* | `false` (bool) | `unpause()` (#336) |
| `upgrade` | *(none)* | `()` (void; decodes to `null`) | `upgrade()` (#336) |
| `metadata` | *(none)* | `(old_name: String, old_symbol: String, new_name: String, new_symbol: String)` | `set_metadata()` |

Notes on the admin and configuration events:

- **`pause` / `unpause`** carry the new paused state as their data, so `pause`
  is always `true` and `unpause` always `false`. Calling `pause()` on an
  already-paused contract still publishes `pause`; treat the latest of the two
  events as the current state rather than counting them.
- **`upgrade`** has no topics after the name and a void payload. It does not
  include the new WASM hash; read that from the transaction's
  `upgrade(new_wasm_hash)` argument if needed.
- **`mintlim`**: `max_per_window = 0` means the mint limiter is **disabled**
  (`window_ledgers` is then meaningless). A non-zero limit always comes with a
  non-zero `window_ledgers`.
- **`limithit`** is published immediately before `mint()` returns
  `TokenError::MintLimitExceeded`. Because the call then fails, the event
  belongs to a **failed** contract call: on-chain it is only visible as a
  diagnostic event with `inSuccessfulContractCall == false`, so **the indexer
  skips it** (see *Representation notes*). It is documented here so the schema
  is complete; alerting on rejected mints has to come from diagnostic events or
  failed transactions, not from the indexed `events` table. `minted_in_window`
  is the amount already minted in the current window **before** the rejected
  mint.
- **`maxsup`**: `set_max_supply(None)` removes the cap and publishes `-1`; any
  value `>= 0` is the new cap. The cap can never be set below the current
  total supply.
- **`metadata`** carries both the previous and the new name and symbol, so an
  indexer can show a rename history without reading contract state. Decimals
  are immutable and never appear in this event.
- **Admin transfer** is two-step. `set_admin()` only *proposes* and publishes
  `admin_proposed`; the admin actually changes when the nominee calls
  `accept_admin()`, which publishes `set_admin`. `admin_cancel` means the
  proposal was withdrawn and the admin did not change.

None of these configuration events feed an aggregate today; they are stored in
the raw `events` table only.


- Every event is published with `env.events().publish(topics_tuple, data)`.
  The first topic is always a `symbol` — the event name. The remaining topics
  are indexed as `topics[1..]`; the value is the `data` payload.
- `Address` topics/payloads decode to their StrKey string (`G...`/`C...`).
- `u32` decodes to JS `number`; `u64`, `i128`, and `u128` decode to `bigint`
  and are serialized as **decimal strings** in JSON/SQLite. Listing and bot IDs
  remain text in the derived SQLite table; conversions to JS numbers reject
  values outside the safe-integer range.
- `BotTier` (bot_nft) is a `#[contracttype]` enum, so its values serialize as
  symbols (`"Basic"`, `"Bronze"`, `"Silver"`, `"Gold"`, `"Diamond"`).
- Only events where `inSuccessfulContractCall == true` are indexed — events
  from reverted/failed calls are skipped.

## Registry contract

Every state-changing registry entry point publishes exactly one event
(#370–#373). Zero-amount/zero-point calls are no-ops and publish **no** event.

| Event | Topics (after name) | Data | Emitted in |
|-------|---------------------|------|-----------|
| `init` | `[admin: Address]` | `timestamp: u64` | `initialize()` |
| `register` | `[user: Address]` | `timestamp: u64` | `register()` |
| `writers` | *(none)* | `(accrual: Address, bot_nft: Address)` | `set_writers()` |
| `addpoints` | `[user: Address]` | `points: u64` | `add_points()` (cross-contract) |
| `inc_bot` | `[user: Address]` | `bot_count: u32` | `increment_bot_count()` |
| `dec_bot` | `[user: Address]` | `bot_count: u32` | `decrement_bot_count()` |
| `claimed` | `[user: Address]` | `amount: i128` (decimal string in JSON) | `add_claimed_amt()` (#370) |
| `newseason` | *(none)* | `season: u32` | `start_new_season()` (#371) |
| `set_admin` | *(none)* | `(current_admin: Address, new_admin: Address)` | `set_admin()` (two-step, #372) |
| `adm_acpt` | *(none)* | `(current_admin: Address, pending: Address)` | `accept_admin()` (#372) |
| `adm_cncl` | *(none)* | `(current_admin: Address, pending: Address)` | `cancel_admin_transfer()` (#372) |

Note the registry's `set_admin` payload is a **two-address tuple** (current →
pending); the token contract's own `set_admin` (below) still publishes only the
new admin — same event name, different contracts.

## Bot NFT contract

| Event | Topics (after name) | Data | Emitted in |
|-------|---------------------|------|-----------|
| `mint` | `[owner: Address]` | `(bot_id: u64, tier: Symbol)` | `mint_basic()` (`"Basic"`), `mint_tier()` (`"Basic"`/`"Bronze"`/`"Silver"`/`"Gold"`/`"Diamond"`) |
| `transfer` | `[from: Address, to: Address]` | `bot_id: u64` | `transfer()` |

## Accrual contract

| Event | Topics (after name) | Data | Emitted in |
|-------|---------------------|------|-----------|
| `start` | `[user: Address]` | `timestamp: u64` | `start_accrual()` |
| `mint` | `[user: Address]` | `amt_minted: i128` | `claim()` (only when AMT was minted) |
| `claim` | `[user: Address]` | `(pending: u64, remaining_points: u64)` | `claim()` |

## Marketplace contract

| Event | Topics (after name) | Data | Emitted in |
|-------|---------------------|------|-----------|
| `listed` | `[seller: Address, listing_id: u64]` | `(bot_id: u64, price: i128, currency: Address)` | `list_bot()` |
| `price_upd` | `[seller: Address, listing_id: u64]` | `(old_price: i128, new_price: i128)` | `update_price()` |
| `sold` | `[seller: Address, buyer: Address]` | `(listing_id: u64, bot_id: u64, price: i128, currency: Address)` | `buy_bot()` |
| `cancel` | `[seller: Address, listing_id: u64]` | `(bot_id: u64, reason: Symbol)` | `cancel_listing()` (`"seller"`), `reclaim_expired()` (`"expired"`), `admin_force_cancel()` (`"admin"`) |
| `reclaimed` | `[seller: Address, listing_id: u64]` | `bot_id: u64` | `reclaim_expired()` |
| `deactive` | `[bot_id: u64]` | `listing_id: u64` | `on_bot_moved()` (bot transferred out of escrow) |
| `offered` | `[buyer: Address, offer_id: u64]` | `(bot_id: u64, amount: i128, expires_at: u64)` | `make_offer()` |
| `offer_acc` | `[seller: Address, buyer: Address]` | `(offer_id: u64, bot_id: u64, amount: i128)` | `accept_offer()` |
| `offer_cxl` | `[buyer: Address, offer_id: u64]` | `(bot_id: u64, amount: i128, expired: bool)` | `cancel_offer()` |
| `offer_dsm` | `[buyer: Address, offer_id: u64]` | `(bot_id: u64, amount: i128, caller: Address)` | `dismiss_offer()` |
| `fees_wd` | `[admin: Address, to: Address]` | `(currency: Address, amount: i128, remaining: i128)` | `withdraw_fees()` |
| `fee_bps_upd` | *(none)* | `(old_fee_bps: u32, new_fee_bps: u32)` | `set_fee_bps()` |
| `fee_rcpt_upd` | *(none)* | `(old_recipient: Address, new_recipient: Address)` | `set_fee_recipient()` |
| `min_price` | `[currency: Address]` | `(old_min_price: i128, new_min_price: i128)` | `set_min_price()` (old value is `0` when no override existed) |
| `listing_cap_upd` | *(none)* | `new_cap: u32` | `set_listing_cap()` |
| `bot_nft_upd` | *(none)* | `(old_nft: Address, new_nft: Address)` | `set_bot_nft()` |
| `currency_added` | *(none)* | `currency: Address` | `add_allowed_currency()` |
| `currency_removed` | *(none)* | `currency: Address` | `remove_allowed_currency()` |
| `paused` | *(none)* | `admin: Address` | `pause()` |
| `unpaused` | *(none)* | `admin: Address` | `unpause()` |
| `admin_proposed` | *(none)* | `(current_admin: Address, pending_admin: Address)` | `propose_admin()` |
| `admin_upd` | *(none)* | `(old_admin: Address, new_admin: Address)` | `accept_admin()` |
| `initialized` | *(none)* | `(admin: Address, bot_nft: Address, fee_bps: u32)` | `initialize()` |

`listed` and `sold` carry the listing's `currency` so volume and floor price
are kept per currency. Prices in different tokens are never summed.

Offer amounts are escrowed funds, not sales: only `offer_acc` is a completed
sale, and it is recorded in the buyer's purchase history with `listing_id = 0`.
`offer_cxl` and `offer_dsm` both refund the buyer in full; the `expired` flag on
`offer_cxl` distinguishes a keeper-triggered cleanup from a buyer cancellation.

`paused`/`unpaused` and the admin events are operational signals rather than
trading data. `initialized` fires exactly once per contract deployment; none of
these should be counted toward volume, floor or user aggregates.

## Token (AMT) contract

| Event | Topics (after name) | Data | Emitted in |
|-------|---------------------|------|-----------|
| `approve` | `[from: Address, spender: Address]` | `(amount: i128, expiration_ledger: u32)` | `approve()` |
| `burn` | `[from: Address]` | `amount: i128` | `burn()` |
| `mint` | `[to: Address]` | `amount: i128` | `mint()` (admin) |
| `set_admin` | *(none)* | `new_admin: Address` | `set_admin()` |
| `transfer` | `[from: Address, to: Address]` | `amount: i128` | `transfer()` / `transfer_from()` |

## Aggregate mapping

| Aggregate | Derived from | Definition |
|-----------|--------------|------------|
| Users | registry `register` | distinct `user` address |
| Claims | accrual `claim` | count of `claim` events (optionally per day) |
| AMT minted | token `mint` | Σ `amount` (i128) |
| Volume (per currency) | marketplace `sold` | Σ `price` (i128), grouped by `currency` |
| Floor price (per currency) | marketplace `listed`/`price_upd`/`sold`/`cancel`/`reclaimed`/`deactive` | min `price` over listings with status `active`, grouped by `currency` |

## Known limitations & unresolved dependencies (AM-030/AM-053/AM-099/AM-124)

These four internal ticket IDs could **not** be resolved from the repository
(no `TICKETS.md`, no references in commits, PRs, or code). The indexer was
therefore built against the **actual event emissions in the current contract
source** (the verifiable ground truth above) and documented here explicitly.

Assumptions made in place of the missing ticket context:

- **AM-030 (likely: contract event-schema stability):** assumed the current
  `symbol_short` event names and topic/data layouts are stable. If AM-030
  calls for canonicalizing/renaming events, the decode layer
  (`indexer/src/events.ts`) and this document must be updated together.
- **AM-053 (unknown):** assumed no additional event types exist beyond those
  in this document. A full audit against every `env.events().publish` call in
  the contract sources was performed and matched.
- **AM-099 (unknown — possibly listing metadata):** the marketplace `listed`
  event does **not** include `bot_tier`; the indexer stores `bot_tier = NULL`
  in the `listings` table. `currency` is now part of `listed` and `sold`.
- **AM-124 (unknown):** unresolved; assumed no per-sale fee fields are
  emitted. The marketplace `sold` event carries only `(listing_id, bot_id,
  price, currency)` — the platform fee and seller payment are **not** in that
  event. `fees_wd` reports withdrawals and their remaining accrued balance,
  not the fee taken on any individual sale, so the "fee bug" question (AM-006)
  **cannot** be answered from events alone today. Confirming whether AM-124
  adds per-sale fee fields (or whether the fee should be computed from `price`)
  is required before adding a fee-anomaly aggregate.

These are the exact items to confirm with the contract owners before this
indexer is considered complete for production.
