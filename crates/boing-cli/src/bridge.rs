//! `boing bridge …` — Boing ↔ Base bridge operator commands (docs/BOING-BASE-BRIDGE.md).
//!
//! `status` prints `boing_getBridgeStatus`. `set-attestor --attestor <pubkey>` registers the
//! signer's bridge attestor key (tx 50): run it once with the validator's consensus key
//! (`--secret-file` pointing at the validator key file), so the relayer only ever holds the
//! attestor key.

use serde_json::json;

use crate::token::{parse_account, rpc};

pub async fn status(rpc_url: &str) -> anyhow::Result<()> {
    let v = rpc(rpc_url, "boing_getBridgeStatus", json!([])).await?;
    println!("{}", serde_json::to_string_pretty(&v)?);
    Ok(())
}

pub fn payload_set_attestor(
    attestor: &str,
) -> anyhow::Result<boing_primitives::TransactionPayload> {
    let attestor = parse_account(attestor)?;
    boing_primitives::check_bridge_attestor_key(&attestor).map_err(|e| anyhow::anyhow!(e))?;
    Ok(boing_primitives::TransactionPayload::BridgeSetAttestor { attestor })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_attestor_payload_checks_the_key() {
        let k = ed25519_dalek::SigningKey::from_bytes(&[3u8; 32]);
        let hex = hex::encode(k.verifying_key().to_bytes());
        assert!(matches!(
            payload_set_attestor(&hex).unwrap(),
            boing_primitives::TransactionPayload::BridgeSetAttestor { .. }
        ));
        assert!(payload_set_attestor(&"00".repeat(32)).is_err());
    }
}
