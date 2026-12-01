//! Print the QA blocklist hash (`boing_primitives::hasher` over the bytecode) of every native CP
//! pool template, as JSON byte arrays for `docs/config/qa_registry.*.json`.
//!
//! `cargo run -p boing-execution --example print_pool_code_hashes`
use boing_execution::*;

fn main() {
    let templates: Vec<(&str, Vec<u8>)> = vec![
        ("v1", constant_product_pool_bytecode()),
        ("v2", constant_product_pool_bytecode_v2()),
        ("v3", constant_product_pool_bytecode_v3()),
        ("v4", constant_product_pool_bytecode_v4()),
        ("v5", constant_product_pool_bytecode_v5()),
        ("v6", constant_product_pool_bytecode_v6()),
        ("v7", constant_product_pool_bytecode_v7()),
        ("v8", constant_product_pool_bytecode_v8()),
        ("v9", constant_product_pool_bytecode_v9()),
        ("v10", constant_product_pool_bytecode_v10()),
        ("v11", constant_product_pool_bytecode_v11()),
        ("v12", constant_product_pool_bytecode_v12()),
    ];
    for (label, code) in templates {
        let mut h = boing_primitives::hasher();
        h.update(&code);
        let bytes: [u8; 32] = *h.finalize().as_bytes();
        println!("{label} 0x{} {:?}", hex::encode(bytes), bytes.to_vec());
    }
}
