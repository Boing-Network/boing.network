import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { syncDeployRegistry } from '../src/index';

/** Minimal in-memory D1 covering only the statements the indexer issues. */
function fakeD1() {
  const state = new Map<string, string>();
  const stats = { writes: 0, inserts: 0, deletedFrom: [] as number[] };
  const keyFromSql = (sql: string) => /VALUES \('(\w+)'/.exec(sql)?.[1];
  function stmt(sql: string, args: unknown[] = []) {
    const s = {
      bind: (...a: unknown[]) => stmt(sql, a),
      first: async () => {
        const k = /WHERE k = '(\w+)'/.exec(sql)?.[1] ?? (args[0] as string);
        return state.has(k) ? { v: state.get(k) } : null;
      },
      run: async () => exec(),
      all: async () => ({ results: [] }),
      exec,
    };
    function exec() {
      if (/INSERT INTO ingest_state/.test(sql)) {
        state.set(keyFromSql(sql)!, String(args[0]));
        stats.writes += 1;
      } else if (/DELETE FROM contract_deployments/.test(sql)) {
        stats.deletedFrom.push(args[0] as number);
      } else if (/INSERT OR IGNORE INTO contract_deployments/.test(sql)) {
        stats.inserts += 1;
        return { meta: { changes: 1 } };
      }
      return { meta: { changes: 1 } };
    }
    return s;
  }
  return {
    state,
    stats,
    db: {
      prepare: (sql: string) => stmt(sql),
      batch: async (stmts: ReturnType<typeof stmt>[]) => stmts.map((s) => s.exec()),
    } as unknown as D1Database,
  };
}

const OVER = 'Upstream RPC response exceeded gateway limit (6291456 bytes).';
type Behavior = 'ok' | 'over' | 'http503' | 'timeout';

/** Sizes of the JSON-RPC batch requests the last installed gateway received. */
let gatewayBatches: number[] = [];

function installGateway(
  tip: number,
  behave: (h: number) => Behavior,
  hashOf: (h: number) => string = (h) => `h${h}`,
  parentOf?: (h: number) => string,
) {
  const calls: number[] = [];
  const batches: number[] = [];
  gatewayBatches = batches;
  type Call = { id: number; method: string; params: unknown[] };
  type Answer = { kind: 'json'; value: object } | { kind: 'http503' } | { kind: 'timeout' };
  const answer = (body: Call): Answer => {
    const rpc = (extra: object): Answer => ({ kind: 'json', value: { jsonrpc: '2.0', id: body.id, ...extra } });
    if (body.method === 'boing_chainHeight') return rpc({ result: tip });
    const h = body.params[0] as number;
    calls.push(h);
    const b = behave(h);
    if (b === 'over') return rpc({ error: { code: -32000, message: OVER } });
    if (b === 'http503') return { kind: 'http503' };
    if (b === 'timeout') return { kind: 'timeout' };
    const header = parentOf ? { height: h, parent_hash: parentOf(h) } : { height: h };
    return rpc({ result: { hash: hashOf(h), header, transactions: [] } });
  };
  vi.stubGlobal(
    'fetch',
    vi.fn(async (_url: unknown, init: { body: string }) => {
      const parsed = JSON.parse(init.body) as Call | Call[];
      const answers = (Array.isArray(parsed) ? parsed : [parsed]).map(answer);
      // Like a real gateway, any transport failure fails the whole HTTP request.
      if (answers.some((a) => a.kind === 'timeout')) throw new Error('fetch failed');
      if (answers.some((a) => a.kind === 'http503')) return new Response('error code: 1102', { status: 503 });
      const values = answers.map((a) => (a as { value: object }).value);
      batches.push(Array.isArray(parsed) ? parsed.length : 0);
      return new Response(JSON.stringify(Array.isArray(parsed) ? values : values[0]), { status: 200 });
    }),
  );
  return calls;
}

const mkEnv = (db: D1Database) => ({
  DEPLOY_REGISTRY_DB: db,
  DEPLOY_REGISTRY_RPC_URL: 'https://rpc.test',
  DEPLOY_REGISTRY_FROM_HEIGHT: '0',
  DEPLOY_REGISTRY_MAX_BLOCKS_PER_TICK: '20',
  DEPLOY_REGISTRY_PARALLEL_FETCHES: '6',
});

describe('syncDeployRegistry', () => {
  beforeEach(() => {
    vi.spyOn(console, 'warn').mockImplementation(() => undefined);
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  it('fetches each chunk of blocks in one batch request', async () => {
    const d = fakeD1();
    d.state.set('next_height', '100');
    installGateway(200, () => 'ok');
    const out = await syncDeployRegistry({ ...mkEnv(d.db), DEPLOY_REGISTRY_MAX_BLOCKS_PER_TICK: '12', DEPLOY_REGISTRY_PARALLEL_FETCHES: '12' });
    expect(out.indexedBlocks).toBe(12);
    expect(gatewayBatches.filter((n) => n > 0)).toEqual([12]); // plus the single chainHeight call
  });

  it('advances past oversize blocks (1311..1316 shape) and records them', async () => {
    const d = fakeD1();
    d.state.set('next_height', '1308');
    installGateway(1322, (h) => (h >= 1312 && h <= 1316 ? 'over' : 'ok'));
    const out = await syncDeployRegistry(mkEnv(d.db));
    expect(out.nextHeight).toBe(1323);
    expect(out.skippedHeights).toEqual([1312, 1313, 1314, 1315, 1316]);
    expect(d.state.get('next_height')).toBe('1323');
    expect(JSON.parse(d.state.get('skipped_blocks')!).map((x: { height: number }) => x.height)).toEqual([1312, 1313, 1314, 1315, 1316]);
    expect(JSON.parse(d.state.get('last_sync')!)).toMatchObject({ ok: true, skippedHeights: [1312, 1313, 1314, 1315, 1316] });
  });

  it('does not re-request skipped heights on the next tick and writes no cursor when idle', async () => {
    const d = fakeD1();
    d.state.set('next_height', '1308');
    const calls = installGateway(1322, (h) => (h >= 1312 && h <= 1316 ? 'over' : 'ok'));
    await syncDeployRegistry(mkEnv(d.db));
    const writesAfterFirst = d.stats.writes;
    calls.length = 0;
    const out = await syncDeployRegistry(mkEnv(d.db));
    expect(calls).toEqual([1322]); // at tip: only the reorg probe of the newest indexed block
    expect(out.indexedBlocks).toBe(0);
    // only the last_sync telemetry row is written; cursor and skip list are untouched
    expect(d.stats.writes - writesAfterFirst).toBe(1);
  });

  it('holds the cursor at a transient failure and keeps earlier blocks', async () => {
    const d = fakeD1();
    d.state.set('next_height', '100');
    installGateway(110, (h) => (h === 103 ? 'http503' : 'ok'));
    const out = await syncDeployRegistry(mkEnv(d.db));
    expect(out.nextHeight).toBe(103);
    expect(d.state.get('next_height')).toBe('103');
    expect(d.state.get('skipped_blocks')).toBeUndefined();
    const t = JSON.parse(d.state.get('last_sync')!);
    expect(t.ok).toBe(false);
    expect(t.error).toMatch(/stopped at height 103/);
  });

  it('throws and leaves the cursor untouched when the very first height fails transiently', async () => {
    const d = fakeD1();
    d.state.set('next_height', '100');
    installGateway(110, (h) => (h === 100 ? 'timeout' : 'ok'));
    await expect(syncDeployRegistry(mkEnv(d.db))).rejects.toBeDefined();
    expect(d.state.get('next_height')).toBe('100');
    expect(d.state.get('skipped_blocks')).toBeUndefined();
    expect(JSON.parse(d.state.get('last_sync')!).ok).toBe(false);
  });

  it('rewinds to the fork point, deletes stale rows and re-indexes the new branch', async () => {
    const d = fakeD1();
    d.state.set('next_height', '100');
    installGateway(109, () => 'ok');
    await syncDeployRegistry(mkEnv(d.db));
    expect(d.state.get('next_height')).toBe('110');

    // Heights >= 105 are replaced by a new branch; tip grows to 111.
    const fork = (h: number) => (h >= 105 ? `b${h}` : `h${h}`);
    const calls = installGateway(111, () => 'ok', fork, (h) => fork(h - 1));
    const out = await syncDeployRegistry(mkEnv(d.db));
    expect(out.reorg).toEqual({ from: 110, to: 105, resolved: true });
    expect(d.stats.deletedFrom).toEqual([105]);
    expect(out.nextHeight).toBe(112);
    // Probes walked 109..104, then indexing restarted at 105.
    expect(calls.slice(0, 6)).toEqual([109, 108, 107, 106, 105, 104]);
    const ring = JSON.parse(d.state.get('recent_hashes')!) as { height: number; hash: string }[];
    expect(ring.find((e) => e.height === 107)?.hash).toBe('b107');
    expect(ring.find((e) => e.height === 104)?.hash).toBe('h104');
  });

  it('does nothing extra when the newest indexed block is still canonical', async () => {
    const d = fakeD1();
    d.state.set('next_height', '100');
    installGateway(104, () => 'ok');
    await syncDeployRegistry(mkEnv(d.db));
    installGateway(106, () => 'ok', undefined, (h) => `h${h - 1}`);
    const out = await syncDeployRegistry(mkEnv(d.db));
    expect(out.reorg).toBeUndefined();
    expect(d.stats.deletedFrom).toEqual([]);
    expect(out.nextHeight).toBe(107);
  });

  it('stops before a block whose parent contradicts the indexed chain', async () => {
    const d = fakeD1();
    d.state.set('next_height', '100');
    installGateway(102, () => 'ok');
    await syncDeployRegistry(mkEnv(d.db));
    // The probe of 102 still matches, but 103's parent is a different 102 (reorg between calls).
    installGateway(106, () => 'ok', undefined, (h) => (h === 103 ? 'other102' : `h${h - 1}`));
    await expect(syncDeployRegistry(mkEnv(d.db))).rejects.toThrow(/parent hash mismatch at height 103/);
    expect(d.state.get('next_height')).toBe('103');
  });
});
