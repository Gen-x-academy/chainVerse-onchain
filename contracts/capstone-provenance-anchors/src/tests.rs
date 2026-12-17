use super::*;
use soroban_sdk::testutils::Address as _;
use soroban_sdk::vec;

fn setup(env: &Env) -> (CapstoneProvenanceAnchorsClient<'_>, Address) {
    env.mock_all_auths();
    let id = env.register(CapstoneProvenanceAnchors, ());
    let client = CapstoneProvenanceAnchorsClient::new(env, &id);
    let operator = Address::generate(env);
    client.initialize(&Address::generate(env));
    client.set_operator(&operator, &true);
    (client, operator)
}

fn id(env: &Env, n: u8) -> BytesN<32> {
    BytesN::from_array(env, &[n; 32])
}

#[test]
fn missing_and_cross_tenant_parents_fail() {
    let env = Env::default();
    let (client, op) = setup(&env);
    client.add_node(&op, &id(&env, 1), &id(&env, 2), &id(&env, 3), &vec![&env]);
    assert_eq!(
        client.try_add_node(
            &op,
            &id(&env, 9),
            &id(&env, 4),
            &id(&env, 3),
            &vec![&env, id(&env, 2)]
        ),
        Err(Ok(Error::NotFound))
    );
}

#[test]
fn inclusion_proofs_are_classified() {
    let env = Env::default();
    let (client, op) = setup(&env);
    let (a, b) = (id(&env, 1), id(&env, 2));
    client.anchor_batch(&op, &id(&env, 7), &hash_pair(&env, &a, &b), &2);
    assert_eq!(
        client.verify_inclusion(&id(&env, 7), &b, &1, &vec![&env, a.clone()]),
        ProofResult::Valid
    );
    assert_eq!(
        client.verify_inclusion(&id(&env, 7), &a, &1, &vec![&env, a.clone()]),
        ProofResult::Absent
    );
    assert_eq!(
        client.verify_inclusion(&id(&env, 7), &a, &0, &vec![&env]),
        ProofResult::Malformed
    );
}

/// Seeded adversarial sequences (#1544). A failure prints the seed to replay.
#[test]
fn fuzz_identifier_claim_invariants() {
    for seed in 1u64..=16 {
        let env = Env::default();
        let (client, op) = setup(&env);
        let outsider = Address::generate(&env);
        let kind = IdentifierType::Doi;
        let mut live: Option<BytesN<32>> = None;
        let mut state = seed;
        for _ in 0..24 {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            let output = id(&env, (state >> 40) as u8 % 3);
            match (state >> 33) % 3 {
                0 => {
                    let ok = client
                        .try_claim_identifier(&op, &kind, &id(&env, 5), &output)
                        .is_ok();
                    assert_eq!(ok, live.is_none(), "seed {seed}");
                    if ok {
                        live = Some(output);
                    }
                }
                1 => {
                    let ok = client.try_revoke_identifier(&kind, &id(&env, 5)).is_ok();
                    assert_eq!(ok, live.is_some(), "seed {seed}");
                    live = None;
                }
                _ => assert!(
                    client
                        .try_claim_identifier(&outsider, &kind, &id(&env, 6), &output)
                        .is_err(),
                    "seed {seed}"
                ),
            }
        }
    }
}
