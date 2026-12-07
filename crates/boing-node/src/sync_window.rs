//! Catch-up pipelining for block sync.
//!
//! Block sync asks a peer for one block per request. Asking for height N+1 only after N was imported
//! caps catch-up at one block per network round trip, which is slow for nodes far from their peers.
//! [`CatchupWindow`] keeps several single-block requests in flight and buffers replies that arrive
//! ahead of the tip, so blocks are still imported strictly in order but the round trip is paid once
//! per window instead of once per block. The wire protocol is unchanged, so any peer can serve it.
//!
//! The window starts at one request and doubles with each imported catch-up block up to the
//! configured maximum, and drops back to one when the chain stops advancing. A node at the tip
//! therefore does not spray requests for heights that do not exist yet.

use std::collections::BTreeMap;

use boing_primitives::Block;

/// Default maximum number of block requests in flight during catch-up.
pub const DEFAULT_SYNC_PIPELINE_MAX: u64 = 32;
/// A fetched block at least this large (encoded) makes the window fall back to one request at a
/// time: several multi-megabyte replies in flight on one connection can starve the keep-alive
/// ping on a slow link, and the peer connection is then dropped with every outstanding request.
pub const LARGE_BLOCK_BYTES: u64 = 256 * 1024;
/// Imported blocks to wait after a large block before the window may grow again.
pub const LARGE_BLOCK_COOLDOWN: u32 = 16;
/// Upper bound for `BOING_SYNC_PIPELINE_MAX`.
pub const SYNC_PIPELINE_MAX_CAP: u64 = 256;

/// `BOING_SYNC_PIPELINE_MAX`: maximum requests in flight (1 = the old one-at-a-time behaviour).
pub fn parse_pipeline_max(raw: Option<&str>) -> u64 {
    raw.and_then(|s| s.trim().parse::<u64>().ok())
        .map(|n| n.clamp(1, SYNC_PIPELINE_MAX_CAP))
        .unwrap_or(DEFAULT_SYNC_PIPELINE_MAX)
}

/// Pipeline maximum from the environment.
pub fn pipeline_max_from_env() -> u64 {
    parse_pipeline_max(std::env::var("BOING_SYNC_PIPELINE_MAX").ok().as_deref())
}

/// What to do with a block a peer returned for a sync request.
#[derive(Debug, PartialEq, Eq)]
pub enum Fetched {
    /// The block is the next one (tip + 1): import it now.
    Import(Box<Block>),
    /// The block is ahead of the tip and was kept until its parent is imported.
    Buffered,
    /// The block is at or below the tip, too far ahead, or a duplicate: ignored.
    Dropped,
}

/// In-flight request window and out-of-order buffer for catch-up.
#[derive(Debug)]
pub struct CatchupWindow {
    max: u64,
    /// Consecutive catch-up imports since the chain last stalled.
    streak: u32,
    /// Highest height already requested (0 = nothing outstanding).
    requested_hi: u64,
    /// Blocks received ahead of the tip, by height.
    buffered: BTreeMap<u64, Block>,
    /// Tip seen at the previous sync tick.
    last_tick_tip: Option<u64>,
    /// Imports left before the window may grow again after a large block.
    cooldown: u32,
}

impl CatchupWindow {
    pub fn new(max: u64) -> Self {
        Self {
            max: max.clamp(1, SYNC_PIPELINE_MAX_CAP),
            streak: 0,
            requested_hi: 0,
            buffered: BTreeMap::new(),
            last_tick_tip: None,
            cooldown: 0,
        }
    }

    /// Record the encoded size of a block a peer just returned (call for every fetched block).
    /// A large block collapses the window to one request for the next [`LARGE_BLOCK_COOLDOWN`]
    /// imports, so a run of large blocks is fetched one at a time.
    pub fn note_block_bytes(&mut self, bytes: u64) {
        if bytes >= LARGE_BLOCK_BYTES {
            self.streak = 0;
            self.cooldown = LARGE_BLOCK_COOLDOWN;
        }
    }

    /// Requests allowed in flight right now: 1, 2, 4, ... up to the maximum.
    pub fn window(&self) -> u64 {
        let grown = 1u64 << self.streak.min(16);
        grown.min(self.max)
    }

    /// Number of blocks waiting for their parent.
    pub fn buffered_len(&self) -> usize {
        self.buffered.len()
    }

    /// Classify a fetched block against the current `tip` height.
    pub fn on_fetched(&mut self, tip: u64, block: Block) -> Fetched {
        let h = block.header.height;
        if h == tip.saturating_add(1) {
            return Fetched::Import(Box::new(block));
        }
        if h <= tip || h > tip.saturating_add(self.max) || self.buffered.contains_key(&h) {
            return Fetched::Dropped;
        }
        self.buffered.insert(h, block);
        Fetched::Buffered
    }

    /// A catch-up block was imported; `tip` is the new chain height.
    pub fn on_imported(&mut self, tip: u64) {
        if self.cooldown > 0 {
            self.cooldown -= 1;
        } else {
            self.streak = self.streak.saturating_add(1);
        }
        self.buffered.retain(|h, _| *h > tip);
    }

    /// A catch-up block failed validation: forget everything fetched ahead of it and start over.
    pub fn on_import_failed(&mut self) {
        self.streak = 0;
        self.requested_hi = 0;
        self.buffered.clear();
    }

    /// The buffered block for `tip + 1`, if it already arrived.
    pub fn take_next(&mut self, tip: u64) -> Option<Block> {
        self.buffered.remove(&tip.saturating_add(1))
    }

    /// Heights to request now so that `window()` requests are in flight above `tip`.
    pub fn next_requests(&mut self, tip: u64) -> std::ops::RangeInclusive<u64> {
        let lo = self.requested_hi.max(tip).saturating_add(1);
        let hi = tip.saturating_add(self.window());
        if lo <= hi {
            self.requested_hi = hi;
        }
        lo..=hi
    }

    /// Periodic sync tick. The caller requests `tip + 1` itself after this. When the tip has not
    /// moved since the previous tick (at the chain head, or replies were lost) the window collapses
    /// so the next round starts again from a single request.
    pub fn on_tick(&mut self, tip: u64) {
        self.buffered.retain(|h, _| *h > tip);
        if self.last_tick_tip == Some(tip) {
            self.streak = 0;
            self.requested_hi = tip;
        }
        self.requested_hi = self.requested_hi.max(tip.saturating_add(1));
        self.last_tick_tip = Some(tip);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(height: u64) -> Block {
        let mut b = crate::chain::ChainState::genesis(boing_primitives::AccountId([1u8; 32]));
        b.header.height = height;
        b
    }

    #[test]
    fn env_value_is_clamped_and_defaults() {
        assert_eq!(parse_pipeline_max(None), DEFAULT_SYNC_PIPELINE_MAX);
        assert_eq!(parse_pipeline_max(Some("nope")), DEFAULT_SYNC_PIPELINE_MAX);
        assert_eq!(parse_pipeline_max(Some("0")), 1);
        assert_eq!(parse_pipeline_max(Some(" 8 ")), 8);
        assert_eq!(parse_pipeline_max(Some("100000")), SYNC_PIPELINE_MAX_CAP);
    }

    #[test]
    fn window_grows_with_imports_and_collapses_on_stall() {
        let mut w = CatchupWindow::new(32);
        assert_eq!(w.window(), 1);
        for (i, expect) in [2u64, 4, 8, 16, 32, 32].into_iter().enumerate() {
            w.on_imported(i as u64 + 1);
            assert_eq!(w.window(), expect);
        }
        w.on_tick(6);
        assert_eq!(w.window(), 32, "first tick at a new tip keeps the window");
        w.on_tick(6);
        assert_eq!(w.window(), 1, "no progress between ticks collapses it");
    }

    #[test]
    fn requests_are_never_repeated_within_a_window() {
        let mut w = CatchupWindow::new(4);
        w.on_tick(10); // caller requests 11
        assert!(w.next_requests(10).is_empty());
        w.on_imported(11); // window 2 -> heights 12..=13
        assert_eq!(w.next_requests(11), 12..=13);
        assert!(w.next_requests(11).is_empty());
        w.on_imported(12); // window 4 -> up to 16, 12..=13 already asked
        assert_eq!(w.next_requests(12), 14..=16);
        w.on_imported(13);
        assert_eq!(w.next_requests(13), 17..=17);
    }

    #[test]
    fn out_of_order_replies_are_buffered_and_drained_in_order() {
        let mut w = CatchupWindow::new(8);
        assert_eq!(w.on_fetched(10, block(13)), Fetched::Buffered);
        assert_eq!(w.on_fetched(10, block(12)), Fetched::Buffered);
        assert_eq!(w.on_fetched(10, block(12)), Fetched::Dropped, "duplicate");
        assert_eq!(w.on_fetched(10, block(10)), Fetched::Dropped, "at tip");
        assert_eq!(w.on_fetched(10, block(3)), Fetched::Dropped, "below tip");
        assert_eq!(
            w.on_fetched(10, block(19)),
            Fetched::Dropped,
            "beyond window"
        );
        assert!(w.take_next(10).is_none());
        assert_eq!(
            w.on_fetched(10, block(11)),
            Fetched::Import(Box::new(block(11)))
        );
        w.on_imported(11);
        assert_eq!(w.take_next(11).map(|b| b.header.height), Some(12));
        w.on_imported(12);
        assert_eq!(w.take_next(12).map(|b| b.header.height), Some(13));
        w.on_imported(13);
        assert!(w.take_next(13).is_none());
        assert_eq!(w.buffered_len(), 0);
    }

    #[test]
    fn failed_import_discards_blocks_fetched_ahead() {
        let mut w = CatchupWindow::new(8);
        w.on_imported(1);
        w.on_imported(2);
        assert_eq!(w.on_fetched(2, block(4)), Fetched::Buffered);
        w.on_import_failed();
        assert_eq!(w.window(), 1);
        assert_eq!(w.buffered_len(), 0);
        assert_eq!(w.next_requests(2), 3..=3);
    }

    #[test]
    fn stalled_tick_lets_lost_heights_be_requested_again() {
        let mut w = CatchupWindow::new(8);
        w.on_imported(1);
        w.on_imported(2);
        w.on_imported(3); // window 8
        assert_eq!(w.next_requests(3), 4..=11);
        w.on_tick(3); // first tick at tip 3
        w.on_tick(3); // still 3: replies were lost; caller re-requests 4
        assert!(
            w.next_requests(3).is_empty(),
            "only the tick's own request for 4"
        );
        w.on_imported(4);
        assert_eq!(w.next_requests(4), 5..=6, "window grows again from the tip");
    }

    #[test]
    fn large_blocks_are_fetched_one_at_a_time() {
        let mut w = CatchupWindow::new(32);
        for tip in 1..=6u64 {
            w.on_imported(tip);
        }
        assert_eq!(w.window(), 32);
        w.note_block_bytes(LARGE_BLOCK_BYTES - 1);
        assert_eq!(w.window(), 32, "ordinary blocks do not shrink the window");
        w.note_block_bytes(4 * 1024 * 1024);
        assert_eq!(w.window(), 1);
        for i in 0..LARGE_BLOCK_COOLDOWN {
            w.on_imported(7 + i as u64);
            assert_eq!(w.window(), 1, "stays at one request during the cooldown");
        }
        w.on_imported(100);
        assert_eq!(w.window(), 2, "then grows again");
        // Another large block during the cooldown restarts it.
        w.note_block_bytes(LARGE_BLOCK_BYTES);
        w.on_imported(101);
        w.note_block_bytes(LARGE_BLOCK_BYTES);
        for i in 0..LARGE_BLOCK_COOLDOWN {
            assert_eq!(w.window(), 1);
            w.on_imported(102 + i as u64);
        }
        w.on_imported(200);
        assert_eq!(w.window(), 2);
    }

    #[test]
    fn a_window_of_one_is_the_old_behaviour() {
        let mut w = CatchupWindow::new(1);
        for tip in 1..5u64 {
            w.on_imported(tip);
            assert_eq!(w.next_requests(tip), tip + 1..=tip + 1);
            assert_eq!(w.on_fetched(tip, block(tip + 2)), Fetched::Dropped);
        }
    }
}
