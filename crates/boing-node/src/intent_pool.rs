//! Intent pool — stores signed intents for solver/executor fulfillment.
//! Stub implementation; production would persist and integrate with solver network.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

use boing_primitives::{Hash, IntentKind, SignedIntent};

/// Default cap so `boing_submitIntent` cannot grow the process forever (audit #61 item 13).
pub const DEFAULT_MAX_INTENTS: usize = 10_000;

/// Maximum bincode size of one signed intent, including its envelope.
pub const MAX_SIGNED_INTENT_BYTES: usize = 64 * 1024;
/// Storage budget for signed values. Map and FIFO overhead are count-bounded.
pub const MAX_INTENT_POOL_BYTES: usize = 64 * 1024 * 1024;

fn retained_bytes(signed: &SignedIntent) -> usize {
    let heap = match &signed.intent.kind {
        IntentKind::Custom(bytes) => bytes.capacity(),
        IntentKind::Transfer { .. } | IntentKind::Swap { .. } => 0,
    };
    std::mem::size_of::<SignedIntent>().saturating_add(heap)
}

/// In-memory intent pool.
#[derive(Clone, Debug)]
pub struct IntentPool {
    inner: Arc<RwLock<IntentPoolInner>>,
    max_intents: usize,
    max_bytes: usize,
}

#[derive(Debug, Default)]
struct IntentPoolInner {
    intents: HashMap<[u8; 32], SignedIntent>,
    retained_bytes: usize,
    /// Insertion order for FIFO eviction when at capacity.
    order: VecDeque<[u8; 32]>,
}

impl Default for IntentPool {
    fn default() -> Self {
        Self::new()
    }
}

impl IntentPool {
    pub fn new() -> Self {
        Self::with_max_intents(DEFAULT_MAX_INTENTS)
    }

    pub fn with_max_intents(max_intents: usize) -> Self {
        Self {
            inner: Arc::new(RwLock::new(IntentPoolInner::default())),
            max_intents: max_intents.max(1),
            max_bytes: MAX_INTENT_POOL_BYTES,
        }
    }

    /// Read lock that survives a poisoned mutex (a panic elsewhere must not brick the pool).
    fn read_inner(&self) -> RwLockReadGuard<'_, IntentPoolInner> {
        self.inner.read().unwrap_or_else(|poisoned| {
            tracing::warn!(
                "intent pool lock poisoned by an earlier panic; recovered, poison cleared"
            );
            self.inner.clear_poison();
            poisoned.into_inner()
        })
    }

    /// Write lock that survives a poisoned mutex.
    fn write_inner(&self) -> RwLockWriteGuard<'_, IntentPoolInner> {
        self.inner.write().unwrap_or_else(|poisoned| {
            tracing::warn!(
                "intent pool lock poisoned by an earlier panic; recovered, poison cleared"
            );
            self.inner.clear_poison();
            poisoned.into_inner()
        })
    }

    /// Submit a signed intent. Returns intent ID (hash) if accepted.
    pub fn submit(&self, signed: SignedIntent) -> Result<Hash, IntentPoolError> {
        // Bound direct callers before signature verification or hashing serializes the intent.
        let cost = retained_bytes(&signed);
        if cost > self.max_bytes
            || cost > MAX_SIGNED_INTENT_BYTES + std::mem::size_of::<SignedIntent>()
            || bincode::serialized_size(&signed).unwrap_or(u64::MAX)
                > MAX_SIGNED_INTENT_BYTES as u64
        {
            return Err(IntentPoolError::TooLarge);
        }
        if signed.verify().is_err() {
            return Err(IntentPoolError::InvalidSignature);
        }
        let id = signed.intent.id();
        let mut inner = self.write_inner();
        // A verified replay cannot change the retained allocation or FIFO order.
        if inner.intents.contains_key(&id.0) {
            return Ok(id);
        }
        while inner.intents.len() >= self.max_intents
            || inner.retained_bytes > self.max_bytes - cost
        {
            let old = inner.order.pop_front().expect("nonempty intent pool");
            let removed = inner.intents.remove(&old).expect("queued intent");
            inner.retained_bytes -= retained_bytes(&removed);
        }
        inner.retained_bytes += cost;
        inner.order.push_back(id.0);
        inner.intents.insert(id.0, signed);
        Ok(id)
    }

    pub fn len(&self) -> usize {
        self.read_inner().intents.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn max_intents(&self) -> usize {
        self.max_intents
    }
}

#[derive(Debug, thiserror::Error)]
pub enum IntentPoolError {
    #[error("Signed intent exceeds size limit")]
    TooLarge,
    #[error("Invalid intent signature")]
    InvalidSignature,
}

#[cfg(test)]
mod tests {
    use super::*;
    use boing_primitives::{AccountId, Intent, IntentKind};
    use ed25519_dalek::{Signer, SigningKey};
    use rand::rngs::OsRng;

    fn signed_intent(n: u8) -> SignedIntent {
        signed_payload(vec![n], n)
    }

    fn signed_payload(payload: Vec<u8>, n: u8) -> SignedIntent {
        let key = SigningKey::generate(&mut OsRng);
        let intent = Intent {
            signer: AccountId(key.verifying_key().to_bytes()),
            kind: IntentKind::Custom(payload),
            nonce: n as u64,
            deadline_block: 100,
            chain_id: Some(6913),
        };
        let digest = intent.signable_hash();
        let sig = key.sign(&digest);
        SignedIntent {
            intent,
            signature: boing_primitives::signature::Signature(sig.to_bytes()),
        }
    }

    #[test]
    fn wire_boundary_and_rpc_decode() {
        let short = hex::encode(bincode::serialize(&signed_intent(42)).unwrap());
        assert!(crate::rpc::decode_signed_intent(&short).is_ok());
        assert!(crate::rpc::decode_signed_intent(&format!("{short}00")).is_err());
        let overhead = bincode::serialized_size(&signed_payload(Vec::new(), 0)).unwrap() as usize;
        let size = MAX_SIGNED_INTENT_BYTES - overhead;
        let exact = signed_payload(vec![1; size], 1);
        let wire = bincode::serialize(&exact).unwrap();
        assert_eq!(wire.len(), MAX_SIGNED_INTENT_BYTES);
        let hex = format!("0x{}", hex::encode(wire));
        let decoded = crate::rpc::decode_signed_intent(&hex).unwrap();
        let pool = IntentPool::new();
        pool.submit(decoded).unwrap();
        assert!(crate::rpc::decode_signed_intent(&format!("{hex}00")).is_err());
        assert!(matches!(
            pool.submit(signed_payload(vec![2; size + 1], 2)),
            Err(IntentPoolError::TooLarge)
        ));
        assert_eq!(pool.len(), 1);
    }

    #[test]
    fn rejects_hidden_capacity_and_invalid_input_without_evicting() {
        let pool = IntentPool::with_max_intents(1);
        let id = pool.submit(signed_intent(1)).unwrap();
        let before = pool.read_inner().retained_bytes;
        let mut reserved = Vec::with_capacity(MAX_SIGNED_INTENT_BYTES + 1);
        reserved.push(1);
        assert!(matches!(
            pool.submit(signed_payload(reserved, 2)),
            Err(IntentPoolError::TooLarge)
        ));
        let mut invalid = signed_intent(3);
        invalid.intent.nonce += 1;
        assert!(matches!(
            pool.submit(invalid),
            Err(IntentPoolError::InvalidSignature)
        ));
        let inner = pool.read_inner();
        assert_eq!(inner.retained_bytes, before);
        assert!(inner.intents.contains_key(&id.0));
    }

    #[test]
    fn byte_budget_exact_fit_replay_and_multiple_evictions() {
        let a = signed_intent(1);
        let b = signed_intent(2);
        let budget = retained_bytes(&a) + retained_bytes(&b);
        let pool = IntentPool {
            max_bytes: budget,
            ..IntentPool::new()
        };
        let first = pool.submit(a.clone()).unwrap();
        pool.submit(b).unwrap();
        pool.clone().submit(a).unwrap();
        assert_eq!(pool.read_inner().order.front(), Some(&first.0));
        assert_eq!(pool.read_inner().retained_bytes, budget);
        let next = signed_payload(vec![3; 8], 3);
        let cost = retained_bytes(&next);
        let id = pool.submit(next).unwrap();
        let inner = pool.read_inner();
        assert_eq!(inner.retained_bytes, cost);
        assert_eq!(inner.intents.len(), 1);
        assert_eq!(inner.order, [id.0]);
    }

    #[test]
    fn impossible_fit_preserves_existing_entries() {
        let a = signed_intent(1);
        let pool = IntentPool {
            max_bytes: retained_bytes(&a),
            ..IntentPool::new()
        };
        let id = pool.submit(a).unwrap();
        assert!(matches!(
            pool.submit(signed_payload(vec![2; 2], 2)),
            Err(IntentPoolError::TooLarge)
        ));
        assert_eq!(pool.read_inner().order, [id.0]);
    }

    #[test]
    fn caps_and_evicts_oldest() {
        let pool = IntentPool::with_max_intents(2);
        let a = signed_intent(1);
        let b = signed_intent(2);
        let c = signed_intent(3);
        let expected = retained_bytes(&b) + retained_bytes(&c);
        let id_a = a.intent.id();
        pool.submit(a).unwrap();
        pool.submit(b).unwrap();
        assert_eq!(pool.len(), 2);
        pool.submit(c).unwrap();
        assert_eq!(pool.len(), 2);
        assert_eq!(pool.read_inner().retained_bytes, expected);
        assert!(!pool.inner.read().unwrap().intents.contains_key(&id_a.0));
    }

    #[test]
    fn poisoned_lock_does_not_brick_pool() {
        // Regression: `inner.write().unwrap()` panicked forever after any panic poisoned the lock.
        let pool = IntentPool::new();
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let poisoned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = pool.inner.write().unwrap();
            panic!("simulated panic while holding the intent-pool lock");
        }));
        std::panic::set_hook(prev);
        assert!(poisoned.is_err());
        assert!(pool.inner.is_poisoned(), "test setup must poison the lock");
        assert_eq!(pool.len(), 0);
        assert!(pool.submit(signed_intent(7)).is_ok());
        assert_eq!(pool.len(), 1);
    }
}
