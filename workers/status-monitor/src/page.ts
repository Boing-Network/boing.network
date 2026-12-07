/** Standalone status page served at https://status.boing.network/ (reads /v1/status). */
export const PAGE_HTML = `<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Boing Network Status</title>
<meta name="description" content="Live status of the Boing Network public testnet, websites and boing.finance, checked every 2 minutes from outside our own server.">
<meta property="og:title" content="Boing Network Status">
<meta property="og:description" content="Live status of the Boing testnet RPC, bootnode, faucet, websites and boing.finance.">
<link rel="icon" href="https://boing.network/favicon.svg">
<style>
  :root { --bg:#070b18; --card:#0e1530; --line:#1f2a4d; --text:#e8ecff; --muted:#93a0c8;
          --up:#22c55e; --degraded:#f59e0b; --down:#ef4444; --unknown:#4b5578; --accent:#4f8cff; }
  * { box-sizing:border-box }
  body { margin:0; background:radial-gradient(1200px 600px at 50% -200px,#13214d 0%,var(--bg) 60%); color:var(--text);
         font:15px/1.5 system-ui,-apple-system,"Segoe UI",Roboto,sans-serif; min-height:100vh }
  a { color:var(--accent) }
  .wrap { max-width:860px; margin:0 auto; padding:32px 16px 64px }
  header { display:flex; align-items:center; justify-content:space-between; gap:12px; margin-bottom:24px }
  header .brand { display:flex; align-items:center; gap:10px; font-weight:700; font-size:18px; color:var(--text); text-decoration:none }
  header .brand span { color:var(--muted); font-weight:500 }
  .links a { color:var(--muted); text-decoration:none; margin-left:16px; font-size:14px }
  .links a:hover { color:var(--text) }
  .banner { border-radius:14px; padding:18px 20px; display:flex; align-items:center; gap:14px; margin-bottom:8px;
            border:1px solid var(--line); background:var(--card) }
  .banner .dot { width:14px; height:14px; border-radius:50%; flex:none }
  .banner h1 { font-size:20px; margin:0 }
  .banner.operational { border-color:#1d5a3a; background:linear-gradient(90deg,#0f2d22,var(--card)) }
  .banner.degraded { border-color:#6b4a12; background:linear-gradient(90deg,#33250b,var(--card)) }
  .banner.partial_outage, .banner.major_outage { border-color:#6e2323; background:linear-gradient(90deg,#3a1313,var(--card)) }
  .banner.unknown { border-color:var(--line) }
  .meta { color:var(--muted); font-size:13px; margin:0 0 28px 2px }
  .group { background:var(--card); border:1px solid var(--line); border-radius:14px; margin-bottom:20px; overflow:hidden }
  .group h2 { font-size:15px; margin:0; padding:14px 18px; border-bottom:1px solid var(--line); color:var(--muted); font-weight:600;
              text-transform:uppercase; letter-spacing:.06em }
  .check { padding:14px 18px; border-bottom:1px solid var(--line) }
  .check:last-child { border-bottom:0 }
  .row { display:flex; justify-content:space-between; align-items:baseline; gap:12px; flex-wrap:wrap }
  .name { font-weight:600 }
  .name a { color:var(--text); text-decoration:none }
  .name a:hover { text-decoration:underline }
  .desc { color:var(--muted); font-size:13px }
  .pill { font-size:12px; font-weight:600; padding:2px 10px; border-radius:999px; white-space:nowrap }
  .pill.up { background:#0f3a24; color:#6ee7a0 } .pill.degraded { background:#3d2c08; color:#fcd34d }
  .pill.down { background:#4a1414; color:#fca5a5 } .pill.unknown { background:#1c2340; color:var(--muted) }
  .msg { font-size:13px; margin-top:4px; color:var(--muted) }
  .msg.down { color:#fca5a5 } .msg.degraded { color:#fcd34d }
  .bars { display:flex; gap:2px; height:28px; margin-top:10px }
  .bars i { flex:1; border-radius:2px; background:var(--unknown); min-width:2px }
  .bars i.up { background:var(--up) } .bars i.degraded { background:var(--degraded) } .bars i.down { background:var(--down) }
  .bars i:hover { opacity:.7 }
  .scale { display:flex; justify-content:space-between; font-size:12px; color:var(--muted); margin-top:4px }
  .incidents { background:var(--card); border:1px solid var(--line); border-radius:14px; padding:6px 18px }
  .incidents h2 { font-size:15px; color:var(--muted); text-transform:uppercase; letter-spacing:.06em; margin:10px 0 }
  .inc { padding:10px 0; border-top:1px solid var(--line); font-size:14px }
  .inc .when { color:var(--muted); font-size:13px }
  .empty { color:var(--muted); padding:10px 0 14px }
  .err { background:#3a1313; border:1px solid #6e2323; color:#fecaca; padding:14px 18px; border-radius:14px; margin-bottom:20px }
  footer { color:var(--muted); font-size:13px; margin-top:28px; text-align:center }
  #tip { position:fixed; pointer-events:none; background:#0b1126; border:1px solid var(--line); padding:6px 10px; border-radius:8px;
         font-size:12px; display:none; z-index:10 }
</style>
</head>
<body>
<div class="wrap">
  <header>
    <a class="brand" href="https://boing.network">Boing Network <span>Status</span></a>
    <nav class="links"><a href="https://boing.network">Website</a><a href="https://boing.observer">Explorer</a><a href="https://boing.finance">Finance</a></nav>
  </header>
  <div id="app"><div class="banner unknown"><div class="dot" style="background:var(--unknown)"></div><h1>Loading status…</h1></div></div>
  <footer>Checked every 2 minutes from Cloudflare's network, independently of the servers it watches.
    JSON feed: <a href="/v1/status">/v1/status</a></footer>
</div>
<div id="tip"></div>
<script>
const COLORS = { operational:'var(--up)', degraded:'var(--degraded)', partial_outage:'var(--down)', major_outage:'var(--down)', unknown:'var(--unknown)' };
const LABEL = { up:'Operational', degraded:'Degraded', down:'Down', unknown:'No data' };
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
const fmtTime = (ms) => new Date(ms).toLocaleString(undefined, { month:'short', day:'numeric', hour:'2-digit', minute:'2-digit' });
const pct = (u) => u == null ? '–' : (u * 100).toFixed(u >= 0.9995 ? 2 : 2).replace(/\\.00$/, '') + '%';
function dur(ms) { const m = Math.round(ms / 60000); if (m < 60) return m + ' min'; const h = Math.floor(m / 60); return h + ' h ' + (m % 60) + ' min'; }
function ago(ms) { const s = Math.round((Date.now() - ms) / 1000); if (s < 60) return s + ' s ago'; if (s < 3600) return Math.round(s / 60) + ' min ago'; return Math.round(s / 3600) + ' h ago'; }

function render(d) {
  let h = '<div class="banner ' + d.overall + '"><div class="dot" style="background:' + COLORS[d.overall] + '"></div><h1>' + esc(d.overall_text) + '</h1></div>';
  h += '<p class="meta">' + (d.last_run_at ? 'Last checked ' + ago(d.last_run_at) : 'No checks have run yet') +
       (d.chain ? ' · Testnet height ' + d.chain.head_height.toLocaleString() : '') + '</p>';
  for (const g of d.groups) {
    h += '<section class="group"><h2>' + esc(g.name) + '</h2>';
    for (const c of g.checks) {
      const name = c.link ? '<a href="' + esc(c.link) + '" target="_blank" rel="noopener">' + esc(c.name) + '</a>' : esc(c.name);
      h += '<div class="check"><div class="row"><div><div class="name">' + name + '</div><div class="desc">' + esc(c.description) + '</div></div>' +
           '<span class="pill ' + c.status + '">' + LABEL[c.status] + '</span></div>';
      h += '<div class="msg ' + c.status + '">' + esc(c.message) + (c.latency_ms != null ? ' · ' + c.latency_ms + ' ms' : '') +
           (c.since && c.status !== 'up' ? ' · since ' + fmtTime(c.since) : '') + '</div>';
      h += '<div class="bars">' + c.history.map((x) =>
        '<i class="' + (x.worst || '') + '" data-tip="' + esc(x.day + ': ' + (x.uptime == null ? 'no data' : pct(x.uptime) + ' up' +
          (x.down_checks ? ', ' + x.down_checks + ' failed checks' : '') + (x.degraded_checks ? ', ' + x.degraded_checks + ' degraded' : ''))) + '"></i>').join('') + '</div>';
      h += '<div class="scale"><span>90 days ago</span><span>' + pct(c.uptime_90d) + ' uptime</span><span>Today</span></div></div>';
    }
    h += '</section>';
  }
  h += '<section class="incidents"><h2>Recent incidents</h2>';
  if (!d.incidents.length) h += '<div class="empty">No incidents recorded.</div>';
  for (const i of d.incidents) {
    const open = i.ended_at == null;
    h += '<div class="inc"><div class="row"><strong>' + esc(i.check_name) + ': ' + (i.status === 'down' ? 'outage' : 'degraded') + '</strong>' +
         '<span class="pill ' + (open ? i.status : 'up') + '">' + (open ? 'Ongoing' : 'Resolved') + '</span></div>' +
         '<div>' + esc(i.message) + '</div><div class="when">' + fmtTime(i.started_at) +
         (open ? ' · ongoing for ' + dur(Date.now() - i.started_at) : ' · lasted ' + dur(i.ended_at - i.started_at)) + '</div></div>';
  }
  h += '</section>';
  document.getElementById('app').innerHTML = h;
}

async function load() {
  try {
    const r = await fetch('/v1/status', { cache: 'no-store' });
    if (!r.ok) throw new Error('HTTP ' + r.status);
    render(await r.json());
  } catch (e) {
    document.getElementById('app').innerHTML = '<div class="err">Could not load the status feed (' + esc(e.message) + '). Retrying in a minute.</div>';
  }
}
const tip = document.getElementById('tip');
document.addEventListener('mouseover', (e) => { const t = e.target.closest('[data-tip]'); if (!t) { tip.style.display = 'none'; return; }
  tip.textContent = t.dataset.tip; tip.style.display = 'block'; });
document.addEventListener('mousemove', (e) => { tip.style.left = Math.min(e.clientX + 12, innerWidth - 240) + 'px'; tip.style.top = (e.clientY + 14) + 'px'; });
load(); setInterval(load, 60000);
</script>
</body>
</html>`;
