use automint_testutils::{advance_ledger, deploy_all, register_user};
use soroban_sdk::{testutils::Address as _, Address, Env};

#[test]
fn full_e2e_lifecycle_register_mint_accrue_claim_list_buy_offer() {
    let env = Env::default();
    env.mock_all_auths();
    let d = deploy_all(env.clone());

    let seller = Address::generate(&env);
    let buyer = Address::generate(&env);
    register_user(&env, &d.registry_id, &seller, "seller");
    register_user(&env, &d.registry_id, &buyer, "buyer");

    let bot_id = d.bot_nft.mint_basic(&seller);
    advance_ledger(&env, 100);
    let claimed = d.accrual.claim(&seller, &d.token_id, &d.registry_id);
    assert!(claimed > 0);

    d.token.mint(&buyer, &1_000_000_000);
    let listing_id = d.marketplace.list_bot(&seller, &bot_id, &100_000_000, &d.token_id);
    d.marketplace.buy_bot(&buyer, &listing_id);

    let bot_id_2 = d.bot_nft.mint_basic(&seller);
    let offer_id = d.marketplace.make_offer(
        &buyer,
        &bot_id_2,
        &50_000_000,
        &d.token_id,
        &(env.ledger().timestamp() + 10_000),
    );
    assert!(offer_id > 0);
}
