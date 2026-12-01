//! Consensus v2 in the node (security review 2026-11, C1 / C2 / H1 / H3): four in-process
//! validators exchange `ConsensusMsgV2` messages by hand.
//!
//! * a block commits only with a commit certificate, and every validator appends the same block;
//! * a view change after an offline leader still commits, with an empty block if need be;
//! * block-sync imports a block only together with a commit certificate that verifies against the
//!   importer's validator set; a block alone, a forged certificate or a certificate for another
//!   block are refused.

use std::collections::HashMap;
use std::time::Duration;

use boing_node::block_validation::BlockValidationError;
use boing_node::chain::ChainState;
use boing_node::node::BoingNode;
use boing_node::persistence::Persistence;
use boing_primitives::{
    AccessList, Account, AccountId, AccountState, Block, ConsensusMsgV2, QuorumCert,
    SignedTransaction, Transaction, TransactionPayload, VotePhase, VoteV2,
};
use ed25519_dalek::SigningKey;

const FUNDS: u128 = 1_000_000 * boing_primitives::BASE_UNITS_PER_BOING;
const CHAIN: u64 = 4242;

fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i + 11; 32])
}

fn id(k: &SigningKey) -> AccountId {
    AccountId(k.verifying_key().to_bytes())
}

fn validator(keys: &[SigningKey], local: usize, genesis: &Block, user: AccountId) -> BoingNode {
    let validators: Vec<AccountId> = keys.iter().map(id).collect();
    let mut consensus = boing_consensus::ConsensusEngine::new(validators.clone());
    let _ = consensus.propose_and_commit(genesis.clone());
    consensus.sync_round(1);
    let mut state = boing_state::StateStore::new();
    for a in validators.iter().copied().chain(std::iter::once(user)) {
        state.insert(Account {
            id: a,
            state: AccountState {
                balance: FUNDS,
                ..Default::default()
            },
        });
    }
    let native_aggregates = state.compute_native_aggregates();
    let mut n = BoingNode {
        chain: ChainState::from_genesis(genesis.clone()),
        consensus,
        state,
        executor: boing_execution::BlockExecutor::new(),
        producer: boing_node::block_producer::BlockProducer::new(validators[local])
            .with_max_txs(100),
        vm: boing_execution::Vm::new(),
        scheduler: boing_execution::TransactionScheduler::new(),
        mempool: boing_node::mempool::Mempool::new(),
        p2p: boing_p2p::P2pNode::default(),
        dapp_registry: boing_node::dapp_registry::DappRegistry::new(),
        intent_pool: boing_node::intent_pool::IntentPool::new(),
        qa_pool: boing_node::node::pending_qa_pool_default(),
        persistence: None,
        receipts: HashMap::new(),
        native_aggregates,
        head_broadcast: None,
        validator_signing_key: Some(keys[local].clone()),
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
    n.enable_consensus_v2(1, CHAIN);
    n.capture_consensus_v2_outbox();
    n
}

fn transfer(k: &SigningKey, nonce: u64) -> SignedTransaction {
    let sender = id(k);
    let to = AccountId([0xee; 32]);
    SignedTransaction::new(
        Transaction {
            nonce,
            sender,
            payload: TransactionPayload::Transfer { to, amount: 1 },
            access_list: AccessList::new(vec![sender, to], vec![sender, to]),
        },
        k,
    )
}

struct Net {
    nodes: Vec<BoingNode>,
    /// Nodes that receive nothing (partitioned / offline).
    down: Vec<bool>,
}

impl Net {
    fn new(n: u8, persist_dir: Option<&std::path::Path>) -> (Self, SigningKey) {
        let keys: Vec<SigningKey> = (0..n).map(key).collect();
        let user = key(99);
        let genesis = ChainState::genesis(id(&keys[0]));
        let nodes = (0..n as usize)
            .map(|i| {
                let mut v = validator(&keys, i, &genesis, id(&user));
                if let Some(d) = persist_dir {
                    v.persistence = Some(Persistence::new(d.join(format!("n{i}"))));
                }
                v
            })
            .collect();
        (
            Self {
                nodes,
                down: vec![false; n as usize],
            },
            user,
        )
    }

    fn leader(&self, height: u64, view: u64) -> usize {
        use boing_consensus::BftMembership;
        let m = self.nodes[0].consensus.v2_membership();
        let l = m.leader(height, view);
        self.nodes
            .iter()
            .position(|n| n.producer.proposer() == l)
            .unwrap()
    }

    /// Deliver every outgoing message to every other live node until the network is quiet.
    fn flood(&mut self) {
        for _ in 0..64 {
            let mut msgs: Vec<(usize, ConsensusMsgV2)> = Vec::new();
            for (i, n) in self.nodes.iter_mut().enumerate() {
                if !self.down[i] {
                    msgs.extend(n.take_consensus_v2_outbox().into_iter().map(|m| (i, m)));
                } else {
                    n.take_consensus_v2_outbox();
                }
            }
            if msgs.is_empty() {
                return;
            }
            for (from, m) in msgs {
                for (i, n) in self.nodes.iter_mut().enumerate() {
                    if i != from && !self.down[i] {
                        n.on_consensus_v2_message(m.clone());
                    }
                }
            }
        }
        panic!("network did not quiesce");
    }

    fn submit_everywhere(&mut self, tx: &SignedTransaction) {
        for n in &mut self.nodes {
            n.submit_transaction(tx.clone()).expect("tx admitted");
        }
    }
}

#[test]
fn four_validators_commit_with_certificate() {
    let (mut net, user) = Net::new(4, None);
    for height in 1..=3u64 {
        net.submit_everywhere(&transfer(&user, height - 1));
        let l = net.leader(height, 0);
        assert!(net.nodes[l].consensus_v2_tick().is_none(), "needs votes");
        net.flood();
        let tip = net.nodes[0].chain.latest_hash();
        for n in &net.nodes {
            assert_eq!(n.chain.height(), height);
            assert_eq!(n.chain.latest_hash(), tip);
            assert!(
                n.mempool.is_empty(),
                "committed tx pruned from every mempool"
            );
        }
    }
}

#[test]
fn offline_leader_view_change_commits() {
    let (mut net, user) = Net::new(4, None);
    net.submit_everywhere(&transfer(&user, 0));
    let l0 = net.leader(1, 0);
    net.down[l0] = true;
    for n in &mut net.nodes {
        n.v2.base_timeout = Duration::ZERO;
    }
    // Ticks: first arms the timer, second fires the timeout; the view-1 leader then proposes.
    for _ in 0..4 {
        for i in 0..4 {
            if !net.down[i] {
                net.nodes[i].consensus_v2_tick();
            }
        }
        net.flood();
    }
    let live: Vec<usize> = (0..4).filter(|&i| i != l0).collect();
    let tip = net.nodes[live[0]].chain.latest_hash();
    for &i in &live {
        assert_eq!(net.nodes[i].chain.height(), 1, "node {i}");
        assert_eq!(net.nodes[i].chain.latest_hash(), tip);
    }
    assert_eq!(net.nodes[l0].chain.height(), 0);
}

#[test]
fn sync_requires_a_valid_commit_certificate() {
    let dir = std::env::temp_dir().join(format!("boing-v2-sync-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (mut net, user) = Net::new(4, Some(&dir));
    // Node 3 is partitioned while the others commit height 1.
    let lag = 3;
    net.down[lag] = true;
    net.submit_everywhere(&transfer(&user, 0));
    let l = net.leader(1, 0);
    assert_ne!(l, lag);
    net.nodes[l].consensus_v2_tick();
    net.flood();
    assert_eq!(net.nodes[0].chain.height(), 1);
    let block = net.nodes[0].chain.get_block_by_height(1).unwrap();
    let cert = net.nodes[0].commit_cert(1).expect("certificate persisted");
    assert_eq!(cert.phase, VotePhase::Commit);
    assert_eq!(cert.block_hash, block.hash());

    let lagging = &mut net.nodes[lag];
    // The legacy catch-up path refuses v2 heights outright.
    assert!(matches!(
        lagging.import_network_block_catchup(&block),
        Err(BlockValidationError::MissingCommitCert)
    ));
    // A block alone is held, not imported.
    assert_eq!(lagging.on_synced_block_v2(block.clone()).unwrap(), None);
    assert_eq!(lagging.chain.height(), 0);
    // A certificate signed by keys outside the validator set is refused.
    let outsiders: Vec<SigningKey> = (50..54).map(key).collect();
    let votes: Vec<VoteV2> = outsiders
        .iter()
        .map(|k| VoteV2::sign(CHAIN, 1, 0, VotePhase::Commit, block.hash(), k))
        .collect();
    let forged = QuorumCert::from_votes(votes.iter()).unwrap();
    assert!(lagging.on_synced_commit_cert(forged).is_err());
    assert_eq!(lagging.chain.height(), 0);
    // A genuine certificate for a different block is refused too.
    let mut other = cert.clone();
    other.block_hash = boing_primitives::Hash([7; 32]);
    assert!(lagging.on_synced_commit_cert(other).is_err());
    assert_eq!(lagging.chain.height(), 0);
    // The real certificate imports the held block (re-delivered after the mismatch cleared it).
    assert_eq!(lagging.on_synced_block_v2(block.clone()).unwrap(), None);
    assert_eq!(lagging.on_synced_commit_cert(cert).unwrap(), Some(1));
    assert_eq!(lagging.chain.latest_hash(), block.hash());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn legacy_paths_are_closed_at_v2_heights() {
    let (mut net, user) = Net::new(4, None);
    net.submit_everywhere(&transfer(&user, 0));
    let l = net.leader(1, 0);
    // The legacy producer path now runs the v2 tick (no legacy block gossip).
    net.nodes[l].produce_block_if_ready();
    let out = net.nodes[l].take_consensus_v2_outbox();
    let proposal = out
        .iter()
        .find_map(|m| match m {
            ConsensusMsgV2::Proposal(p) => Some(p.block.clone()),
            _ => None,
        })
        .expect("v2 proposal");
    // A bare block on the legacy gossip path is refused.
    let other = (l + 1) % 4;
    assert!(net.nodes[other].handle_network_block(&proposal).is_err());
    // Legacy votes decide nothing.
    let v = boing_primitives::ConsensusVote::sign(1, proposal.hash(), &key(0));
    assert!(net.nodes[other].on_consensus_vote(v).is_none());
}

/// H1 regression: a validator that prepare-voted the view-0 proposal and then votes for a
/// different block in view 1 is honest. Nobody reports it (the legacy `(round, hash)` votes made
/// this valid equivocation evidence, and the node even queued a slash against itself).
#[test]
fn revote_after_view_change_is_not_reported() {
    let (mut net, user) = Net::new(4, None);
    net.submit_everywhere(&transfer(&user, 0));
    let l0 = net.leader(1, 0);
    let x = (l0 + 1) % 4;
    net.nodes[l0].consensus_v2_tick();
    // Only `x` sees the view-0 proposal (and votes for it); everything else is lost.
    for m in net.nodes[l0].take_consensus_v2_outbox() {
        net.nodes[x].on_consensus_v2_message(m);
    }
    let x_out = net.nodes[x].take_consensus_v2_outbox();
    assert!(x_out
        .iter()
        .any(|m| matches!(m, ConsensusMsgV2::Vote(v) if v.view == 0)));
    net.down[l0] = true;
    for n in &mut net.nodes {
        n.v2.base_timeout = Duration::ZERO;
    }
    for _ in 0..4 {
        for i in 0..4 {
            if !net.down[i] {
                net.nodes[i].consensus_v2_tick();
            }
        }
        net.flood();
    }
    for i in (0..4).filter(|&i| i != l0) {
        let n = &net.nodes[i];
        assert_eq!(n.chain.height(), 1, "node {i}");
        assert!(n.mempool.is_empty(), "node {i} queued a report");
        let block = n.chain.get_block_by_height(1).unwrap();
        assert!(!block.transactions.iter().any(|t| matches!(
            t.payload,
            TransactionPayload::ReportEquivocationV2 { .. }
                | TransactionPayload::ReportEquivocation { .. }
        )));
    }
}
