//! Offline wire compatibility. The sample evidence is structural only.
use boing_primitives::TransactionPayload;
use std::collections::BTreeMap;

#[test]
fn sdk_payloads_round_trip_through_the_node_codec() {
    let cases: BTreeMap<String, String> =
        serde_json::from_str(include_str!("../../../docs/fixtures/sdk-payloads.json")).unwrap();
    for (name, encoded) in cases {
        let bytes = hex::decode(encoded).unwrap();
        let payload: TransactionPayload =
            bincode::deserialize(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        let json = serde_json::to_value(&payload).unwrap();
        assert!(json == name || json.get(&name).is_some(), "{name}");
        assert_eq!(bincode::serialize(&payload).unwrap(), bytes, "{name}");
    }
}
