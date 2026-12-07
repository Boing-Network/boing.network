import { invoke } from "@tauri-apps/api/core";
import {
  bytesToHex,
  configureSigningFromNode,
  encodeSignedTransaction,
  fetchNextNonce,
  formatNativeAmount,
  hexToAccountId,
  hexToBytes,
  mergeAccessListWithSimulation,
  signingHashFor,
  submittedTxHash,
  withEstimatedGasLimit,
  type BoingClient,
  type SimulateResult,
  type TransactionInput,
} from "@boing-network/boing-sdk";

/**
 * Hub wallet: thin wrappers over the Rust commands in `src-tauri/src/wallet.rs`.
 * Private keys stay in Rust; this side only ever sees addresses, signatures and (on explicit
 * request) the recovery phrase.
 */

export type WalletAccount = { index: number; label: string; address: string };
export type WalletStatus = {
  exists: boolean;
  unlocked: boolean;
  kind: "phrase" | "key" | null;
  accounts: WalletAccount[];
};

export const walletApi = {
  status: () => invoke<WalletStatus>("wallet_status"),
  generatePhrase: () => invoke<string>("wallet_generate_phrase"),
  create: (phrase: string, password: string) => invoke<WalletStatus>("wallet_create", { phrase, password }),
  importKey: (privateKey: string, password: string) =>
    invoke<WalletStatus>("wallet_import_key", { privateKey, password }),
  unlock: (password: string) => invoke<WalletStatus>("wallet_unlock", { password }),
  lock: () => invoke<void>("wallet_lock"),
  addAccount: (label: string) => invoke<WalletStatus>("wallet_add_account", { label }),
  renameAccount: (index: number, label: string) => invoke<WalletStatus>("wallet_rename_account", { index, label }),
  sign: (index: number, hash: string) =>
    invoke<{ signature: string; publicKey: string }>("wallet_sign", { index, hash }),
  /** Ed25519 over BLAKE3(utf8(message)), as Boing Express `boing_signMessage` signs (portal sign-in, proofs). */
  signMessage: (index: number, message: string) =>
    invoke<{ signature: string; publicKey: string }>("wallet_sign_message", { index, message }),
  reveal: (password: string) => invoke<string>("wallet_reveal", { password }),
  changePassword: (oldPassword: string, newPassword: string) =>
    invoke<void>("wallet_change_password", { oldPassword, newPassword }),
  remove: (password: string) => invoke<void>("wallet_remove", { password }),
  forget: () => invoke<void>("wallet_forget"),
};

/** Tauri command errors arrive as plain strings. */
export function walletErrorText(e: unknown): string {
  const text = typeof e === "string" ? e : e instanceof Error ? e.message : String(e);
  // The node's raw reason for an account that has never received BOING.
  if (/unknown[ _]sender/i.test(text))
    return "This account has no BOING yet, so the network doesn't know it. Get testnet BOING from the faucet (or a top-up on Discord), wait a few seconds for it to arrive, then try again.";
  return text;
}

const ZERO_SIG = new Uint8Array(64);

export type PreparedTx = {
  tx: TransactionInput;
  simulation: SimulateResult;
};

/**
 * Simulate `build(accessList)` (unsigned: the node does not check signatures in simulation),
 * widening the access list while the node says it doesn't cover the accounts touched, and attach
 * a gas limit where the network supports one. Throws with the node's reason when the
 * transaction would fail.
 */
export async function prepareTransaction(
  client: BoingClient,
  build: (accessList: { read: string[]; write: string[] }) => TransactionInput,
  initial: { read: string[]; write: string[] },
  maxAttempts = 6,
): Promise<PreparedTx> {
  let { read, write } = initial;
  for (let attempt = 0; attempt < maxAttempts; attempt++) {
    const tx = build({ read, write });
    const sim = await client.simulateTransaction(bytesToHex(encodeSignedTransaction(tx, ZERO_SIG)));
    if (sim.success) {
      return { tx: await withEstimatedGasLimit(client, tx), simulation: sim };
    }
    if (sim.access_list_covers_suggestion === false && sim.suggested_access_list) {
      ({ read, write } = mergeAccessListWithSimulation(read, write, sim));
      continue;
    }
    throw new Error(sim.error ? `The network would reject this: ${sim.error}` : "The network would reject this transaction.");
  }
  throw new Error("Couldn't work out which accounts this transaction touches.");
}

/**
 * {@link prepareTransaction} for a transaction an SDK planner already built (swap, approve, batch):
 * keeps its payload and nonce, and widens its access list from simulation.
 */
export function prepareBuiltTransaction(client: BoingClient, tx: TransactionInput): Promise<PreparedTx> {
  const hex = (b: Uint8Array) => bytesToHex(b).toLowerCase();
  return prepareTransaction(
    client,
    ({ read, write }) => ({
      ...tx,
      accessList: { read: read.map((h) => hexToAccountId(h)), write: write.map((h) => hexToAccountId(h)) },
    }),
    { read: tx.accessList.read.map(hex), write: tx.accessList.write.map(hex) },
  );
}

/** Poll for the receipt of `txId` until it is in a block. Throws if it failed or did not land in time. */
export async function waitForInclusion(client: BoingClient, txId: string, timeoutMs = 60_000): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const receipt = await client.getTransactionReceipt(txId).catch(() => null);
    if (receipt) {
      if (!receipt.success) throw new Error(receipt.error ? `The transaction failed: ${receipt.error}` : "The transaction failed.");
      return;
    }
    await new Promise((r) => setTimeout(r, 1500));
  }
  throw new Error("The transaction hasn't been included yet. Check it in Observer before trying again.");
}

/** Sign `tx` with the Hub wallet account `index` and submit it. Returns the transaction id. */
export async function signAndSubmit(client: BoingClient, index: number, tx: TransactionInput): Promise<string> {
  await configureSigningFromNode(client);
  const hash = bytesToHex(signingHashFor(tx));
  const { signature } = await walletApi.sign(index, hash);
  const signed = bytesToHex(encodeSignedTransaction(tx, hexToBytes(signature)));
  const result = await client.submitTransaction(signed);
  return submittedTxHash(result, signed);
}

/** A step whose transaction is built at signing time with the sender's next nonce. */
export type TxStep = { label: string; build: (nonce: bigint) => TransactionInput };

/** Network fee of a simulation as "0.0001 BOING", or null when the node doesn't report one. */
export function simulatedFeeText(sim: SimulateResult): string | null {
  return sim.network_fee != null
    ? `${formatNativeAmount(sim.network_fee, sim.network_fee_decimals ?? 18, { maxFractionDigits: 8 })} BOING`
    : null;
}

/** Simulate the first step with a fresh nonce (later steps depend on it landing) and return its fee. */
export async function previewFirstStep(client: BoingClient, senderHex: string, steps: readonly TxStep[]): Promise<string | null> {
  if (steps.length === 0) return null;
  const nonce = await fetchNextNonce(client, senderHex);
  const { simulation } = await prepareBuiltTransaction(client, steps[0].build(nonce));
  return simulatedFeeText(simulation);
}

/**
 * Sign, submit and wait for each step in order, simulating each one with a fresh nonce first.
 * Returns the id of the last transaction.
 */
export async function runSteps(
  client: BoingClient,
  account: WalletAccount,
  steps: readonly TxStep[],
  onStep?: (step: TxStep, index: number) => void,
): Promise<string> {
  let lastId = "";
  for (let i = 0; i < steps.length; i++) {
    onStep?.(steps[i], i);
    const nonce = await fetchNextNonce(client, account.address);
    const { tx } = await prepareBuiltTransaction(client, steps[i].build(nonce));
    lastId = await signAndSubmit(client, account.index, tx);
    await waitForInclusion(client, lastId);
  }
  return lastId;
}
