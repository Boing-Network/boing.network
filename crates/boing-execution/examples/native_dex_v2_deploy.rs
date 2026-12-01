//! Print what an operator needs to deploy the canonical native DEX v2 from `DEPLOYER`:
//! the pool factory bytecode and CREATE2 address, then the directory bytecode built for that
//! factory and its CREATE2 address. Deploy both as `ContractDeploy` with the printed salts.
//!
//! `cargo run -p boing-execution --example native_dex_v2_deploy -- 0x<deployer account id>`
use boing_execution::*;
use boing_primitives::{create2_contract_address, AccountId};

fn main() {
    let arg = std::env::args()
        .nth(1)
        .expect("usage: native_dex_v2_deploy 0x<deployer>");
    let raw = hex::decode(arg.trim_start_matches("0x")).expect("hex deployer");
    let deployer = AccountId(raw.try_into().expect("32-byte deployer id"));
    let factory_code = native_dex_pool_factory_v2_bytecode();
    let factory = create2_contract_address(
        &deployer,
        &NATIVE_DEX_POOL_FACTORY_V2_CREATE2_SALT,
        &factory_code,
    );
    let dir_code = native_dex_directory_v2_bytecode(&factory);
    let directory =
        create2_contract_address(&deployer, &NATIVE_DEX_DIRECTORY_V2_CREATE2_SALT, &dir_code);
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
