//! Boing CLI — init, dev, deploy for dApp development.

use std::path::PathBuf;

use clap::{CommandFactory, Parser, Subcommand};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

mod bridge;
mod deploy;
mod dev;
mod iface;
mod init;
mod items;
mod metrics_register;
mod name;
mod pool;
mod qa_apply;
mod router;
mod secrets;
mod token;
mod validator;
mod vesting;

#[derive(Parser)]
#[command(name = "boing")]
#[command(about = "Boing SDK — build dApps on Boing Network")]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Commands,

    /// RPC URL (default: http://127.0.0.1:8545)
    #[arg(long, global = true, default_value = "http://127.0.0.1:8545")]
    rpc_url: String,

    /// Chain id to sign for (v2 chain-bound signatures). Default: the chain id the node advertises in
    /// `boing_health.tx_signing`; legacy signing when the node advertises none.
    #[arg(long, global = true)]
    chain_id: Option<u64>,

    /// Sign with the legacy (pre-chain-id) format. Testing only: nodes reject it after activation.
    #[arg(long, global = true)]
    legacy_signing: bool,
}

/// Chain id the node advertises for v2 signing (`None` if unreachable or not supported).
async fn node_signing_chain_id(rpc_url: &str) -> Option<u64> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .build()
        .ok()?;
    let v: serde_json::Value = client
        .post(rpc_url)
        .json(&serde_json::json!({"jsonrpc":"2.0","id":1,"method":"boing_health","params":[]}))
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    let ts = v.get("result")?.get("tx_signing")?;
    if ts.get("v2_supported")?.as_bool()? {
        ts.get("chain_id")?.as_u64()
    } else {
        None
    }
}

#[derive(Subcommand)]
enum Commands {
    /// Scaffold a new dApp project
    Init {
        /// Project name (default: my-boing-dapp)
        name: Option<String>,
        /// Output directory (default: `./NAME` where NAME is the project name)
        #[arg(short, long)]
        output: Option<String>,
    },
    /// Start local dev chain
    Dev {
        /// RPC port
        #[arg(long, default_value = "8545")]
        port: u16,
    },
    /// Deploy contract bytecode to the network (`ContractDeployWithPurpose`)
    Deploy {
        /// Path to bytecode file (`.hex` / `.bin`) or a project directory containing one
        #[arg(default_value = ".")]
        path: String,
        /// Purpose category declared for QA (default: dapp)
        #[arg(long, default_value = "dapp")]
        purpose: String,
        #[command(flatten)]
        signer: SignerArgs,
    },
    /// Register contract for success-based incentives
    #[command(subcommand)]
    Metrics(MetricsCommands),
    /// Operator QA: apply registry / pool config to a node
    #[command(subcommand)]
    Qa(QaCommands),
    /// Boing-native fungible token: deploy / mint / transfer / balance (reference template)
    #[command(subcommand)]
    Token(TokenCommands),
    /// Boing-native multi-token (shared item types, ERC-1155-style): deploy / mint / transfer / balance
    #[command(subcommand)]
    Items(ItemsCommands),
    /// Boing-native constant-product AMM pool: create / add / remove / swap / quote / reserves
    #[command(subcommand)]
    Pool(PoolCommands),
    /// Open validator set: register / deregister / unjail / status
    #[command(subcommand)]
    Validator(ValidatorCommands),
    /// Name registry (label.boing): resolve / reverse / check / claim / renew / transfer / ...
    #[command(subcommand)]
    Name(NameCommands),
    /// Native vesting: show / create (locks BOING, cannot be undone) / claim
    #[command(subcommand)]
    Vesting(VestingCommands),
    /// Boing ↔ Base bridge: status / set-attestor (register the validator's claim-signing key)
    #[command(subcommand)]
    Bridge(BridgeCommands),
    /// Interface registry: publish a contract interface JSON (hash + URI) as its deployer
    #[command(subcommand)]
    Iface(IfaceCommands),
    /// Generate shell completion script (bash, zsh, fish, powershell)
    Completions {
        /// Shell: bash, zsh, fish, powershell, elvish
        #[arg(value_enum)]
        shell: clap_complete::Shell,
    },
}

#[derive(Subcommand)]
enum IfaceCommands {
    /// Deploy the interface registry (CREATE2, salt BOING_INTERFACE_REGISTRY_V1, or _V2 with --v2)
    Deploy {
        #[command(flatten)]
        signer: SignerArgs,
        /// Deploy registry v2 (hashed storage keys; needs the Blake3 opcode, testnet block 260,000)
        #[arg(long)]
        v2: bool,
    },
    /// Print interface registry bytecode hex
    Bytecode {
        /// Print registry v2
        #[arg(long)]
        v2: bool,
    },
    /// Deploy the interface blob store (built-in hosting, CREATE2 salt BOING_IFACE_BLOB_STORE_V1)
    DeployBlobStore {
        #[command(flatten)]
        signer: SignerArgs,
    },
    /// Print interface blob store bytecode hex
    BlobStoreBytecode,
    /// Validate an interface JSON file and print its BLAKE3 hash
    Hash { file: String },
    /// Show the published interface for a contract
    Get {
        contract: String,
        /// Registry AccountId (default: public testnet registry)
        #[arg(long)]
        registry: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Claim the contract (if unclaimed) and record the interface JSON hash + URI
    Publish {
        contract: String,
        /// Local copy of the interface JSON (hashed exactly as served at --uri)
        #[arg(long)]
        file: String,
        /// Stable URL where the same JSON bytes are served (max 192 bytes)
        #[arg(long)]
        uri: String,
        #[arg(long)]
        registry: Option<String>,
        #[command(flatten)]
        signer: SignerArgs,
    },
}

#[derive(Subcommand)]
enum MetricsCommands {
    /// Register contract for dApp incentive tracking
    Register {
        /// Contract account ID (hex)
        #[arg(long)]
        contract: String,
        /// dApp owner account ID (hex)
        #[arg(long)]
        owner: String,
    },
}

#[derive(clap::Args)]
struct SignerArgs {
    /// 32-byte Ed25519 secret seed hex (default: BOING_SECRET_HEX). Prefer `--secret-file` /
    /// `@path` / `-` (stdin) so the seed is not visible in process listings.
    #[arg(long)]
    secret_hex: Option<String>,
    /// Read the seed hex from a file (first non-comment line). Env: `BOING_SECRET_FILE`.
    #[arg(long)]
    secret_file: Option<String>,
    /// Override sender nonce (default: fetched via boing_getAccount)
    #[arg(long)]
    nonce: Option<u64>,
    /// Print signed transaction hex instead of submitting
    #[arg(long)]
    dry_run: bool,
}

#[derive(Subcommand)]
enum TokenCommands {
    /// Deploy the reference fungible template (purpose `token`), optionally minting a fixed supply
    Deploy {
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        symbol: Option<String>,
        /// Fixed supply minted inside the deploy transaction (u128 base units); the deployer is admin either way
        #[arg(long)]
        initial_supply: Option<u128>,
        /// Recipient of the initial supply (default: deployer)
        #[arg(long)]
        mint_to: Option<String>,
        /// Template version: v4 (default; rejected calls fail the tx), v5 (hashed keys; needs the Blake3 opcode) or v2 (v1 and v3 retired)
        #[arg(long, default_value = "v4")]
        version: token::TokenVersion,
        #[command(flatten)]
        signer: SignerArgs,
    },
    /// One-time `mint_first` (admin only; fixed supply)
    Mint {
        #[arg(long)]
        token: String,
        #[arg(long)]
        to: Option<String>,
        #[arg(long)]
        amount: u128,
        #[command(flatten)]
        signer: SignerArgs,
    },
    /// Transfer tokens from the signer to `--to`
    Transfer {
        #[arg(long)]
        token: String,
        #[arg(long)]
        to: String,
        #[arg(long)]
        amount: u128,
        #[command(flatten)]
        signer: SignerArgs,
    },
    /// Read a holder's balance (boing_getContractStorage)
    Balance {
        #[arg(long)]
        token: String,
        #[arg(long)]
        holder: String,
    },
    /// v2+: approve `--spender` to pull up to `--amount` (overwrites)
    Approve {
        #[arg(long)]
        token: String,
        #[arg(long)]
        spender: String,
        #[arg(long)]
        amount: u128,
        #[command(flatten)]
        signer: SignerArgs,
    },
    /// v2+: read allowance[owner][spender] (pass --version v3 / v5 for those tokens; v2 and v4 share keys)
    Allowance {
        #[arg(long)]
        token: String,
        #[arg(long)]
        owner: String,
        #[arg(long)]
        spender: String,
        /// Token template version; v3 and v5 store allowances under Blake3 keys
        #[arg(long, default_value = "v2")]
        version: token::TokenVersion,
    },
    /// Print the reference fungible template bytecode hex
    Bytecode {
        #[arg(long, default_value = "v4")]
        version: token::TokenVersion,
    },
}
#[derive(Subcommand)]
enum ItemsCommands {
    /// Deploy the reference multi-token template (purpose `nft`; admin = deployer)
    Deploy {
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        symbol: Option<String>,
        /// Deploy the soulbound variant: items can't be transferred; holders or the admin can burn
        #[arg(long)]
        soulbound: bool,
        #[command(flatten)]
        signer: SignerArgs,
    },
    /// Soulbound items only: burn `--amount` of `--item` held by `--from` (default: signer).
    /// The holder can discard; the admin can revoke.
    Burn {
        #[arg(long)]
        contract: String,
        #[arg(long)]
        from: Option<String>,
        #[arg(long)]
        item: u64,
        #[arg(long)]
        amount: u128,
        #[command(flatten)]
        signer: SignerArgs,
    },
    /// Admin: mint `--amount` of item `--item` to `--to` (default: signer)
    Mint {
        #[arg(long)]
        contract: String,
        #[arg(long)]
        to: Option<String>,
        #[arg(long)]
        item: u64,
        #[arg(long)]
        amount: u128,
        #[command(flatten)]
        signer: SignerArgs,
    },
    /// Admin: mint several items in one tx, `--entries 1:10,2:5` (max 16)
    MintBatch {
        #[arg(long)]
        contract: String,
        #[arg(long)]
        to: Option<String>,
        #[arg(long)]
        entries: String,
        #[command(flatten)]
        signer: SignerArgs,
    },
    /// Transfer `--amount` of item `--item` from the signer to `--to`
    Transfer {
        #[arg(long)]
        contract: String,
        #[arg(long)]
        to: String,
        #[arg(long)]
        item: u64,
        #[arg(long)]
        amount: u128,
        #[command(flatten)]
        signer: SignerArgs,
    },
    /// Admin: set the type-level 32-byte metadata hash for `--item`
    SetMetadata {
        #[arg(long)]
        contract: String,
        #[arg(long)]
        item: u64,
        #[arg(long)]
        hash: String,
        #[command(flatten)]
        signer: SignerArgs,
    },
    /// Admin: hand mint rights to `--new-admin`
    TransferAdmin {
        #[arg(long)]
        contract: String,
        #[arg(long)]
        new_admin: String,
        #[command(flatten)]
        signer: SignerArgs,
    },
    /// Read balance[item][holder] (boing_getContractStorage)
    Balance {
        #[arg(long)]
        contract: String,
        #[arg(long)]
        holder: String,
        #[arg(long)]
        item: u64,
    },
    /// Read admin, and supply + metadata hash for `--item`
    Info {
        #[arg(long)]
        contract: String,
        #[arg(long)]
        item: Option<u64>,
    },
    /// Print the pinned deploy payload hex (`--runtime` for the installed runtime)
    Bytecode {
        #[arg(long)]
        runtime: bool,
        /// The soulbound items variant
        #[arg(long)]
        soulbound: bool,
    },
}
#[derive(Subcommand)]
enum PoolCommands {
    /// Deploy a native CP pool template (purpose `dapp`); optionally set tokens / fee admin / fee
    Create {
        /// Template version for new deploys: v8..v10 only (v1..v7 retired: ledger-only fake-deposit drain)
        #[arg(long, default_value = "v8")]
        version: pool::PoolVersion,
        /// Reference-token contract for side A (token-hook versions v2, v4..v8; required for v8)
        #[arg(long)]
        token_a: Option<String>,
        /// Reference-token contract for side B
        #[arg(long)]
        token_b: Option<String>,
        /// Swap fee in bps, 1..=10000 (v3..v8; default 30 set on first add-liquidity)
        #[arg(long)]
        fee_bps: Option<u128>,
        /// Fee admin allowed to change the fee after liquidity exists (v6..v8)
        #[arg(long)]
        fee_admin: Option<String>,
        #[command(flatten)]
        signer: SignerArgs,
    },
    /// add_liquidity (v8 pulls tokens after auto-approve; v1..v7 ledger-only); checks expected LP against --min-liquidity first
    AddLiquidity {
        #[arg(long)]
        pool: String,
        #[arg(long)]
        amount_a: u128,
        #[arg(long)]
        amount_b: u128,
        /// Minimum LP to receive. Custody pools default to the online quote and require a positive value offline.
        #[arg(long)]
        min_liquidity: Option<u128>,
        #[arg(long, default_value = "v8")]
        version: pool::PoolVersion,
        /// v8: token ids (default: read from the pool; required offline)
        #[arg(long)]
        token_a: Option<String>,
        #[arg(long)]
        token_b: Option<String>,
        /// v8: skip the automatic exact-amount approve tx(s) (approve yourself first)
        #[arg(long)]
        no_approve: bool,
        /// v8: deadline block height (0 = none)
        #[arg(long, default_value = "0")]
        deadline_height: u64,
        #[command(flatten)]
        signer: SignerArgs,
    },
    /// remove_liquidity: burn LP pro-rata with min_a / min_b slippage guards
    RemoveLiquidity {
        #[arg(long)]
        pool: String,
        #[arg(long, default_value = "v8")]
        version: pool::PoolVersion,
        /// LP amount to burn
        #[arg(long)]
        liquidity: u128,
        #[arg(long)]
        min_a: Option<u128>,
        #[arg(long)]
        min_b: Option<u128>,
        /// Slippage used to derive min_a / min_b from the pro-rata quote when not given
        #[arg(long, default_value = "50")]
        slippage_bps: u128,
        /// Extra account ids for the access list (repeatable)
        #[arg(long = "access-account")]
        access_accounts: Vec<String>,
        /// v8: token ids (default: read from the pool; required offline)
        #[arg(long)]
        token_a: Option<String>,
        #[arg(long)]
        token_b: Option<String>,
        /// v8: skip the automatic exact-amount approve tx(s) (approve yourself first)
        #[arg(long)]
        no_approve: bool,
        /// v8: deadline block height (0 = none)
        #[arg(long, default_value = "0")]
        deadline_height: u64,
        #[command(flatten)]
        signer: SignerArgs,
    },
    /// swap with on-chain min_out (derived from a live quote and --slippage-bps unless --min-out)
    Swap {
        #[arg(long)]
        pool: String,
        #[arg(long, default_value = "v8")]
        version: pool::PoolVersion,
        /// a-to-b or b-to-a
        #[arg(long)]
        direction: String,
        #[arg(long)]
        amount_in: u128,
        #[arg(long)]
        min_out: Option<u128>,
        #[arg(long, default_value = "50")]
        slippage_bps: u128,
        /// Recipient of token payout (swap_to, v5..v8)
        #[arg(long)]
        to: Option<String>,
        #[arg(long = "access-account")]
        access_accounts: Vec<String>,
        /// v8: token ids (default: read from the pool; required offline)
        #[arg(long)]
        token_a: Option<String>,
        #[arg(long)]
        token_b: Option<String>,
        /// v8: skip the automatic exact-amount approve tx(s) (approve yourself first)
        #[arg(long)]
        no_approve: bool,
        /// v8: deadline block height (0 = none)
        #[arg(long, default_value = "0")]
        deadline_height: u64,
        #[command(flatten)]
        signer: SignerArgs,
    },
    /// Quote amount_out for a swap from live reserves and fee (read-only)
    Quote {
        #[arg(long)]
        pool: String,
        #[arg(long, default_value = "v8")]
        version: pool::PoolVersion,
        #[arg(long)]
        direction: String,
        #[arg(long)]
        amount_in: u128,
        #[arg(long, default_value = "50")]
        slippage_bps: u128,
    },
    /// Reserves, total LP, fee, token ids, and optionally a holder's LP balance (read-only)
    Reserves {
        #[arg(long)]
        pool: String,
        #[arg(long, default_value = "v8")]
        version: pool::PoolVersion,
        #[arg(long)]
        holder: Option<String>,
    },
    /// Print pool template bytecode hex
    Bytecode {
        #[arg(long, default_value = "v8")]
        version: pool::PoolVersion,
    },
    /// Deploy the custody router v1 (pulls swap input from the signer via transfer_from)
    RouterDeploy {
        #[command(flatten)]
        signer: SignerArgs,
    },
    /// Print custody router bytecode hex
    RouterBytecode,
    /// Exact-input swap through 1..=4 v8/v9 pools via the custody router (intermediate hops need v9)
    Route {
        #[arg(long)]
        router: String,
        /// Hop as POOL:DIRECTION (tokens read from the pool) or POOL:DIRECTION:TOKEN_A:TOKEN_B (offline); repeat in order
        #[arg(long = "hop", required = true)]
        hops: Vec<String>,
        #[arg(long)]
        amount_in: u128,
        /// Final min_out (default: chained live quote minus --slippage-bps)
        #[arg(long)]
        min_out: Option<u128>,
        #[arg(long, default_value = "50")]
        slippage_bps: u128,
        /// Recipient of the final output (default: signer)
        #[arg(long)]
        to: Option<String>,
        #[arg(long = "access-account")]
        access_accounts: Vec<String>,
        /// Skip the automatic exact-amount approve of the router
        #[arg(long)]
        no_approve: bool,
        /// Deadline block height (0 = none)
        #[arg(long, default_value = "0")]
        deadline_height: u64,
        #[command(flatten)]
        signer: SignerArgs,
    },
}
#[derive(clap::Args)]
struct ValidatorSignerArgs {
    /// Owner (bond payer) secret seed hex (default: BOING_SECRET_HEX; falls back to the node key)
    #[arg(long)]
    secret_hex: Option<String>,
    /// Owner seed file (`BOING_SECRET_FILE`); prefer over `--secret-hex` in argv
    #[arg(long)]
    secret_file: Option<String>,
    /// Node consensus secret seed hex (default: BOING_VALIDATOR_KEY)
    #[arg(long)]
    node_key_hex: Option<String>,
    /// Node seed file (`BOING_VALIDATOR_KEY_FILE`)
    #[arg(long)]
    node_key_file: Option<String>,
    /// Override owner nonce (default: fetched via boing_getAccount)
    #[arg(long)]
    nonce: Option<u64>,
    /// Print signed transaction hex instead of submitting
    #[arg(long)]
    dry_run: bool,
}

#[derive(clap::Args)]
struct NameSignerArgs {
    /// Signer secret seed hex (default: BOING_SECRET_HEX). Never printed.
    #[arg(long)]
    secret_hex: Option<String>,
    /// Signer seed file (`BOING_SECRET_FILE`)
    #[arg(long)]
    secret_file: Option<String>,
    /// Override the first nonce (default: fetched via boing_getAccount)
    #[arg(long)]
    nonce: Option<u64>,
    /// Show the plan and print the signed (first) transaction instead of submitting
    #[arg(long)]
    dry_run: bool,
}

#[derive(Subcommand)]
enum BridgeCommands {
    /// Activation, escrow, claim limits and today's usage, and the key that signs for each validator
    Status,
    /// Register the signer's bridge attestor key (tx 50). Sign with the validator's consensus key
    /// (`--secret-file <validator key file>`); afterwards only the attestor key signs its claims.
    /// Passing the validator's own public key goes back to the default.
    SetAttestor {
        /// Attestor Ed25519 public key (32-byte hex)
        #[arg(long)]
        attestor: String,
        #[command(flatten)]
        signer: NameSignerArgs,
    },
}

#[derive(Subcommand)]
enum VestingCommands {
    /// Show a schedule: amounts unlocked / claimed / locked and the next unlock time
    Show { id: u64 },
    /// Lock BOING from the signer into a new schedule for --to. Nobody can cancel it afterwards.
    Create {
        /// Beneficiary account (32-byte hex); only it can claim
        #[arg(long)]
        to: String,
        /// Amount in BOING (decimal, e.g. 360000 or 1.5)
        #[arg(long)]
        amount: String,
        /// First unlock: unix seconds or YYYY-MM-DD (00:00 UTC)
        #[arg(long)]
        first_unlock: String,
        /// Number of equal steps (36 = 36 monthly payments)
        #[arg(long)]
        steps: u32,
        /// Seconds between steps (default: one average month, 2629746 s)
        #[arg(long)]
        period_secs: Option<u64>,
        #[command(flatten)]
        signer: NameSignerArgs,
    },
    /// Release everything unlocked so far to the signer (must be the beneficiary)
    Claim {
        id: u64,
        #[command(flatten)]
        signer: NameSignerArgs,
    },
}

#[derive(Subcommand)]
enum NameCommands {
    /// Resolve a name to its target address (active names only)
    Resolve {
        name: String,
        #[arg(long)]
        json: bool,
    },
    /// Verified primary name of an address
    Reverse {
        address: String,
        #[arg(long)]
        json: bool,
    },
    /// Full info: validity, availability, rent, record, registry params
    Info { name: String },
    /// Availability and yearly rent for up to 25 names
    Check {
        #[arg(required = true)]
        names: Vec<String>,
    },
    /// Names owned by an address
    Owned { address: String },
    /// Commit, wait, then register a name (rent is burned); optionally set it as your primary name
    Claim {
        name: String,
        /// Address the name resolves to (default: the signer)
        #[arg(long)]
        target: Option<String>,
        #[arg(long, default_value_t = 1)]
        years: u8,
        /// Also set it as the signer's primary (reverse) name
        #[arg(long)]
        primary: bool,
        #[command(flatten)]
        signer: NameSignerArgs,
    },
    /// Extend a name you own (also during the grace period)
    Renew {
        name: String,
        #[arg(long, default_value_t = 1)]
        years: u8,
        #[command(flatten)]
        signer: NameSignerArgs,
    },
    /// Give a name to another owner (its target is kept)
    Transfer {
        name: String,
        to: String,
        #[command(flatten)]
        signer: NameSignerArgs,
    },
    /// Point a name you own at another address
    SetTarget {
        name: String,
        target: String,
        #[command(flatten)]
        signer: NameSignerArgs,
    },
    /// Set (or with --clear remove) your primary name; it must resolve to you
    SetPrimary {
        name: Option<String>,
        #[arg(long)]
        clear: bool,
        #[command(flatten)]
        signer: NameSignerArgs,
    },
    /// Give up a name early (no refund)
    Release {
        name: String,
        #[command(flatten)]
        signer: NameSignerArgs,
    },
}

fn name_signer(s: &NameSignerArgs) -> anyhow::Result<ed25519_dalek::SigningKey> {
    token::resolve_signing_key(s.secret_hex.clone(), s.secret_file.clone())
}

#[derive(Subcommand)]
enum ValidatorCommands {
    /// Register the node key as an open validator (locks the bond; joins at the next epoch)
    Register {
        #[command(flatten)]
        signer: ValidatorSignerArgs,
    },
    /// Leave the set; the bond becomes claimable with ClaimUnbond after the delay
    Deregister {
        /// Node id hex (default: derived from the node key)
        #[arg(long)]
        node: Option<String>,
        #[command(flatten)]
        signer: ValidatorSignerArgs,
    },
    /// Request re-admission after a liveness jail (after the cooldown)
    Unjail {
        #[arg(long)]
        node: Option<String>,
        #[command(flatten)]
        signer: ValidatorSignerArgs,
    },
    /// Claim a matured bond/unbond back to the owner's balance (ClaimUnbond, after the deregister delay)
    ClaimUnbond {
        #[command(flatten)]
        signer: ValidatorSignerArgs,
    },
    /// Show validators with status, uptime, missed proposals and bond (boing_getValidators)
    Status {
        /// Only this node id
        #[arg(long)]
        node: Option<String>,
        /// Raw JSON
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum QaCommands {
    /// Push `qa_registry.json` and `qa_pool_config.json` via RPC (operator-only: the node rejects it unless BOING_OPERATOR_RPC_TOKEN is set and X-Boing-Operator matches)
    Apply {
        /// Path to QA registry JSON
        #[arg(long)]
        registry: PathBuf,
        /// Path to QA pool governance JSON
        #[arg(long)]
        pool: PathBuf,
        /// Operator shared secret (default: BOING_OPERATOR_RPC_TOKEN). Prefer `--operator-token-file`.
        #[arg(long)]
        operator_token: Option<String>,
        /// Read operator token from a file (`BOING_OPERATOR_RPC_TOKEN_FILE`)
        #[arg(long)]
        operator_token_file: Option<String>,
    },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::new(
            std::env::var("RUST_LOG").unwrap_or_else(|_| "info".into()),
        ))
        .with(tracing_subscriber::fmt::layer())
        .init();

    let cli = Cli::parse();

    // Security review #2: sign with the chain-bound (v2) domain whenever the chain id is known.
    let needs_rpc = !matches!(cli.command, Commands::Init { .. } | Commands::Dev { .. });
    let sign_chain = if cli.legacy_signing {
        None
    } else if cli.chain_id.is_some() {
        cli.chain_id
    } else if needs_rpc {
        node_signing_chain_id(&cli.rpc_url).await
    } else {
        None
    };
    boing_primitives::set_default_signing_chain_id(sign_chain);

    let result = match cli.command {
        Commands::Init { name, output } => init::run(name, output),
        Commands::Dev { port } => dev::run(port).await,
        Commands::Deploy {
            path,
            purpose,
            signer,
        } => {
            deploy::run(
                &cli.rpc_url,
                &path,
                signer.secret_hex,
                signer.secret_file,
                purpose,
                signer.nonce,
                signer.dry_run,
            )
            .await
        }
        Commands::Metrics(MetricsCommands::Register { contract, owner }) => {
            metrics_register::run(&cli.rpc_url, &contract, &owner).await
        }
        Commands::Qa(QaCommands::Apply {
            registry,
            pool,
            operator_token,
            operator_token_file,
        }) => {
            let token = secrets::read_secret_string(
                operator_token,
                operator_token_file,
                "BOING_OPERATOR_RPC_TOKEN",
                "BOING_OPERATOR_RPC_TOKEN_FILE",
                "operator token",
            )
            .ok()
            .filter(|s| !s.trim().is_empty());
            qa_apply::run(&cli.rpc_url, &registry, &pool, token.as_deref()).await
        }
        Commands::Token(cmd) => match cmd {
            TokenCommands::Deploy {
                name,
                symbol,
                initial_supply,
                mint_to,
                version,
                signer,
            } => {
                token::deploy(
                    &cli.rpc_url,
                    signer.secret_hex,
                    signer.secret_file,
                    name,
                    symbol,
                    initial_supply,
                    mint_to,
                    signer.nonce,
                    signer.dry_run,
                    version,
                )
                .await
            }
            TokenCommands::Mint {
                token: t,
                to,
                amount,
                signer,
            } => {
                token::mint(
                    &cli.rpc_url,
                    token::TokenActionSigner {
                        secret: signer.secret_hex,
                        secret_file: signer.secret_file,
                        nonce: signer.nonce,
                        dry_run: signer.dry_run,
                    },
                    &t,
                    to,
                    amount,
                )
                .await
            }
            TokenCommands::Transfer {
                token: t,
                to,
                amount,
                signer,
            } => {
                token::transfer(
                    &cli.rpc_url,
                    token::TokenActionSigner {
                        secret: signer.secret_hex,
                        secret_file: signer.secret_file,
                        nonce: signer.nonce,
                        dry_run: signer.dry_run,
                    },
                    &t,
                    &to,
                    amount,
                )
                .await
            }
            TokenCommands::Balance { token: t, holder } => {
                token::balance(&cli.rpc_url, &t, &holder).await
            }
            TokenCommands::Approve {
                token: t,
                spender,
                amount,
                signer,
            } => {
                token::approve(
                    &cli.rpc_url,
                    token::TokenActionSigner {
                        secret: signer.secret_hex,
                        secret_file: signer.secret_file,
                        nonce: signer.nonce,
                        dry_run: signer.dry_run,
                    },
                    &t,
                    &spender,
                    amount,
                )
                .await
            }
            TokenCommands::Allowance {
                token: t,
                owner,
                spender,
                version,
            } => token::allowance(&cli.rpc_url, &t, &owner, &spender, version).await,
            TokenCommands::Bytecode { version } => {
                token::print_bytecode(version);
                Ok(())
            }
        },
        Commands::Items(cmd) => {
            let rpc_url = cli.rpc_url.as_str();
            match cmd {
                ItemsCommands::Deploy {
                    name,
                    symbol,
                    soulbound,
                    signer,
                } => {
                    items::deploy(
                        rpc_url,
                        signer.secret_hex,
                        signer.secret_file,
                        name,
                        symbol,
                        signer.nonce,
                        signer.dry_run,
                        soulbound,
                    )
                    .await
                }
                ItemsCommands::Burn {
                    contract,
                    from,
                    item,
                    amount,
                    signer,
                } => {
                    items::call(
                        rpc_url,
                        signer.secret_hex,
                        signer.secret_file,
                        &contract,
                        |me| {
                            let from = match from {
                                Some(s) => token::parse_account(&s)?,
                                None => *me,
                            };
                            items::burn_calldata(from, item, amount)
                        },
                        signer.nonce,
                        signer.dry_run,
                    )
                    .await
                }
                ItemsCommands::Mint {
                    contract,
                    to,
                    item,
                    amount,
                    signer,
                } => {
                    items::call(
                        rpc_url,
                        signer.secret_hex,
                        signer.secret_file,
                        &contract,
                        |me| {
                            let to = match to {
                                Some(s) => token::parse_account(&s)?,
                                None => *me,
                            };
                            items::mint_calldata(to, item, amount)
                        },
                        signer.nonce,
                        signer.dry_run,
                    )
                    .await
                }
                ItemsCommands::MintBatch {
                    contract,
                    to,
                    entries,
                    signer,
                } => {
                    items::call(
                        rpc_url,
                        signer.secret_hex,
                        signer.secret_file,
                        &contract,
                        |me| {
                            let to = match to {
                                Some(s) => token::parse_account(&s)?,
                                None => *me,
                            };
                            items::mint_batch_calldata(to, &entries)
                        },
                        signer.nonce,
                        signer.dry_run,
                    )
                    .await
                }
                ItemsCommands::Transfer {
                    contract,
                    to,
                    item,
                    amount,
                    signer,
                } => {
                    items::call(
                        rpc_url,
                        signer.secret_hex,
                        signer.secret_file,
                        &contract,
                        |_| items::transfer_calldata(token::parse_account(&to)?, item, amount),
                        signer.nonce,
                        signer.dry_run,
                    )
                    .await
                }
                ItemsCommands::SetMetadata {
                    contract,
                    item,
                    hash,
                    signer,
                } => {
                    items::call(
                        rpc_url,
                        signer.secret_hex,
                        signer.secret_file,
                        &contract,
                        |_| items::set_metadata_calldata(item, &hash),
                        signer.nonce,
                        signer.dry_run,
                    )
                    .await
                }
                ItemsCommands::TransferAdmin {
                    contract,
                    new_admin,
                    signer,
                } => {
                    items::call(
                        rpc_url,
                        signer.secret_hex,
                        signer.secret_file,
                        &contract,
                        |_| items::transfer_admin_calldata(&new_admin),
                        signer.nonce,
                        signer.dry_run,
                    )
                    .await
                }
                ItemsCommands::Balance {
                    contract,
                    holder,
                    item,
                } => items::balance(rpc_url, &contract, &holder, item).await,
                ItemsCommands::Info { contract, item } => {
                    items::info(rpc_url, &contract, item).await
                }
                ItemsCommands::Bytecode { runtime, soulbound } => {
                    items::print_bytecode(runtime, soulbound);
                    Ok(())
                }
            }
        }
        Commands::Pool(cmd) => {
            let sg = |s: SignerArgs| pool::Signer {
                secret: s.secret_hex,
                secret_file: s.secret_file,
                nonce: s.nonce,
                dry_run: s.dry_run,
            };
            let rpc = cli.rpc_url.as_str();
            match cmd {
                PoolCommands::Create {
                    version,
                    token_a,
                    token_b,
                    fee_bps,
                    fee_admin,
                    signer,
                } => {
                    pool::create(
                        rpc,
                        sg(signer),
                        pool::CreateArgs {
                            version,
                            token_a,
                            token_b,
                            fee_bps,
                            fee_admin,
                        },
                    )
                    .await
                }
                PoolCommands::AddLiquidity {
                    pool: p,
                    amount_a,
                    amount_b,
                    min_liquidity,
                    version,
                    token_a,
                    token_b,
                    no_approve,
                    deadline_height,
                    signer,
                } => {
                    let o = pool::V8Opts {
                        token_a,
                        token_b,
                        no_approve,
                        deadline: deadline_height,
                    };
                    pool::add_liquidity(
                        rpc,
                        sg(signer),
                        &p,
                        amount_a,
                        amount_b,
                        min_liquidity,
                        version,
                        &o,
                    )
                    .await
                }
                PoolCommands::RemoveLiquidity {
                    pool: p,
                    version,
                    liquidity,
                    min_a,
                    min_b,
                    slippage_bps,
                    access_accounts,
                    token_a,
                    token_b,
                    no_approve,
                    deadline_height,
                    signer,
                } => {
                    let o = pool::V8Opts {
                        token_a,
                        token_b,
                        no_approve,
                        deadline: deadline_height,
                    };
                    pool::remove_liquidity(
                        rpc,
                        sg(signer),
                        &p,
                        version,
                        liquidity,
                        min_a,
                        min_b,
                        slippage_bps,
                        &access_accounts,
                        &o,
                    )
                    .await
                }
                PoolCommands::Swap {
                    pool: p,
                    version,
                    direction,
                    amount_in,
                    min_out,
                    slippage_bps,
                    to,
                    access_accounts,
                    token_a,
                    token_b,
                    no_approve,
                    deadline_height,
                    signer,
                } => {
                    let o = pool::V8Opts {
                        token_a,
                        token_b,
                        no_approve,
                        deadline: deadline_height,
                    };
                    pool::swap(
                        rpc,
                        sg(signer),
                        &p,
                        version,
                        &direction,
                        amount_in,
                        min_out,
                        slippage_bps,
                        to,
                        &access_accounts,
                        &o,
                    )
                    .await
                }
                PoolCommands::Quote {
                    pool: p,
                    version,
                    direction,
                    amount_in,
                    slippage_bps,
                } => pool::quote(rpc, &p, version, &direction, amount_in, slippage_bps).await,
                PoolCommands::Reserves {
                    pool: p,
                    version,
                    holder,
                } => pool::reserves(rpc, &p, version, holder).await,
                PoolCommands::Bytecode { version } => {
                    pool::print_bytecode(version);
                    Ok(())
                }
                PoolCommands::RouterDeploy { signer } => router::deploy(rpc, sg(signer)).await,
                PoolCommands::RouterBytecode => {
                    router::print_bytecode();
                    Ok(())
                }
                PoolCommands::Route {
                    router: r,
                    hops,
                    amount_in,
                    min_out,
                    slippage_bps,
                    to,
                    access_accounts,
                    no_approve,
                    deadline_height,
                    signer,
                } => {
                    router::route(
                        rpc,
                        sg(signer),
                        router::RouteArgs {
                            router: r,
                            hops,
                            amount_in,
                            min_out,
                            slippage_bps,
                            to,
                            extra: access_accounts,
                            no_approve,
                            deadline: deadline_height,
                        },
                    )
                    .await
                }
            }
        }
        Commands::Iface(cmd) => {
            let sg = |s: SignerArgs| pool::Signer {
                secret: s.secret_hex,
                secret_file: s.secret_file,
                nonce: s.nonce,
                dry_run: s.dry_run,
            };
            let rpc = cli.rpc_url.as_str();
            match cmd {
                IfaceCommands::Deploy { signer, v2 } => iface::deploy(rpc, sg(signer), v2).await,
                IfaceCommands::Bytecode { v2 } => {
                    iface::print_bytecode(v2);
                    Ok(())
                }
                IfaceCommands::DeployBlobStore { signer } => {
                    iface::deploy_blob_store(rpc, sg(signer)).await
                }
                IfaceCommands::BlobStoreBytecode => {
                    iface::print_blob_store_bytecode();
                    Ok(())
                }
                IfaceCommands::Hash { file } => iface::hash_file(&file),
                IfaceCommands::Get {
                    contract,
                    registry,
                    json,
                } => iface::get(rpc, registry.as_deref(), &contract, json).await,
                IfaceCommands::Publish {
                    contract,
                    file,
                    uri,
                    registry,
                    signer,
                } => {
                    iface::publish(rpc, sg(signer), registry.as_deref(), &contract, &file, &uri)
                        .await
                }
            }
        }
        Commands::Name(cmd) => match cmd {
            NameCommands::Resolve { name, json } => name::resolve(&cli.rpc_url, &name, json).await,
            NameCommands::Reverse { address, json } => {
                name::reverse(&cli.rpc_url, &address, json).await
            }
            NameCommands::Info { name } => name::info(&cli.rpc_url, &name).await,
            NameCommands::Check { names } => name::check(&cli.rpc_url, &names).await,
            NameCommands::Owned { address } => name::owned(&cli.rpc_url, &address).await,
            NameCommands::Claim {
                name,
                target,
                years,
                primary,
                signer,
            } => {
                let key = name_signer(&signer)?;
                name::claim(
                    &cli.rpc_url,
                    &key,
                    &name,
                    target,
                    years,
                    primary,
                    signer.nonce,
                    signer.dry_run,
                )
                .await
            }
            NameCommands::Renew {
                name,
                years,
                signer,
            } => {
                let key = name_signer(&signer)?;
                name::simple(
                    &cli.rpc_url,
                    &key,
                    name::payload_renew(&name, years)?,
                    signer.nonce,
                    signer.dry_run,
                )
                .await
            }
            NameCommands::Transfer { name, to, signer } => {
                let key = name_signer(&signer)?;
                name::simple(
                    &cli.rpc_url,
                    &key,
                    name::payload_transfer(&name, &to)?,
                    signer.nonce,
                    signer.dry_run,
                )
                .await
            }
            NameCommands::SetTarget {
                name,
                target,
                signer,
            } => {
                let key = name_signer(&signer)?;
                name::simple(
                    &cli.rpc_url,
                    &key,
                    name::payload_set_target(&name, &target)?,
                    signer.nonce,
                    signer.dry_run,
                )
                .await
            }
            NameCommands::SetPrimary {
                name,
                clear,
                signer,
            } => {
                let key = name_signer(&signer)?;
                if name.is_none() && !clear {
                    anyhow::bail!("pass a name, or --clear to remove your primary name");
                }
                let n = if clear { None } else { name.as_deref() };
                name::simple(
                    &cli.rpc_url,
                    &key,
                    name::payload_set_primary(n)?,
                    signer.nonce,
                    signer.dry_run,
                )
                .await
            }
            NameCommands::Release { name, signer } => {
                let key = name_signer(&signer)?;
                name::simple(
                    &cli.rpc_url,
                    &key,
                    name::payload_release(&name)?,
                    signer.nonce,
                    signer.dry_run,
                )
                .await
            }
        },
        Commands::Bridge(cmd) => match cmd {
            BridgeCommands::Status => bridge::status(&cli.rpc_url).await,
            BridgeCommands::SetAttestor { attestor, signer } => {
                let key = name_signer(&signer)?;
                let payload = bridge::payload_set_attestor(&attestor)?;
                vesting::send(&cli.rpc_url, &key, payload, signer.nonce, signer.dry_run).await
            }
        },
        Commands::Vesting(cmd) => match cmd {
            VestingCommands::Show { id } => vesting::show(&cli.rpc_url, id).await,
            VestingCommands::Create {
                to,
                amount,
                first_unlock,
                steps,
                period_secs,
                signer,
            } => {
                let key = name_signer(&signer)?;
                let payload =
                    vesting::payload_create(&to, &amount, &first_unlock, steps, period_secs)?;
                vesting::send(&cli.rpc_url, &key, payload, signer.nonce, signer.dry_run).await
            }
            VestingCommands::Claim { id, signer } => {
                let key = name_signer(&signer)?;
                vesting::send(
                    &cli.rpc_url,
                    &key,
                    boing_primitives::TransactionPayload::VestingClaim { schedule_id: id },
                    signer.nonce,
                    signer.dry_run,
                )
                .await
            }
        },
        Commands::Validator(cmd) => match cmd {
            ValidatorCommands::Register { signer } => {
                let (owner, node) = validator::resolve_keys(
                    signer.secret_hex,
                    signer.secret_file,
                    signer.node_key_hex,
                    signer.node_key_file,
                )?;
                validator::register(&cli.rpc_url, owner, node, signer.nonce, signer.dry_run).await
            }
            ValidatorCommands::Deregister { node, signer } => {
                let (owner, node_key) = validator::resolve_keys(
                    signer.secret_hex,
                    signer.secret_file,
                    signer.node_key_hex,
                    signer.node_key_file,
                )?;
                validator::deregister(
                    &cli.rpc_url,
                    owner,
                    node_key,
                    node,
                    signer.nonce,
                    signer.dry_run,
                )
                .await
            }
            ValidatorCommands::Unjail { node, signer } => {
                let (owner, node_key) = validator::resolve_keys(
                    signer.secret_hex,
                    signer.secret_file,
                    signer.node_key_hex,
                    signer.node_key_file,
                )?;
                validator::unjail(
                    &cli.rpc_url,
                    owner,
                    node_key,
                    node,
                    signer.nonce,
                    signer.dry_run,
                )
                .await
            }
            ValidatorCommands::ClaimUnbond { signer } => {
                let (owner, node_key) = validator::resolve_keys(
                    signer.secret_hex,
                    signer.secret_file,
                    signer.node_key_hex,
                    signer.node_key_file,
                )?;
                validator::claim_unbond(&cli.rpc_url, owner, node_key, signer.nonce, signer.dry_run)
                    .await
            }
            ValidatorCommands::Status { node, json } => {
                validator::status(&cli.rpc_url, node, json).await
            }
        },
        Commands::Completions { shell } => {
            clap_complete::generate(shell, &mut Cli::command(), "boing", &mut std::io::stdout());
            Ok(())
        }
    };

    if let Err(ref e) = result {
        boing_telemetry::component_error("boing_cli", "cli", "command_failed", e);
    }

    result
}
