use automint_testutils::{advance_ledger, deploy_all, register_user};
use soroban_sdk::{testutils::Address as _, Address, Env};

#[test]
fn hot_path_cpu_budget_stays_within_regression_bounds() {
    let env = Env::default();
    env.mock_all_auths();
    let d = deploy_all(env.clone());

    let seller = Address::generate(&env);
    let buyer = Address::generate(&env);
    register_user(&env, &d.registry_id, &seller, "seller");
    register_user(&env, &d.registry_id, &buyer, "buyer");
    let bot_id = d.bot_nft.mint_basic(&seller);
    d.token.mint(&buyer, &1_000_000_000);

    advance_ledger(&env, 50);

    env.cost_estimate().budget().reset_default();
    let _ = d.accrual.claim(&seller, &d.token_id, &d.registry_id);
    let claim_cpu = env.cost_estimate().budget().cpu_instruction_cost();
    assert!(claim_cpu <= 50_000_000, "claim CPU exceeded budget: {claim_cpu}");

    env.cost_estimate().budget().reset_default();
    let listing_id = d.marketplace.list_bot(&seller, &bot_id, &100_000_000, &d.token_id);
    let list_cpu = env.cost_estimate().budget().cpu_instruction_cost();
    assert!(list_cpu <= 50_000_000, "list CPU exceeded budget: {list_cpu}");

    env.cost_estimate().budget().reset_default();
    d.marketplace.buy_bot(&buyer, &listing_id);
    let buy_cpu = env.cost_estimate().budget().cpu_instruction_cost();
    assert!(buy_cpu <= 50_000_000, "buy CPU exceeded budget: {buy_cpu}");
}
