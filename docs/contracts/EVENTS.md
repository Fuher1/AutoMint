# Contract Event Schemas

This reference lists the Soroban event topics and data payloads emitted by each AutoMint contract.

## `accrual`

| Topic(s) | Data Payload | Emitter |
|---|---|---|
| `("ac_pause",)` | `bool` (`true` paused, `false` unpaused) | `pause_accrual`, `unpause_accrual` |
| `("tok_pause",)` | `bool` (`true` paused, `false` unpaused) | `pause_token`, `unpause_token` |
| `("mint_lim",)` | `(max_per_window: i128, window_ledgers: u32)` | `set_mint_limit` |
| `("max_win",)` | `(old_window: u64, new_window: u64)` | `set_max_accrual_window` |
| `("sync", user: Address)` | `rate: u64` | `sync_user` |
| `("fail_bot",)` | `error_code: u32` | `initialize` / bot sync failure |
| `("admin_prop", current: Address)` | `new_admin: Address` | `propose_admin` |
| `("admin_upd",)` | `new_admin: Address` | `accept_admin` |

## `bot_nft`

| Topic(s) | Data Payload | Emitter |
|---|---|---|
| `("set_accr",)` | `(admin: Address, accrual: Address)` | `set_accrual` |
| `("set_mkt",)` | `(admin: Address, marketplace: Address)` | `set_marketplace` |
| `("base_uri",)` | `(admin: Address, base_uri: String)` | `set_base_uri` |
| `("registry",)` | `(admin: Address, registry: Address)` | `set_registry` |
| `("rate_prop", tier: BotTier)` | `(old_rate: u64, new_rate: u64, execute_after: u64)` | `set_tier_rate` |
| `("rate_set", tier: BotTier)` | `(old_rate: u64, new_rate: u64)` | `execute_tier_rate` |
| `("rate_cxl", tier: BotTier)` | `bool` (`true`) | `cancel_tier_rate` |
| `("cap_set", tier: BotTier)` | `cap: u64` | `set_tier_cap` |
| `("mint", owner: Address)` | `(bot_id: u64, tier: BotTier)` | `mint` |
| `("rename", owner: Address, bot_id: u64)` | `name: String` | `rename_bot` |
| `("admin_prop", current: Address)` | `new_admin: Address` | `propose_admin` |
| `("admin_upd",)` | `new_admin: Address` | `accept_admin` |

## `marketplace`

| Topic(s) | Data Payload | Emitter |
|---|---|---|
| `("paused",)` | `admin: Address` | `pause` |
| `("unpaused",)` | `admin: Address` | `unpause` |
| `("listing_cap_upd",)` | `new_cap: u32` | `set_listing_cap` |
| `("min_price", token: Address)` | `min_price: i128` | `set_min_price` |
| `("fee_bps",)` | `new_fee_bps: u32` | `set_fee_bps` |
| `("royalty_bps",)` | `new_royalty_bps: u32` | `set_royalty_bps` |
| `("listed", seller: Address, listing_id: u64)` | `(bot_id: u64, price: i128)` | `list_bot` |
| `("sold", buyer: Address, listing_id: u64)` | `(bot_id: u64, price: i128)` | `buy_bot` |
| `("cancelled", seller: Address, listing_id: u64)` | `bot_id: u64` | `cancel_listing` |
| `("price_upd", seller: Address, listing_id: u64)` | `new_price: i128` | `update_price` |

## `registry`

| Topic(s) | Data Payload | Emitter |
|---|---|---|
| `("reserve",)` | `username: String` | `reserve_username` |
| `("unreserve",)` | `username: String` | `unreserve_username` |
| `("writers",)` | `(accrual: Address, bot_nft: Address)` | `set_writers` |
| `("setpts", user: Address)` | `value: u64` | `set_points` |
| `("newseason",)` | `season: u32` | `start_new_season` |
| `("set_admin",)` | `(current_admin: Address, new_admin: Address)` | `set_admin` |

## `token`

| Topic(s) | Data Payload | Emitter |
|---|---|---|
| `("pause",)` | `bool` (`true`) | `pause` |
| `("unpause",)` | `bool` (`false`) | `unpause` |
| `("upgrade",)` | `()` | `upgrade` |
| `("burn", from: Address)` | `amount: i128` | `burn`, `burn_from` |
| `("mint_limit",)` | `(max_per_window: i128, window_ledgers: u32)` | `set_mint_limit` |
| `("set_admin",)` | `(current_admin: Address, pending_admin: Address)` | `set_admin` |
