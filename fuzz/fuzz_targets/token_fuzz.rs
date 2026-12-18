#![no_main]

use automint_token::{AMTToken, AMTTokenClient};
use libfuzzer_sys::fuzz_target;
use soroban_sdk::{testutils::Address as _, Address, Env, String};

fuzz_target!(|data: &[u8]| {
    if data.len() < 4 {
        return;
    }
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let user_a = Address::generate(&env);
    let user_b = Address::generate(&env);
    let id = env.register_contract(None, AMTToken);
    let client = AMTTokenClient::new(&env, &id);
    client.initialize(
        &admin,
        &7,
        &String::from_str(&env, "AutoMint Token"),
        &String::from_str(&env, "AMT"),
    );

    let mint_amt = (data[0] as i128 + 1) * 1_000;
    client.mint(&user_a, &mint_amt);
    let xfer_amt = (data[1] as i128).min(mint_amt);
    if xfer_amt > 0 {
        client.transfer(&user_a, &user_b, &xfer_amt);
    }
    assert_eq!(client.balance(&user_a) + client.balance(&user_b), mint_amt);
});
