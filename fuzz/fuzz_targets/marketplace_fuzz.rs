#![no_main]

use automint_marketplace::{MarketplaceContract, MarketplaceContractClient};
use libfuzzer_sys::fuzz_target;
use soroban_sdk::{testutils::Address as _, Address, Env};

fuzz_target!(|data: &[u8]| {
    if data.len() < 4 {
        return;
    }
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let bot_nft = Address::generate(&env);
    let id = env.register_contract(None, MarketplaceContract);
    let client = MarketplaceContractClient::new(&env, &id);
    let fee_bps = ((data[0] as u32) % 1000).min(1000);
    let _ = client.try_initialize(&admin, &bot_nft, &fee_bps);
});
