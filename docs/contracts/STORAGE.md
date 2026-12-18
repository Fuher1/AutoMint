# Contract Storage Layout

Every Soroban contract in AutoMint uses `LEDGER_THRESHOLD` and `LEDGER_BUMP` from `contracts/common` to extend TTL on writes. Temporary storage is not used for protocol state.

## `accrual`

| Key | Storage Tier | Writer Functions | Description |
|---|---|---|---|
| `Config` | Instance | `initialize` | Core accrual configuration |
| `Admin` | Instance | `initialize`, `accept_admin` | Contract administrator address |
| `PendingAdmin` | Instance | `propose_admin`, `accept_admin`, `cancel_admin_transfer` | Nominated admin pending acceptance |
| `Initialized` | Instance | `initialize` | Initialization guard flag |
| `BotNft` | Instance | `initialize` | Linked `bot_nft` contract address |
| `Registry` | Instance | `initialize` | Linked `registry` contract address |
| `Token` | Instance | `initialize` | Linked `token` contract address |
| `AccrualPaused` | Instance | `pause_accrual`, `unpause_accrual` | Emergency pause flag |
| `MaxAccrualWindow` | Instance | `set_max_accrual_window` | Maximum accrual window in seconds |
| `ReferralBonus` | Instance | `set_referral_bonus` | Bonus points per referred user's first reward |
| `ReentrancyGuard` | Instance | `claim` | Reentrancy lock during claim execution |
| `UserAccrual(Address)` | Persistent | `sync_user`, `claim`, `on_bot_change` | Per-user accrual state and carry |
| `Frozen(Address)` | Persistent | `freeze_user`, `unfreeze_user` | Admin freeze flag for accrual actions |
| `ReferralCredit(Address)` | Persistent | `claim`, `sync_user` | Pending referral bonus points owed |
| `ReferralPaid(Address)` | Persistent | `claim`, `sync_user` | One-time referral payout guard per user |

## `bot_nft`

| Key | Storage Tier | Writer Functions | Description |
|---|---|---|---|
| `NextId` | Instance | `initialize`, `mint` | Auto-incrementing bot token ID |
| `Supply` | Instance | `mint`, `burn` | Total live bot NFT supply |
| `Admin` | Instance | `initialize`, `accept_admin` | Contract administrator address |
| `PendingAdmin` | Instance | `propose_admin`, `accept_admin`, `cancel_admin_transfer` | Nominated admin pending acceptance |
| `Initialized` | Instance | `initialize` | Initialization guard flag |
| `Registry` | Instance | `initialize`, `set_registry` | Linked `registry` contract address |
| `Marketplace` | Instance | `set_marketplace` | Linked `marketplace` contract address |
| `Accrual` | Instance | `set_accrual` | Linked `accrual` contract address |
| `PaymentToken` | Instance | `initialize` | Payment token contract address |
| `BaseUri` | Instance | `initialize`, `set_base_uri` | Base metadata URI |
| `RegistryFailCount` | Instance | `mint`, `burn`, `transfer` | Count of failed registry sync calls |
| `MigrationOpen` | Instance | `open_migration`, `set_registry`, `set_accrual` | One-shot migration flag |
| `TierSupply(BotTier)` | Instance | `mint`, `burn` | Supply per bot tier |
| `TierRate(BotTier)` | Instance | `initialize`, `execute_tier_rate` | Accrual rate per bot tier |
| `PendingTierRate(BotTier)` | Instance | `set_tier_rate`, `cancel_tier_rate`, `execute_tier_rate` | Timelocked tier-rate update |
| `TierCap(BotTier)` | Instance | `set_tier_cap` | Optional per-tier mint cap |
| `TierIndex(BotTier)` | Persistent | `mint`, `burn` | Tier index of minted bots |
| `Bot(u64)` | Persistent | `mint`, `transfer`, `burn`, `rename_bot` | Per-bot ownership, tier, and metadata |
| `UserBots(Address)` | Persistent | `mint`, `transfer`, `burn` | List of bot IDs owned by user |
| `Approval(u64)` | Persistent | `approve`, `transfer`, `burn` | Single-token spender approval |
| `OperatorApproval(Address, Address)` | Persistent | `set_approval_for_all` | Operator approval for all owner bots |

## `marketplace`

| Key | Storage Tier | Writer Functions | Description |
|---|---|---|---|
| `Config` | Instance | `initialize`, `set_fee_bps`, `set_royalty_bps`, `set_bot_nft`, `accept_admin` | Marketplace config and admin |
| `Initialized` | Instance | `initialize` | Initialization guard flag |
| `Paused` | Instance | `pause`, `unpause` | Emergency trading pause flag |
| `NextListingId` | Instance | `initialize`, `list_bot` | Auto-incrementing listing ID |
| `PageCount` | Instance | `list_bot` | Number of allocated `ListingPage` buckets |
| `ListingCap` | Instance | `set_listing_cap` | Max active listings per seller |
| `MinPrice(Address)` | Instance | `set_min_price` | Minimum listing price per payment token |
| `Listing(u64)` | Persistent | `list_bot`, `buy_bot`, `cancel_listing`, `update_price`, `reclaim_expired` | Escrowed listing record |
| `ListingPage(u32)` | Persistent | `list_bot` | Paged listing ID index |
| `UserListingPage(Address, u32)` | Persistent | `list_bot` | Seller listing history pages |
| `UserListingCount(Address)` | Persistent | `list_bot` | Seller total listing count |
| `UserPurchasePage(Address, u32)` | Persistent | `buy_bot` | Buyer purchase history pages |
| `UserPurchaseCount(Address)` | Persistent | `buy_bot` | Buyer total purchase count |
| `UserActiveListingCount(Address)` | Persistent | `list_bot`, `buy_bot`, `cancel_listing`, `reclaim_expired` | Active escrowed listings per seller |

## `registry`

| Key | Storage Tier | Writer Functions | Description |
|---|---|---|---|
| `Initialized` | Instance | `initialize` | Initialization guard flag |
| `Admin` | Instance | `initialize`, `accept_admin` | Contract administrator address |
| `PendingAdmin` | Instance | `set_admin`, `accept_admin`, `cancel_admin_transfer` | Nominated admin pending acceptance |
| `Writers` | Instance | `set_writers` | Authorized writer contracts (`accrual`, `bot_nft`) |
| `TotalUsers` | Instance | `register`, `verify_user_count` | Cached registered user count |
| `PageCount` | Instance | `register` | Number of allocated `UserPage` buckets |
| `TopUsers` | Instance | `add_points`, `set_points` | Global bounded leaderboard |
| `Season` | Instance | `start_new_season` | Current season counter |
| `SeasonTop(u32)` | Instance (current) / Persistent (past) | `add_points`, `set_points`, `start_new_season` | Per-season bounded leaderboard |
| `UserProfile(Address)` | Persistent | `register`, `change_username` | User profile and display name |
| `UserPoints(Address)` | Persistent | `add_points`, `set_points` | Cumulative user points |
| `UserBotCount(Address)` | Persistent | `increment_bot_count`, `decrement_bot_count` | Cached owned bot count |
| `UserClaimedAmt(Address)` | Persistent | `add_claimed_amt` | Cumulative claimed token amount |
| `Username(String)` | Persistent | `register`, `change_username` | Lowercased username uniqueness index |
| `ReservedUsername(String)` | Persistent | `reserve_username`, `unreserve_username` | Admin-reserved username |
| `UserTombstone(Address)` | Persistent | `unregister` | Deregistered user tombstone |
| `UserPage(u32)` | Persistent | `register` | Paged user address list |
| `SeasonPoints(u32, Address)` | Persistent | `add_points`, `set_points` | Per-season points per user |
| `UsernameChangedAt(Address)` | Persistent | `change_username` | Cooldown timestamp for username changes |
| `Referrer(Address)` | Persistent | `register` | Referrer address recorded at registration |
| `Frozen(Address)` | Persistent | `freeze_user`, `unfreeze_user` | Admin freeze info for profile writes |

## `token`

| Key | Storage Tier | Writer Functions | Description |
|---|---|---|---|
| `State` | Instance | `initialize`, `pause`, `unpause`, `set_metadata` | Token metadata and pause state |
| `Admin` | Instance | `initialize`, `accept_admin` | Token administrator address |
| `PendingAdmin` | Instance | `set_admin`, `accept_admin` | Nominated admin pending acceptance |
| `TotalSupply` | Instance | `mint`, `burn`, `clawback` | Total circulating token supply |
| `MintLimit` | Instance | `set_mint_limit` | Per-window mint cap |
| `MintWindow` | Instance | `mint`, `set_mint_limit` | Rolling mint window ledger tracking |
| `Balance(Address)` | Persistent | `mint`, `transfer`, `burn`, `clawback` | Per-account token balance |
| `Locked(Address)` | Persistent | `lock`, `unlock` | Reserved balance excluded from spendable balance |
| `MaxSupply` | Persistent | `set_max_supply` | Optional hard supply cap |
| `Allowance(AllowanceKey)` | Persistent | `approve`, `transfer_from`, `burn_from` | Spender allowance with expiration ledger |
