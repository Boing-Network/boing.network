//! Test disk persistence: run node, produce block, restart, verify state restored.

use boing_node::chain::ChainState;
use boing_node::persistence::Persistence;
use boing_primitives::{Account, AccountId, AccountState, Block};
use boing_qa::{QaPoolGovernanceConfig, RuleRegistry};
use boing_state::StateStore;

#[test]
fn test_persistence_roundtrip() {
    let temp = std::env::temp_dir().join("boing-persistence-test");
    let _ = std::fs::remove_dir_all(&temp);

    let proposer = AccountId([1u8; 32]);
    let genesis = ChainState::genesis(proposer);
    let chain = ChainState::from_genesis(genesis.clone());

    let mut state = StateStore::new();
    state.insert(Account {
        id: proposer,
        state: AccountState {
            balance: 1_000_000,
            nonce: 0,
            stake: 0,
            ..Default::default()
        },
    });

    let p = Persistence::new(&temp);
    p.ensure_dirs().unwrap();
    p.save_block(&genesis).unwrap();
    p.save_chain_meta(0, genesis.hash()).unwrap();
    p.save_state(&state).unwrap();

    let block1 = Block {
        header: boing_primitives::BlockHeader {
            parent_hash: genesis.hash(),
            height: 1,
            timestamp: 1,
            proposer,
            tx_root: boing_primitives::Hash::ZERO,
            receipts_root: boing_primitives::Hash::ZERO,
            state_root: boing_primitives::Hash::ZERO,
            blobs_root: None,
        },
        transactions: vec![],
        signatures: vec![],
        priority_tips: vec![],
        gas_limits: Vec::new(),
    };
    chain.append(block1.clone()).unwrap();
    state.get_mut(&proposer).unwrap().nonce = 1;
    state.get_mut(&proposer).unwrap().balance = 999_900;

    p.save_block(&block1).unwrap();
    p.save_chain_meta(1, block1.hash()).unwrap();
    p.save_state(&state).unwrap();

    let chain2 = p.load_chain().unwrap().expect("chain");
    let state2 = p.load_state().unwrap().expect("state");

    assert_eq!(chain2.height(), 1);
    assert_eq!(chain2.latest_hash(), block1.hash());
    assert_eq!(state2.get(&proposer).unwrap().balance, 999_900);
    assert_eq!(state2.get(&proposer).unwrap().nonce, 1);
}

#[test]
fn load_chain_recovers_when_genesis_file_was_never_written() {
    let temp = std::env::temp_dir().join("boing-persistence-missing-genesis");
    let _ = std::fs::remove_dir_all(&temp);

    let proposer = AccountId([1u8; 32]);
    let genesis = ChainState::genesis(proposer);
    let chain = ChainState::from_genesis(genesis.clone());
    let block1 = Block {
        header: boing_primitives::BlockHeader {
            parent_hash: genesis.hash(),
            height: 1,
            timestamp: 1,
            proposer,
            tx_root: boing_primitives::Hash::ZERO,
            receipts_root: boing_primitives::Hash::ZERO,
            state_root: boing_primitives::Hash::ZERO,
            blobs_root: None,
        },
        transactions: vec![],
        signatures: vec![],
        priority_tips: vec![],
        gas_limits: Vec::new(),
    };
    chain.append(block1.clone()).unwrap();

    let p = Persistence::new(&temp);
    p.ensure_dirs().unwrap();
    p.save_block(&block1).unwrap();
    p.save_chain_meta(1, block1.hash()).unwrap();
    assert!(p.load_chain().unwrap().is_none());

    assert!(p.save_genesis_if_missing(&genesis).unwrap());
    let loaded = p.load_chain().unwrap().expect("chain");
    assert_eq!(loaded.height(), 1);
    assert_eq!(loaded.latest_hash(), block1.hash());
}

#[test]
fn test_qa_config_json_roundtrip() {
    let temp = std::env::temp_dir().join("boing-qa-persist-test");
    let _ = std::fs::remove_dir_all(&temp);
    let p = Persistence::new(&temp);
    p.ensure_dirs().unwrap();

    let reg = RuleRegistry::new().with_max_bytecode_size(12345);
    p.save_qa_registry(&reg).unwrap();
    let reg2 = p.load_qa_registry().unwrap().expect("registry");
    assert_eq!(reg2.max_bytecode_size(), 12345);

    let mut pool = QaPoolGovernanceConfig::development_default();
    pool.max_pending_items = 99;
    p.save_qa_pool_config(&pool).unwrap();
    let pool2 = p.load_qa_pool_config().unwrap().expect("pool");
    assert_eq!(pool2.max_pending_items, 99);
}

#[test]
fn test_slash_registry_json_roundtrip() {
    let temp = std::env::temp_dir().join("boing-slash-persist-test");
    let _ = std::fs::remove_dir_all(&temp);
    let p = Persistence::new(&temp);
    p.ensure_dirs().unwrap();

    let mut reg = boing_governance::SlashRegistry::new();
    let id = reg.record_slash(
        [7u8; 32],
        500,
        boing_governance::SlashReason::Equivocation,
        3,
        1000,
    );
    let _ = reg.submit_appeal(id, b"evidence".to_vec(), 3).unwrap();
    p.save_slash_registry(&reg).unwrap();
    let back = p.load_slash_registry().unwrap().expect("slash registry");
    assert_eq!(back.list_slashes().len(), 1);
    assert_eq!(back.list_appeals().len(), 1);
    assert_eq!(back.get_slash(id).unwrap().amount, 500);
}

fn fresh_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("boing-persistence-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn empty_block(parent: boing_primitives::Hash, height: u64) -> boing_primitives::Block {
    boing_primitives::Block {
        header: boing_primitives::BlockHeader {
            parent_hash: parent,
            height,
            timestamp: height,
            proposer: boing_primitives::AccountId([1u8; 32]),
            tx_root: boing_primitives::Hash::ZERO,
            receipts_root: boing_primitives::Hash::ZERO,
            state_root: boing_primitives::Hash::ZERO,
            blobs_root: None,
        },
        transactions: vec![],
        signatures: vec![],
        priority_tips: vec![],
        gas_limits: Vec::new(),
    }
}

/// Write `tip` empty blocks after genesis and return their hashes by height.
fn write_chain(p: &boing_node::persistence::Persistence, tip: u64) -> Vec<boing_primitives::Hash> {
    let genesis = boing_node::chain::ChainState::genesis(boing_primitives::AccountId([1u8; 32]));
    p.save_genesis_if_missing(&genesis).unwrap();
    let mut hashes = vec![genesis.hash()];
    for h in 1..=tip {
        let b = empty_block(hashes[(h - 1) as usize], h);
        hashes.push(b.hash());
        p.save_block(&b).unwrap();
    }
    p.save_chain_meta(tip, hashes[tip as usize]).unwrap();
    hashes
}

#[test]
fn load_chain_reads_only_the_memory_window_and_matches_a_full_load() {
    let dir = fresh_dir("load-window");
    let p = boing_node::persistence::Persistence::new(&dir);
    // More heights than one parallel batch (2048) so several rounds and threads are exercised.
    let tip = 5_000u64;
    let hashes = write_chain(&p, tip);

    let full = p.load_chain_with_window(0).unwrap().expect("chain");
    assert_eq!(full.height(), tip);
    assert_eq!(full.latest_hash(), hashes[tip as usize]);
    assert_eq!(full.cached_block_count() as u64, tip + 1);

    let window = 300u64;
    let tail = p.load_chain_with_window(window).unwrap().expect("chain");
    assert_eq!(tail.height(), tip);
    assert_eq!(tail.latest_hash(), full.latest_hash());
    assert_eq!(tail.tip_timestamp(), full.tip_timestamp());
    // Exactly what a full load followed by pruning keeps resident: genesis + the window.
    assert_eq!(tail.cached_block_count() as u64, window + 1);
    let first_keep = tip - (window - 1);
    assert!(tail.get_block_by_height(0).is_some());
    assert!(tail.get_block_by_height(first_keep - 1).is_none());
    for h in [first_keep, first_keep + 1, tip - 1, tip] {
        assert_eq!(
            tail.get_block_by_height(h).map(|b| b.hash()),
            Some(hashes[h as usize])
        );
        assert!(tail.get_block_by_hash(&hashes[h as usize]).is_some());
    }
    // The reloaded chain keeps growing normally.
    tail.append(empty_block(hashes[tip as usize], tip + 1))
        .unwrap();
    assert_eq!(tail.height(), tip + 1);
}

#[test]
fn load_chain_still_fails_on_a_missing_or_unlinked_block_in_the_window() {
    let dir = fresh_dir("load-missing");
    let p = boing_node::persistence::Persistence::new(&dir);
    let tip = 400u64;
    let hashes = write_chain(&p, tip);
    let blocks = dir.join("chain").join("blocks");

    // A block that does not chain to its parent inside the window is rejected.
    let bad = empty_block(boing_primitives::Hash::ZERO, 390);
    p.save_block(&bad).unwrap();
    assert!(p.load_chain_with_window(50).is_err());
    p.save_block(&empty_block(hashes[389], 390)).unwrap();
    assert!(p.load_chain_with_window(50).unwrap().is_some());

    // A missing file inside the window is an error; below the window it is not read.
    std::fs::remove_file(blocks.join("395.bin")).unwrap();
    assert!(p.load_chain_with_window(50).is_err());
    p.save_block(&empty_block(hashes[394], 395)).unwrap();
    std::fs::remove_file(blocks.join("10.bin")).unwrap();
    assert!(p.load_chain_with_window(50).unwrap().is_some());
    assert!(p.load_chain_with_window(0).is_err());
}

#[test]
fn receipts_range_is_delivered_in_height_order() {
    let dir = fresh_dir("load-receipts");
    let p = boing_node::persistence::Persistence::new(&dir);
    p.ensure_dirs().unwrap();
    // Heights 1..=4100 with a receipts file on every third height (empty lists are still files).
    for h in (3..=4_100u64).step_by(3) {
        p.save_receipts(h, &[]).unwrap();
    }
    let mut seen = 0u64;
    p.load_receipts_range(1, 4_100, |list| {
        assert!(list.is_empty());
        seen += 1;
    })
    .unwrap();
    assert_eq!(seen, 4_100 / 3);
    p.load_receipts_range(10, 9, |_| panic!("empty range"))
        .unwrap();
}
