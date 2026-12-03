/**
 * /api/* middleware: CORS for the Boing Network Hub desktop app only (see _lib/hubCors.js).
 */
import { hubPreflight, withHubCors } from './_lib/hubCors.js';

export async function onRequest(context) {
  const preflight = hubPreflight(context.request);
  if (preflight) return preflight;
  const response = await context.next();
  return withHubCors(context.request, response);
}
