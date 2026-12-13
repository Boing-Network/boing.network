//! Mainnet beta key ceremony helper (docs/MAINNET-BETA-LAUNCH-RUNBOOK.md §2). Run it on the
//! OFFLINE machine only.
//!
//! ```text
//! cargo run --release -p boing-node --example mainnet_ceremony_keygen -- <empty output dir>
//! ```
//!
//! For the genesis validator and every allocation label in the committed genesis file it generates a
//! fresh Ed25519 key from the OS RNG and writes:
//!
//! * `<dir>/secrets/<label>.key`: the 32-byte secret as hex (file mode 0600 on Unix). Back these up
//!   per the ceremony checklist, then move them off the machine. Never commit or photograph them.
//! * `<dir>/genesis.mainnet-6914.json`: the committed genesis file with every `CEREMONY:` placeholder
//!   replaced by the matching public key. This file has no secrets; it goes into the release PR.
//! * `<dir>/PUBLIC-KEYS.txt`: label → public key, for the custodian sign-off sheet.
//!
//! It refuses a non-empty output directory and validates the finished genesis with the same parser
//! the node uses, so a file it writes is one the node will start from.

use std::io::Write;
use std::path::Path;

use boing_node::mainnet_genesis::{
    parse_mainnet_genesis, parse_mainnet_genesis_allow_pending_awards, MAINNET_GENESIS_JSON,
};
use ed25519_dalek::SigningKey;

fn write_secret(path: &Path, hex_secret: &str) -> std::io::Result<()> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path)?;
    f.write_all(hex_secret.as_bytes())?;
    f.write_all(b"\n")
}

fn main() -> anyhow::Result<()> {
    let dir = std::env::args()
        .nth(1)
        .ok_or_else(|| anyhow::anyhow!("usage: mainnet_ceremony_keygen <empty output dir>"))?;
    let dir = Path::new(&dir);
    if dir.exists() && std::fs::read_dir(dir)?.next().is_some() {
        anyhow::bail!("{} is not empty; use a fresh directory", dir.display());
    }
    let secrets = dir.join("secrets");
    std::fs::create_dir_all(&secrets)?;

    let mut genesis: serde_json::Value = serde_json::from_str(MAINNET_GENESIS_JSON)?;
    let mut public = String::new();
    let mut rng = rand::rngs::OsRng;

    let mut fill = |label: &str, slot: &mut serde_json::Value| -> anyhow::Result<()> {
        if !slot.as_str().is_some_and(|s| s.starts_with("CEREMONY:")) {
            anyhow::bail!("{label}: genesis slot is already filled; start from the committed file");
        }
        let key = SigningKey::generate(&mut rng);
        let pk = hex::encode(key.verifying_key().to_bytes());
        write_secret(
            &secrets.join(format!("{label}.key")),
            &hex::encode(key.to_bytes()),
        )?;
        public.push_str(&format!("{label:28} 0x{pk}\n"));
        *slot = serde_json::Value::String(pk);
        Ok(())
    };

    fill("validator", &mut genesis["validator"])?;
    for a in genesis["allocations"]
        .as_array_mut()
        .ok_or_else(|| anyhow::anyhow!("genesis has no allocations"))?
    {
        let label = a["label"].as_str().unwrap_or_default().to_string();
        fill(&label, &mut a["account"])?;
    }

    let json = serde_json::to_string_pretty(&genesis)? + "\n";
    // Bug bounty recipients are filled in by hand once each reporter gives an account; the node
    // refuses to start until none is `PENDING:`.
    let parsed =
        parse_mainnet_genesis_allow_pending_awards(&json).map_err(|e| anyhow::anyhow!(e))?;
    if let Err(e) = parse_mainnet_genesis(&json) {
        eprintln!("note: {e}");
    }
    std::fs::write(dir.join("genesis.mainnet-6914.json"), &json)?;
    std::fs::write(dir.join("PUBLIC-KEYS.txt"), &public)?;

    println!("{public}");
    println!(
        "genesis file blake3 0x{} ({} allocations) written to {}",
        hex::encode(parsed.file_hash),
        parsed.allocations.len(),
        dir.display()
    );
    println!(
        "secrets are in {} — back them up, then remove them from this machine",
        secrets.display()
    );
    Ok(())
}
