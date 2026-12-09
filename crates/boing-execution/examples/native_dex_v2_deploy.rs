//! Print what an operator needs to deploy the canonical native DEX v2 from `DEPLOYER`:
//! the pool factory bytecode and CREATE2 address, then the directory bytecode built for that
//! factory and its CREATE2 address. Deploy both as `ContractDeploy` with the printed salts.
//!
//! The factory is built for `CREATOR`, the only account whose `create_pool` it accepts. It defaults
//! to `DEPLOYER` (on mainnet beta: the genesis `treasury` ceremony key). It must be a key someone can
//! sign with: the keyless `PROTOCOL_TREASURY` that `native_dex_pool_factory_v2_bytecode()` bakes in
//! would leave the factory unable to create any pool, so this tool refuses it.
//!
//! `cargo run -p boing-execution --example native_dex_v2_deploy -- 0x<deployer> [0x<creator>]`
use boing_execution::*;
use boing_primitives::{create2_contract_address, AccountId};

fn account(label: &str, arg: &str) -> AccountId {
    let raw = hex::decode(arg.trim_start_matches("0x")).unwrap_or_else(|_| panic!("hex {label}"));
    AccountId(
        raw.try_into()
            .unwrap_or_else(|_| panic!("32-byte {label} id")),
    )
}

fn main() {
    let mut args = std::env::args().skip(1);
    let deployer = account(
        "deployer",
        &args
            .next()
            .expect("usage: native_dex_v2_deploy 0x<deployer> [0x<creator>]"),
    );
    let creator = args.next().map_or(deployer, |c| account("creator", &c));
    assert!(
        creator != boing_tokenomics::PROTOCOL_TREASURY,
        "creator is the keyless PROTOCOL_TREASURY: nobody can sign create_pool for it"
    );
    let factory_code = native_dex_pool_factory_v2_bytecode_for(&creator);
    let factory = create2_contract_address(
        &deployer,
        &NATIVE_DEX_POOL_FACTORY_V2_CREATE2_SALT,
        &factory_code,
    );
    let dir_code = native_dex_directory_v2_bytecode(&factory);
    let directory =
        create2_contract_address(&deployer, &NATIVE_DEX_DIRECTORY_V2_CREATE2_SALT, &dir_code);
    println!("creator=0x{}", hex::encode(creator.0));
    println!("factory_id=0x{}", hex::encode(factory.0));
    println!(
        "factory_salt=0x{}",
        hex::encode(NATIVE_DEX_POOL_FACTORY_V2_CREATE2_SALT)
    );
    println!("factory_bytecode=0x{}", hex::encode(&factory_code));
    println!("directory_id=0x{}", hex::encode(directory.0));
    println!(
        "directory_salt=0x{}",
        hex::encode(NATIVE_DEX_DIRECTORY_V2_CREATE2_SALT)
    );
    println!("directory_bytecode=0x{}", hex::encode(&dir_code));
}
