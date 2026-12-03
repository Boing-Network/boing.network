/**
 * CORS for the Boing Network Hub desktop app (Tauri). The Hub's webview origin is
 * `tauri://localhost` (macOS, Linux) or `http(s)://tauri.localhost` (Windows); it calls the
 * portal and Passport APIs directly. Only these origins get CORS headers: every other
 * cross-origin caller is still refused by the browser, and same-origin site requests are
 * unaffected. Credentials (cookies) are not allowed: Hub requests prove ownership with
 * wallet signatures in the body.
 */
export const HUB_ORIGINS = new Set(['tauri://localhost', 'http://tauri.localhost', 'https://tauri.localhost']);

export function hubOrigin(request) {
  const origin = request.headers.get('Origin');
  return origin && HUB_ORIGINS.has(origin) ? origin : null;
}

export function hubCorsHeaders(origin) {
  return {
    'Access-Control-Allow-Origin': origin,
    'Access-Control-Allow-Methods': 'GET, POST, OPTIONS',
    'Access-Control-Allow-Headers': 'Content-Type, Accept',
    'Access-Control-Max-Age': '86400',
    Vary: 'Origin',
  };
}

/** Preflight answer for a Hub origin, or null to fall through. */
export function hubPreflight(request) {
  if (request.method !== 'OPTIONS') return null;
  const origin = hubOrigin(request);
  if (!origin) return null;
  return new Response(null, { status: 204, headers: hubCorsHeaders(origin) });
}

/** Copy of `response` with the Hub CORS headers added (when the request came from the Hub). */
export function withHubCors(request, response) {
  const origin = hubOrigin(request);
  if (!origin) return response;
  const out = new Response(response.body, response);
  for (const [k, v] of Object.entries(hubCorsHeaders(origin))) {
    if (k === 'Vary') out.headers.append('Vary', 'Origin');
    else out.headers.set(k, v);
  }
  return out;
}
