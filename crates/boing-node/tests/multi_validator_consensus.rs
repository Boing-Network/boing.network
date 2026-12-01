//! Multi-validator HotStuff MVP: distinct keys, vote gossip, quorum commit.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use boing_node::chain::ChainState;
use boing_node::node::BoingNode;
use boing_p2p::BlockRequest;
use boing_primitives::{
    AccessList, Account, AccountId, AccountState, Block, SignedTransaction, Transaction,
    TransactionPayload,
};
use boing_tokenomics::BLOCK_TIME_SECS;
use ed25519_dalek::SigningKey;
use rand::rngs::OsRng;
use rand::seq::SliceRandom;
use tokio::sync::RwLock;

fn multi_validator_node(
    keys: &[SigningKey],
    local_idx: usize,
    balance: u128,
    p2p_listen: &str,
    shared_genesis: &Block,
) -> (
    BoingNode,
    tokio::sync::mpsc::UnboundedReceiver<boing_p2p::P2pEvent>,
) {
    let validators: Vec<AccountId> = keys
        .iter()
        .map(|k| AccountId(k.verifying_key().to_bytes()))
        .collect();
    let local_key = keys[local_idx].clone();
    let local = validators[local_idx];

    let chain = ChainState::from_genesis(shared_genesis.clone());
    let chain_for_provider = chain.clone();
    let (p2p, event_rx) = boing_p2p::P2pNode::new(
        p2p_listen,
        Some(Arc::new(boing_node::ChainBlockProvider::new(
            chain_for_provider,
        ))),
        0,
    )
    .expect("P2P init");

    let mut consensus = boing_consensus::ConsensusEngine::new(validators.clone());
    let _ = consensus.propose_and_commit(shared_genesis.clone());

    let mut state = boing_state::StateStore::new();
    for id in &validators {
        state.insert(Account {
            id: *id,
            state: AccountState {
                balance: balance * boing_primitives::BASE_UNITS_PER_BOING,
                nonce: 0,
                stake: 0,
                ..Default::default()
            },
        });
    }

    let native_aggregates = state.compute_native_aggregates();
    let node = BoingNode {
        chain,
        consensus,
        state,
        executor: boing_execution::BlockExecutor::new(),
        producer: boing_node::block_producer::BlockProducer::new(local).with_max_txs(100),
        vm: boing_execution::Vm::new(),
        scheduler: boing_execution::TransactionScheduler::new(),
        mempool: boing_node::mempool::Mempool::new(),
        p2p,
        dapp_registry: boing_node::dapp_registry::DappRegistry::new(),
        intent_pool: boing_node::intent_pool::IntentPool::new(),
        qa_pool: boing_node::node::pending_qa_pool_default(),
        persistence: None,
        receipts: HashMap::new(),
        native_aggregates,
        head_broadcast: None,
        validator_signing_key: Some(local_key),
        pending_commit: None,
        early_votes: HashMap::new(),
        stake_validator_set: None,
        slashed_equivocations: HashMap::new(),
        observed_votes: HashMap::new(),
        slash_registry: boing_governance::SlashRegistry::new(),
        governance: boing_governance::Governance::default(),
        liveness_miss_streak: HashMap::new(),
        leader_wait_started: None,
        open_validator_params: None,
        anchor_fallback_timeout: boing_node::node::DEFAULT_ANCHOR_FALLBACK_TIMEOUT,
        anchor_fallback_wait: None,
        last_local_vote_round: None,
        pending_since: None,
        proposal_timeout: boing_node::node::DEFAULT_PROPOSAL_TIMEOUT,
        media_blob_store: None,
        bls_dual_key_registry: boing_primitives::BlsDualKeyRegistry::new(),
        account_tx_cache_key: boing_node::account_tx_index::alloc_cache_key(),
        v2: Default::default(),
    };
    (node, event_rx)
}

fn spawn_handlers(
    node_ref: Arc<RwLock<BoingNode>>,
    mut rx: tokio::sync::mpsc::UnboundedReceiver<boing_p2p::P2pEvent>,
) {
    tokio::spawn(async move {
        while let Some(ev) = rx.recv().await {
            match ev {
                boing_p2p::P2pEvent::BlockReceived(block) => {
                    let mut n = node_ref.write().await;
                    let _ = n.handle_network_block(&block);
                }
                boing_p2p::P2pEvent::BlockFetched(block) => {
                    let mut n = node_ref.write().await;
                    let _ = n.import_network_block_catchup(&block);
                }
                boing_p2p::P2pEvent::VoteReceived(vote) => {
                    let mut n = node_ref.write().await;
                    let _ = n.on_consensus_vote(vote);
                }
                boing_p2p::P2pEvent::EquivocationReceived(ev) => {
                    let mut n = node_ref.write().await;
                    let _ = n.on_equivocation_evidence(ev);
                }
                boing_p2p::P2pEvent::VrfProofReceived(proof) => {
                    let mut n = node_ref.write().await;
                    let _ = n.on_vrf_proof(proof);
                }
                boing_p2p::P2pEvent::TransactionReceived(_) => {}
                boing_p2p::P2pEvent::MediaBlobReceived(_) => {}
                boing_p2p::P2pEvent::ConsensusV2Received(msg) => {
                    let mut n = node_ref.write().await;
                    let _ = n.on_consensus_v2_message(msg);
                }
                boing_p2p::P2pEvent::EquivocationV2Received(_)
                | boing_p2p::P2pEvent::CommitCertFetched(_) => {}
            }
        }
    });
}

#[tokio::test(flavor = "multi_thread")]
async fn four_validators_quorum_commit_via_votes() {
    let keys: Vec<SigningKey> = (0..4).map(|_| SigningKey::generate(&mut OsRng)).collect();
    let validators: Vec<AccountId> = keys
        .iter()
        .map(|k| AccountId(k.verifying_key().to_bytes()))
        .collect();
    let to = AccountId([0xee; 32]);
    // Shared genesis so all nodes share the same parent hash / tip.
    let shared_genesis = ChainState::genesis(validators[0]);

    let base_port = 34111u16;
    let addrs: Vec<String> = (0..4)
        .map(|i| format!("/ip4/127.0.0.1/tcp/{}", base_port + i))
        .collect();

    let mut nodes_and_rx = Vec::new();
    for (i, addr) in addrs.iter().enumerate() {
        let (node, rx) = multi_validator_node(&keys, i, 1_000_000, addr, &shared_genesis);
        nodes_and_rx.push((Arc::new(RwLock::new(node)), rx));
    }

    // Round 1 leader is validators[1] (height 1 → index 1 % 4).
    let leader_idx = 1usize;
    {
        let leader_id = validators[leader_idx];
        let tx = Transaction {
            nonce: 0,
            sender: leader_id,
            payload: TransactionPayload::Transfer { to, amount: 50 },
            access_list: AccessList::new(vec![leader_id, to], vec![leader_id, to]),
        };
        let signed = SignedTransaction::new(tx, &keys[leader_idx]);
        nodes_and_rx[leader_idx]
            .0
            .read()
            .await
            .submit_transaction(signed)
            .unwrap();
    }

    for (i, node_rx) in nodes_and_rx.iter().enumerate().take(addrs.len()) {
        for (j, addr) in addrs.iter().enumerate() {
            if i == j {
                continue;
            }
            let _ = node_rx.0.read().await.p2p.dial(addr);
        }
    }
    tokio::time::sleep(Duration::from_secs(4)).await;

    let node_refs: Vec<Arc<RwLock<BoingNode>>> =
        nodes_and_rx.iter().map(|(nr, _)| nr.clone()).collect();

    for (node_ref, rx) in nodes_and_rx {
        let sync_ref = node_ref.clone();
        let p2p = node_ref.read().await.p2p.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(BLOCK_TIME_SECS));
            loop {
                interval.tick().await;
                let peers = p2p.connected_peers().await;
                if let Some(peer) = peers.choose(&mut rand::rngs::OsRng) {
                    let h = sync_ref.read().await.chain.height();
                    let _ = p2p.request_block(*peer, BlockRequest::ByHeight(h + 1));
                }
            }
        });
        spawn_handlers(node_ref, rx);
    }

    for (i, nr) in node_refs.iter().enumerate() {
        let mut n = nr.write().await;
        let produced = n.produce_block_if_ready();
        if i != leader_idx {
            assert!(
                produced.is_none(),
                "non-leader index {i} must not produce a block"
            );
        }
    }

    let mut heights = vec![0u64; 4];
    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        for nr in &node_refs {
            let mut n = nr.write().await;
            let _ = n.produce_block_if_ready();
        }
        for (i, nr) in node_refs.iter().enumerate() {
            heights[i] = nr.read().await.chain.height();
        }
        if heights.iter().all(|&h| h >= 1) {
            break;
        }
    }

    assert!(
        heights.iter().all(|&h| h >= 1),
        "all validators should commit height >= 1 after quorum votes: {:?}",
        heights
    );

    let victim = &node_refs[0];
    let tip_before = victim.read().await.chain.height();
    let next_h = tip_before + 1;
    let real_leader = validators[(next_h as usize) % 4];
    let wrong = validators
        .iter()
        .copied()
        .find(|v| *v != real_leader)
        .unwrap();
    let parent = victim.read().await.chain.latest_hash();
    let parent_ts = victim.read().await.chain.tip_timestamp();
    let forged = boing_primitives::Block {
        header: boing_primitives::BlockHeader {
            parent_hash: parent,
            height: next_h,
            timestamp: parent_ts.saturating_add(1),
            proposer: wrong,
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
    let err = victim.write().await.handle_network_block(&forged);
    assert!(err.is_err(), "non-leader proposal must be rejected");
    assert_eq!(victim.read().await.chain.height(), tip_before);
}

#[test]
fn vrf_ecvrf_proofs_override_stub_leader() {
    use boing_consensus::LeaderElection;
    use boing_primitives::{leader_from_ecvrf_proofs, VrfProofGossip};

    let keys: Vec<SigningKey> = (1u8..=3)
        .map(|i| SigningKey::from_bytes(&[i; 32]))
        .collect();
    let validators: Vec<AccountId> = keys
        .iter()
        .map(|k| AccountId(k.verifying_key().to_bytes()))
        .collect();
    let mut node =
        BoingNode::with_validators(validators.clone(), validators[0], Some(keys[0].clone()));
    node.consensus.set_leader_election(LeaderElection::Vrf);
    let round = node.consensus.round();
    let stub_leader = node.consensus.leader(round);

    let mut proofs = Vec::new();
    for k in &keys {
        let g = VrfProofGossip::prove(round, k).unwrap();
        assert!(node.on_vrf_proof(g.clone()));
        proofs.push((g.validator, g.vrf));
    }
    assert!(node.consensus.has_full_vrf_proofs(round));
    let expected = leader_from_ecvrf_proofs(&validators, round, &proofs).unwrap();
    assert_eq!(node.consensus.leader(round), expected);
    // Full ECVRF set may or may not match the stub; either way election must be stable.
    let _ = stub_leader;
}
