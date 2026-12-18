# Contract Error Reference

All AutoMint Soroban contracts surface typed `#[contracterror]` enums whose numeric `u32` codes appear in Soroban `Error(Contract, #N)` responses.

## `AccrualError` (`contracts/accrual`)

| Code | Variant | Meaning & Typical Cause |
|---|---|---|
| `1` | `AlreadyInitialized` | `initialize` called on an already-initialized contract |
| `2` | `AlreadyStarted` | Accrual already started for this user |
| `3` | `NotStarted` | User has not started accruing yet |
| `4` | `Unauthorized` | Caller is not the admin or authorized contract |
| `5` | `NotInitialized` | Contract has not been initialized yet |
| `6` | `RegistryCallFailed` | Cross-contract call to `registry` failed |
| `7` | `TokenMintFailed` | Cross-contract mint call to `token` failed |
| `8` | `InvalidConfig` | Invalid configuration parameter (e.g., negative mint limit) |
| `9` | `NoBots` | User owns no bots to accrue rewards |
| `10` | `TooManyUsers` | Batch user count exceeds allowed limit |
| `11` | `NotRegistered` | User is not registered in `registry` |
| `12` | `Frozen` | User's accrual actions are frozen by admin |
| `13` | `TokenConfigFailed` | Forwarded token config call failed |
| `14` | `BotNftCallFailed` | Cross-contract call to `bot_nft` failed |
| `15` | `TokenAdminCallFailed` | Forwarded admin-only token call failed |
| `16` | `OverlappingClaim` | Reentrant `claim` attempted while a claim is in flight |
| `17` | `NoPendingAdmin` | `accept_admin` or `cancel_admin_transfer` with no pending admin |
| `18` | `Paused` | Accrual contract is paused |
| `19` | `ArithmeticOverflow` | Checked arithmetic overflowed `i128`/`u64` |
| `20` | `BatchTooLarge` | Batch input length exceeds maximum |

## `BotNFTError` (`contracts/bot_nft`)

| Code | Variant | Meaning & Typical Cause |
|---|---|---|
| `1` | `AlreadyInitialized` | `initialize` called twice |
| `2` | `NotFound` | Requested item (e.g. `base_uri`) not found |
| `3` | `Unauthorized` | Caller lacks admin or contract authorization |
| `4` | `InvalidTier` | Unknown or invalid `BotTier` |
| `5` | `BotNotFound` | `bot_id` does not exist |
| `6` | `NotOwner` | Caller does not own the target bot |
| `7` | `InsufficientFunds` | Caller lacks payment token balance for paid tier mint |
| `8` | `NotInitialized` | Contract is not initialized |
| `9` | `SupplyCapExceeded` | Total bot supply cap reached |
| `10` | `BatchTooLarge` | Batch size exceeds maximum |
| `11` | `NicknameTooLong` | Bot nickname exceeds max length |
| `12` | `RangeLimitExceeded` | Query range exceeds max page size |
| `13` | `InvalidAmount` | `withdraw` amount is zero or negative |
| `14` | `InsufficientTreasury` | `withdraw` exceeds treasury balance |
| `15` | `Overflow` | Bot ID counter reached `u64::MAX` |
| `16` | `TierSoldOut` | Per-tier mint cap reached |
| `17` | `CapBelowSupply` | Admin tried to set cap below current minted supply |
| `18` | `ApprovalExpired` | Single-token approval expired |
| `19` | `NotApproved` | Caller is neither owner, approved spender, nor operator |
| `20` | `InvalidRate` | Requested tier rate is zero or outside allowed band |
| `21` | `MigrationRequired` | Re-pointing registry/accrual requires open migration |
| `22` | `NoPendingAdmin` | No pending admin transfer |
| `23` | `NoPendingTierRate` | No pending timelocked tier-rate update |
| `24` | `TimelockNotElapsed` | 48-hour timelock has not elapsed yet |
| `25` | `AccrualSyncFailed` | Cross-contract sync to `accrual` failed |

## `MarketplaceError` (`contracts/marketplace`)

| Code | Variant | Meaning & Typical Cause |
|---|---|---|
| `1` | `AlreadyInitialized` | `initialize` called twice |
| `2` | `NotInitialized` | Contract is not initialized |
| `3` | `Unauthorized` | Caller is not admin or listing seller |
| `4` | `ListingNotFound` | Listing ID does not exist |
| `5` | `ListingNotActive` | Listing already sold, cancelled, or reclaimed |
| `6` | `InvalidPrice` | Price is zero, negative, or below `min_price` |
| `7` | `Paused` | Marketplace trading is paused |
| `32` | `InvalidAmount` | `withdraw_fees` amount is zero or negative |
| `33` | `InsufficientFees` | `withdraw_fees` exceeds accrued fees |
| `34` | `ActiveListingsExist` | `set_bot_nft` blocked while listings remain escrowed |
| `35` | `ListingNotExpired` | `reclaim_expired` called before listing expiration |

## `RegistryError` (`contracts/registry`)

| Code | Variant | Meaning & Typical Cause |
|---|---|---|
| `1` | `AlreadyInitialized` | `initialize` called twice |
| `2` | `AlreadyRegistered` | Address is already registered |
| `3` | `UsernameTaken` | Lowercased username is already claimed |
| `4` | `NotRegistered` | Address is not registered |
| `5` | `Unauthorized` | Caller is not admin or authorized writer |
| `6` | `NotInitialized` | Contract is not initialized |
| `7` | `Overflow` | User counter or points update overflowed |
| `8` | `BatchTooLarge` | Batch exceeds `MAX_USERS_BATCH` |
| `9` | `NegativeAmount` | Negative amount passed to `add_claimed_amt` |
| `10` | `NoPendingAdmin` | No pending admin transfer |
| `11` | `ImplausiblePoints` | Single `add_points` call exceeds `MAX_POINTS_PER_CALL` |
| `12` | `InvalidUsername` | Username is empty or longer than 32 bytes |
| `13` | `UsernameChangeTooSoon` | `change_username` called before cooldown elapsed |
| `14` | `UsernameReserved` | Username is reserved by admin |
| `15` | `InvalidReferrer` | Referrer is self or not registered |
| `16` | `UserFrozen` | User profile writes are frozen by admin |

## `TokenError` (`contracts/token`)

| Code | Variant | Meaning & Typical Cause |
|---|---|---|
| `1` | `AlreadyInitialized` | `initialize` called twice |
| `2` | `NotInitialized` | Contract is not initialized |
| `3` | `Unauthorized` | Caller is not admin or authorized minter |
| `4` | `InsufficientBalance` | Spendable balance is too low |
| `5` | `InsufficientAllowance` | Allowance is too low for `transfer_from`/`burn_from` |
| `6` | `NegativeAmount` | Negative token amount supplied |
| `7` | `AllowanceExpired` | Allowance `expiration_ledger` has passed |
| `8` | `Overflow` | Balance or total supply overflow |
| `9` | `SupplyCapExceeded` | Mint or cap update violates `MaxSupply` |
| `10` | `InvalidDecimals` | Invalid decimals passed to `initialize` |
| `11` | `InvalidExpiration` | Expiration ledger is in the past |
| `12` | `InvalidMetadata` | Empty or oversized token name/symbol |
| `13` | `NoPendingAdmin` | No pending admin transfer |
| `14` | `LengthMismatch` | Batch argument vectors have different lengths |
| `15` | `BatchTooLarge` | Batch size exceeds maximum |
| `16` | `MintLimitExceeded` | Mint exceeds per-window `MintLimit` |
| `17` | `InvalidMintLimit` | Invalid mint limit or window configuration |
| `1000` | `Paused` | Token contract is paused |
