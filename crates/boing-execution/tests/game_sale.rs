//! Execute the same immutable order the TypeScript SDK produces.
use boing_execution::{
    reference_nft_v4::{
        ref_nft_v5_approved_storage_key, ref_nft_v5_owner_storage_key,
        reference_nft_v5_runtime_bytecode,
    },
    BlockExecutor, ExecutionHistory,
};
use boing_primitives::{
    AccessList, Account, AccountId, AccountState, Transaction, TransactionPayload,
    BASE_UNITS_PER_BOING as B,
};
use boing_state::StateStore;
const COLLECTION: AccountId = AccountId([0x11; 32]);
const SELLER: AccountId = AccountId([0x22; 32]);
const TOKEN: [u8; 32] = [0x33; 32];
const BUYER: AccountId = AccountId([0x44; 32]);
const MARKET: AccountId = AccountId([0x55; 32]);
fn fixture() -> (StateStore, Transaction, BlockExecutor) {
    let mut lines = include_str!("game_sale.hex").lines();
    let code = hex::decode(lines.next().unwrap()).unwrap();
    let calldata = hex::decode(lines.next().unwrap()).unwrap();
    let mut state = StateStore::new();
    let ids = vec![COLLECTION, SELLER, BUYER, MARKET];
    for &id in &ids {
        state.insert(Account {
            id,
            state: AccountState {
                balance: if id == BUYER { 10 * B } else { 0 },
                ..Default::default()
            },
        });
    }
    state.set_contract_code(COLLECTION, reference_nft_v5_runtime_bytecode());
    state.set_contract_code(MARKET, code);
    state.merge_contract_storage(COLLECTION, ref_nft_v5_owner_storage_key(&TOKEN), SELLER.0);
    state.merge_contract_storage(
        COLLECTION,
        ref_nft_v5_approved_storage_key(&TOKEN),
        MARKET.0,
    );
    let tx = Transaction {
        nonce: 0,
        sender: BUYER,
        payload: TransactionPayload::ContractCallWithValue {
            contract: MARKET,
            calldata,
            value: B,
        },
        access_list: AccessList {
            read: ids.clone(),
            write: ids,
        },
    };
    let mut exec = BlockExecutor::new();
    exec.set_execution_history(Some(ExecutionHistory {
        native_value_from: 0,
        ..Default::default()
    }));
    exec.set_blake3_from(Some(0));
    (state, tx, exec)
}

#[test]
fn purchase_and_replay() {
    let (mut state, mut tx, exec) = fixture();
    let proposer = AccountId([0x99; 32]);
    let r = exec
        .execute_block(100, 0, &[tx.clone()], &mut state, proposer)
        .unwrap()
        .1;
    assert!(r[0].success, "{:?}", r[0].error);
    assert_eq!(
        state.get_contract_storage(&COLLECTION, &ref_nft_v5_owner_storage_key(&TOKEN)),
        BUYER.0
    );
    assert_eq!(
        state.get_contract_storage(&COLLECTION, &ref_nft_v5_approved_storage_key(&TOKEN)),
        [0; 32]
    );
    assert_eq!(state.get(&SELLER).unwrap().balance, B);
    assert_eq!(state.get(&MARKET).unwrap().balance, 0);
    assert_eq!(r[0].logs.last().unwrap().data.len(), 160);
    state.merge_contract_storage(COLLECTION, ref_nft_v5_owner_storage_key(&TOKEN), SELLER.0);
    state.merge_contract_storage(
        COLLECTION,
        ref_nft_v5_approved_storage_key(&TOKEN),
        MARKET.0,
    );
    tx.nonce = 1;
    let r = exec
        .execute_block(100, 0, &[tx], &mut state, proposer)
        .unwrap()
        .1;
    assert!(!r[0].success);
    assert_eq!(state.get(&SELLER).unwrap().balance, B);
}

#[test]
fn failures_leave_both_assets_in_place() {
    for mode in [
        "under", "over", "changed", "expired", "revoked", "stale", "empty",
    ] {
        let (mut state, mut tx, exec) = fixture();
        let TransactionPayload::ContractCallWithValue {
            ref mut calldata,
            ref mut value,
            ..
        } = tx.payload
        else {
            unreachable!()
        };
        match mode {
            "under" => *value -= 1,
            "over" => *value += 1,
            "changed" => calldata[64] ^= 1,
            "revoked" => state.merge_contract_storage(
                COLLECTION,
                ref_nft_v5_approved_storage_key(&TOKEN),
                [0; 32],
            ),
            "stale" => state.merge_contract_storage(
                COLLECTION,
                ref_nft_v5_owner_storage_key(&TOKEN),
                [0x77; 32],
            ),
            "empty" => state.set_contract_code(COLLECTION, vec![]),
            _ => (),
        }
        let before = state.get_contract_storage(&COLLECTION, &ref_nft_v5_owner_storage_key(&TOKEN));
        let r = exec
            .execute_block(
                if mode == "expired" { 101 } else { 88 },
                0,
                &[tx],
                &mut state,
                AccountId([0x99; 32]),
            )
            .unwrap()
            .1;
        assert!(!r[0].success, "{mode}");
        assert_eq!(
            state.get_contract_storage(&COLLECTION, &ref_nft_v5_owner_storage_key(&TOKEN)),
            before
        );
        assert_eq!(state.get(&SELLER).unwrap().balance, 0);
        assert_eq!(state.get(&MARKET).unwrap().balance, 0);
        assert_eq!(state.get_contract_storage(&MARKET, &[0; 32]), [0; 32]);
    }
}
#[test]
fn deploy_listing_through_vm_qa() {
    let (mut state, _, exec) = fixture();
    let code = hex::decode(include_str!("game_sale.hex").lines().next().unwrap()).unwrap();
    let mut deploy = Transaction {
        nonce: 0,
        sender: BUYER,
        payload: TransactionPayload::ContractDeployWithPurposeAndMetadata {
            bytecode: code.clone(),
            purpose_category: "dapp".into(),
            description_hash: None,
            asset_name: None,
            asset_symbol: None,
            create2_salt: None,
        },
        access_list: AccessList::default(),
    };
    deploy.access_list = deploy.suggested_parallel_access_list();
    let r = exec
        .execute_block(50, 0, &[deploy], &mut state, AccountId([0x99; 32]))
        .unwrap()
        .1;
    assert!(r[0].success, "{:?}", r[0].error);
    assert_eq!(
        state.get_contract_code(&boing_primitives::nonce_derived_contract_address(&BUYER, 0)),
        Some(&code)
    );
}
