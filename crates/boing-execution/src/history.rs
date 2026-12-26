//! Height-gated (versioned) execution rules.
//!
//! A live chain must replay from genesis with the current binary, so a rule change that alters state
//! roots is never applied retroactively: each historical rule set is kept as an *era* that starts at a
//! height, and blocks below the next era's start execute with it. New chains (and mainnet) start with
//! no history and run the current rules from genesis.

use boing_tokenomics::{FeeRemainder, NetworkFeePolicy};

/// Fee rule in force from `from_height` (inclusive) until the next era.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeeEra {
    pub from_height: u64,
    pub policy: NetworkFeePolicy,
    pub remainder: FeeRemainder,
}

/// Ordered list of historical rule eras for one network.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExecutionHistory {
    /// Network this history belongs to (chain id); a node refuses to apply it elsewhere.
    pub chain_id: u64,
    /// Sorted by `from_height`. Heights at/after `current_from` use the executor's configured policy.
    pub fee_eras: Vec<FeeEra>,
    /// First height executed with the current rules (no era applies at/after it).
    pub current_from: u64,
    /// First height at which a failed tx (nonce matched) is charged the failed-tx fee (security review
    /// #3). Below it a failed tx only consumes its nonce, as the network did historically.
    pub failed_tx_fee_from: u64,
    /// First height whose txs must carry v2 (chain-id) signatures (security review #2). Mempool
    /// admission rule only: block bodies carry no signatures, so this never changes execution.
    pub tx_v2_from: u64,
    /// First height whose blocks must carry one valid signature per transaction, checked by every
    /// importing node (security review #16). Below it blocks carry none (historical encoding).
    pub block_sigs_from: u64,
    /// First height at which an open-validator registration proof must be the chain-bound v2
    /// message (security review #14). Below it the v1 proof (and v2, when the chain id is known)
    /// is accepted.
    pub registration_proof_v2_from: u64,
    /// First height of the 2026-10-17 security-review rules (#6 sender-keyed name commitments, #9 no
    /// parallel batch touching the fee recipient, #10 open-validator registry cap, #11 no deregistering
    /// while jailed). Below it the network replays its historical behaviour.
    pub security_v4_from: u64,
    /// First height whose ledger is in base units (1 BOING = 10^18). At exactly this height, before
    /// the block's txs, every native amount in state is multiplied by 10^18 once (see
    /// [`boing_state::StateStore::redenominate`]). Below it amounts are whole BOING. `0` = base units
    /// from genesis (no migration).
    pub base_units_from: u64,
    /// First height of the native-value rules: contract calls (and batch call steps) may carry native
    /// BOING (`ContractCallWithValue`) and the `BALANCE` / `CALLVALUE` / `SELFBALANCE` /
    /// `NATIVE_TRANSFER` opcodes execute (and pass deploy QA). Below it those payloads fail and those
    /// bytes stay invalid bytecode, exactly as before. `0` = from genesis.
    pub native_value_from: u64,
    /// First height at which [`NetworkFeePolicy::execution_gas_fee_bps`] below 10_000 is honored
    /// (micro-fee / waive). Below it, execution gas is always charged at the full historical schedule
    /// so replay stays exact. `0` = honor policy BPS from genesis (new chains / local).
    pub micro_fees_from: u64,
    /// First height of the VM hardening rules (audit #61 items 3, 22, 23): runtime bytecode returned
    /// by init code is QA-checked before it is stored, memory expansion is charged gas, and the
    /// operand stack is capped at [`crate::interpreter::MAX_STACK_DEPTH`]. Below it the historical
    /// behaviour applies exactly. `0` = from genesis (new chains / mainnet).
    pub vm_hardening_from: u64,
    /// First height at which consensus-ordered equivocation slashing
    /// (`TransactionPayload::ReportEquivocation`, #125) executes. Below it such a tx fails (nonce
    /// consumed, like any failed tx) and the mempool refuses it, so nothing is slashed. `0` = from
    /// genesis (new chains / mainnet).
    pub equivocation_slash_from: u64,
    /// First height of the strict-jump rules (#147): a taken `JumpI` to an out-of-range destination
    /// faults (`InvalidJump`) instead of falling through, and an oversized `NATIVE_TRANSFER` amount
    /// fails with `NativeAmountExceedsU128` instead of `InsufficientBalance`. Below it the
    /// v0.1.21 behaviour applies exactly. `0` = from genesis.
    pub vm_jump_strict_from: u64,
    /// First height of canonical on-chain QA policy (v0.1.23): block execution uses the committed
    /// QA policy in state (protocol default + executed on-chain governance), not the node-local
    /// `--qa-registry` / `qa_pool_config.json` (those then only affect mempool admission); a deploy
    /// that QA scores Unsure goes to the committed (default: public, v0.1.24) QA pool, rejected only
    /// if the committed pool turns public membership off; undecided items expire on chain; in-contract `CREATE2`
    /// init code is capped at the registry's `max_bytecode_size`. `None` = never (mainnet / dev).
    pub qa_canonical_from: Option<u64>,
    /// First height of the up-front VM gas rule (internal review 2026-11, VM-2): a contract call,
    /// batch or deploy runs only if the sender holds the fee for its [`crate::vm::max_vm_gas`] (plus
    /// tip and native value); otherwise it fails before the VM runs. A tx that fails after VM work
    /// is charged the gas it consumed (at least the failed-tx gas), not only the transfer gas.
    /// `None` = never (testnet history); mainnet and new chains run it from genesis.
    pub vm_gas_upfront_from: Option<u64>,
    /// Interpreter gas budget of one contract call (and shared by all call steps of one batch) on
    /// this network, at every height. `None` = [`crate::vm::GAS_PER_CONTRACT_CALL`] (40M; testnet).
    /// Mainnet beta: 10M, which keeps the up-front VM fee check at 0.1 BOING under the micro fee
    /// while the heaviest DEX op (create + seed a pool) uses ~3.6M.
    pub contract_call_gas_limit: Option<u64>,
    /// First height at which native vesting txs (`VestingCreate` / `VestingClaim`) execute. Below it
    /// (and when `None`) they fail like any unknown-rule tx and the mempool refuses them. Mainnet
    /// and new chains: `Some(0)`; public testnet: `None` until an activation height is chosen.
    pub vesting_from: Option<u64>,
    /// First height at which native multisig txs (`MultisigCreate` / `MultisigPropose` /
    /// `MultisigApprove`) execute. `None` (every network for now, mainnet beta included) keeps them
    /// out until a release sets a height after its own review.
    pub multisig_from: Option<u64>,
    /// First height at which the QA v2 rules apply: the deploy blocklist also rejects code that
    /// starts with a blocklisted contract, scam patterns match only at instruction boundaries, and
    /// the default canonical QA pool needs validator-sized stake and 3 votes. `None` = never.
    pub qa_v2_from: Option<u64>,
    /// Bonded stake (whole BOING) needed to vote in the QA v2 default canonical pool on this
    /// network. `None` = [`boing_qa::CANONICAL_V2_MIN_VOTER_STAKE`] (the 10,000 BOING stake-set
    /// validator minimum). The public testnet uses its 100 BOING open-validator bond, since the
    /// faucet can't fund 10,000 and nobody there could review otherwise.
    pub qa_v2_min_voter_stake: Option<u128>,
    /// First height from which `ResolveSlashAppealBlsAggregate` (tx 33) always fails in
    /// execution (audit 2026-12-12): its aggregate is checked against BLS keys carried in the tx
    /// itself, with nothing binding them to the pinned resolvers, so a block producer could decide
    /// any appeal. Stays until an on-chain BLS key registry with proof of possession exists.
    /// `None` = tx 33 runs as before (dev chains with no history and blocks below the gate).
    pub bls_aggregate_resolve_refused_from: Option<u64>,
    /// First height from which a block is invalid unless every tx's nonce is exactly its sender's
    /// next nonce at that point in the block (block order, contiguous per sender) and the sender
    /// exists. Before it, such a tx was included as a failed receipt that paid no fee and consumed
    /// no nonce. `None` = old rule (dev chains with a history and blocks below the gate); no history
    /// (new chains) and mainnet: from genesis.
    pub strict_nonce_from: Option<u64>,
    /// Ordered execution, disjoint native multisig and contract identities, and v12 deposit protection.
    /// None preserves historical consensus until validators coordinate activation.
    pub execution_safety_from: Option<u64>,
    /// Staking reward pool (monthly payouts from the genesis staking reserve by validator uptime,
    /// `boing_tokenomics::reward_pool`). `None` = the block hook never runs.
    pub reward_pool: Option<boing_tokenomics::RewardPoolRule>,
}

impl ExecutionHistory {
    /// Fee era covering `height`, or `None` when the current rules apply.
    pub fn fee_era_at(&self, height: u64) -> Option<&FeeEra> {
        if height >= self.current_from {
            return None;
        }
        self.fee_eras.iter().rev().find(|e| e.from_height <= height)
    }

    pub fn failed_tx_fee_active(&self, height: u64) -> bool {
        height >= self.failed_tx_fee_from
    }

    pub fn security_v4_active(&self, height: u64) -> bool {
        height >= self.security_v4_from
    }

    pub fn native_value_active(&self, height: u64) -> bool {
        height >= self.native_value_from
    }

    /// Whether reduced `execution_gas_fee_bps` (micro / waive) applies at `height`.
    pub fn micro_fees_active(&self, height: u64) -> bool {
        height >= self.micro_fees_from
    }

    pub fn vm_hardening_active(&self, height: u64) -> bool {
        height >= self.vm_hardening_from
    }

    pub fn equivocation_slash_active(&self, height: u64) -> bool {
        height >= self.equivocation_slash_from
    }

    pub fn vm_jump_strict_active(&self, height: u64) -> bool {
        height >= self.vm_jump_strict_from
    }

    pub fn vm_gas_upfront_active(&self, height: u64) -> bool {
        matches!(self.vm_gas_upfront_from, Some(f) if height >= f)
    }

    pub fn strict_nonce_active(&self, height: u64) -> bool {
        matches!(self.strict_nonce_from, Some(f) if height >= f)
    }

    pub fn vesting_active(&self, height: u64) -> bool {
        matches!(self.vesting_from, Some(f) if height >= f)
    }

    pub fn multisig_active(&self, height: u64) -> bool {
        matches!(self.multisig_from, Some(f) if height >= f)
    }

    pub fn bls_aggregate_resolve_refused(&self, height: u64) -> bool {
        matches!(self.bls_aggregate_resolve_refused_from, Some(f) if height >= f)
    }

    pub fn qa_v2_active(&self, height: u64) -> bool {
        matches!(self.qa_v2_from, Some(f) if height >= f)
    }

    /// Pool rule in force at `height`, if the hook runs there.
    pub fn reward_pool_at(&self, height: u64) -> Option<&boing_tokenomics::RewardPoolRule> {
        self.reward_pool.as_ref().filter(|r| height >= r.from)
    }

    pub fn qa_canonical_active(&self, height: u64) -> bool {
        matches!(self.qa_canonical_from, Some(f) if height >= f)
    }

    pub fn denomination_at(&self, height: u64) -> boing_primitives::Denomination {
        if height >= self.base_units_from {
            boing_primitives::Denomination::BaseUnits
        } else {
            boing_primitives::Denomination::WholeBoing
        }
    }
}
