//! Only apply to inbound block reads. Leave gossip and outbound sync independent.
use libp2p::PeerId;
use std::{collections::HashMap, time::Instant};

const MIB: f64 = 1048576.0;
struct Budget {
    at: Instant,
    requests: f64,
    bytes: f64,
    scale: f64,
}
impl Budget {
    fn new(at: Instant, scale: f64) -> Self {
        Self {
            at,
            requests: 64. * scale,
            bytes: 8. * MIB * scale,
            scale,
        }
    }
    fn ready(&mut self, now: Instant) -> bool {
        let dt = now.saturating_duration_since(self.at).as_secs_f64();
        self.at = now;
        self.requests = (self.requests + dt * 32. * self.scale).min(64. * self.scale);
        self.bytes = (self.bytes + dt * 8. * MIB * self.scale).min(8. * MIB * self.scale);
        self.requests >= 1. && self.bytes > 0.
    }
}
pub(crate) struct BlockService {
    peers: HashMap<PeerId, Budget>,
    total: Budget,
}
impl BlockService {
    pub fn new(now: Instant) -> Self {
        Self {
            peers: HashMap::new(),
            total: Budget::new(now, 4.),
        }
    }
    pub fn forget(&mut self, id: &PeerId) {
        self.peers.remove(id);
    }
    // Charge the lookup even on a miss. Let one oversized historical block through,
    // then repay its full cost before another lookup. Global debt survives reconnects.
    pub fn serve<T: serde::Serialize>(
        &mut self,
        id: PeerId,
        now: Instant,
        lookup: impl FnOnce() -> T,
    ) -> Option<T> {
        if !self.total.ready(now) {
            return None;
        }
        let peer = self.peers.entry(id).or_insert_with(|| Budget::new(now, 1.));
        if !peer.ready(now) {
            return None;
        }
        peer.requests -= 1.;
        self.total.requests -= 1.;
        let value = lookup();
        // Conservative estimate for CBOR byte arrays, without a second wire buffer.
        let cost = 256. + 3. * bincode::serialized_size(&value).unwrap_or(512 << 20) as f64;
        peer.bytes -= cost;
        self.total.bytes -= cost;
        Some(value)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    #[test]
    fn block_service_limits_lookups_and_isolates_peers() {
        let now = Instant::now();
        let mut s = BlockService::new(now);
        let a = PeerId::random();
        let b = PeerId::random();
        for _ in 0..64 {
            assert!(s.serve(a, now, || None::<u8>).is_some());
        }
        assert!(s
            .serve(a, now, || -> u8 { panic!("lookup after quota") })
            .is_none());
        assert!(s.serve(b, now, || 0u8).is_some());
        assert!(s.serve(a, now + Duration::from_secs(1), || 0u8).is_some());
        s.forget(&a);
        assert!(!s.peers.contains_key(&a));
    }
    #[test]
    fn block_service_recharges_oversized_responses() {
        let now = Instant::now();
        let mut s = BlockService::new(now);
        let a = PeerId::random();
        assert!(s.serve(a, now, || "a".repeat(3 << 20)).is_some());
        assert!(s.serve(a, now, || 0u8).is_none());
        assert!(s.serve(a, now + Duration::from_secs(1), || 0u8).is_some());
        s.total.bytes = -MIB;
        s.forget(&a);
        assert!(s.serve(PeerId::random(), now, || 0u8).is_none());
    }
}
