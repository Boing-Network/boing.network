import { predictNonceDerivedContractAddress } from './create2.js';
import { gameInstance } from './game.js';
import { buildContractCallTransaction, buildContractCallWithValueTransaction, buildDeployWithPurposeTransaction } from './transactionBuilder.js';
import { encodeReferenceNftApproveCalldata } from './referenceNftV4.js';
import { referenceNftV5OwnerStorageKey, referenceNftV5ApprovedStorageKey } from './hashedStorageTemplates.js';
import { bytesToHex, hexToBytes, validateHex32 } from './hex.js';
import { DEFAULT_REFERENCE_NFT_V5_RUNTIME_BYTECODE_HEX } from './defaultHashedTemplatesBytecodeHex.js';
const id = (s) => hexToBytes(validateHex32(s));
function word(n, bits) {
    if (typeof n !== 'bigint' || n <= 0n || n >= 1n << BigInt(bits))
        throw Error('Invalid listing amount or height');
    return id(n.toString(16).padStart(64, '0'));
}
/** One immutable offer per deployment. Only use with verified V5 reference collections. */
export function gameListing(order) {
    const tag = new Uint8Array(32);
    tag.set(new TextEncoder().encode('BOING_GAME_BUY_V1'));
    const collection = id(order.collection), seller = id(order.seller), token = id(order.tokenId);
    if (!collection.some(Boolean) || !seller.some(Boolean))
        throw Error('Zero listing address');
    const price = word(order.price, 128), expiry = word(order.lastHeight, 64);
    const fields = [tag, collection, seller, token, price, expiry];
    const calldata = Uint8Array.from(fields.flatMap(w => Array.from(w)));
    const program = [];
    const fixes = [];
    const op = (...values) => { program.push(...values); };
    const push = (v) => {
        if (typeof v === 'number')
            op(0x60, v);
        else
            op(0x7f, ...v);
    };
    const failIf = () => { op(0x61, 0, 0, 0x57); fixes.push(program.length - 3); };
    const requireEqual = () => { op(0x14, 0x15); failIf(); };
    const store = (offset) => { push(offset); op(0x52); };
    const load = (offset) => { push(offset); op(0x51); };
    const call = (size, out) => {
        push(collection);
        push(0);
        push(size);
        push(224);
        push(out);
        op(0xf1, 0x15);
        failIf();
    };
    // Reject altered terms, wrong attached value, self-trades, expired or consumed listings.
    fields.forEach((w, i) => { load(i * 32); push(w); requireEqual(); });
    op(0x34);
    push(price);
    requireEqual();
    op(0x33);
    push(seller);
    op(0x14);
    failIf();
    op(0x40);
    push(expiry);
    op(0x11);
    failIf();
    push(0);
    op(0x54);
    failIf();
    push(1);
    push(0);
    op(0x55);
    // owner_of before and after transfer. A failed nested CALL aborts the entire purchase.
    const owner = () => { push(3); store(0); push(token); store(32); call(64, 32); load(224); };
    owner();
    push(seller);
    requireEqual();
    push(4);
    store(0);
    op(0x33);
    store(32);
    push(token);
    store(64);
    call(96, 0);
    owner();
    op(0x33);
    requireEqual();
    push(price);
    push(seller);
    op(0xf2);
    // LOG1 data = collection, seller, buyer, token, price.
    push(collection);
    store(0);
    push(seller);
    store(32);
    op(0x33);
    store(64);
    push(token);
    store(96);
    push(price);
    store(128);
    push(tag);
    push(160);
    push(0);
    op(0xa1, 0);
    const fault = program.length;
    for (const pos of fixes) {
        program[pos] = fault >> 8;
        program[pos + 1] = fault & 255;
    }
    op(0x63, 255, 255, 255, 255, 0x56);
    return { bytecode: Uint8Array.from(program), calldata, value: order.price, topic: bytesToHex(tag) };
}
/** Both seller and buyer must check the deployed bytes against independently chosen terms. */
export async function verifyGameListing(client, market, order) {
    const expected = gameListing(order);
    const [nft, sale] = await Promise.all([client.getContractCode(order.collection), client.getContractCode(market)]);
    const matches = (actual, wanted) => actual != null &&
        actual.replace(/^0x/, '').toLowerCase() === wanted.replace(/^0x/, '').toLowerCase();
    if (!matches(nft?.bytecode, DEFAULT_REFERENCE_NFT_V5_RUNTIME_BYTECODE_HEX) ||
        !matches(sale?.bytecode, bytesToHex(expected.bytecode)))
        throw Error('Unverified NFT or market bytecode');
    return expected;
}
/** Build unsigned transactions. The caller is responsible for network choice, fees and signing. */
export function deployGameListing(order, nonce) {
    const accounts = [order.seller, predictNonceDerivedContractAddress(order.seller, nonce)];
    return buildDeployWithPurposeTransaction({
        accessList: { read: accounts, write: accounts },
        senderHex: order.seller, nonce, bytecode: gameListing(order).bytecode, purposeCategory: 'dapp'
    });
}
async function checkOrder(client, market, order) {
    const terms = { ...order };
    const [sale, owner, used, net] = await Promise.all([
        verifyGameListing(client, market, terms),
        client.getContractStorage(terms.collection, referenceNftV5OwnerStorageKey(terms.tokenId)),
        client.getContractStorage(market, '0x' + '00'.repeat(32)), client.getNetworkInfo()
    ]);
    if (bytesToHex(id(owner.value)) !== bytesToHex(id(terms.seller)) || id(used.value).some(Boolean) ||
        !Number.isSafeInteger(net.head_height) || BigInt(net.head_height) >= terms.lastHeight)
        throw Error('Listing unavailable');
    return sale;
}
export async function approveGameListing(client, market, order, nonce) {
    const terms = { ...order };
    await checkOrder(client, market, terms);
    const accounts = [terms.seller, terms.collection];
    return buildContractCallTransaction({ nonce, senderHex: terms.seller, contractHex: terms.collection,
        calldata: encodeReferenceNftApproveCalldata(market, terms.tokenId), accessList: { read: accounts, write: accounts } });
}
export async function buyGameListing(client, market, order, buyer, nonce) {
    const terms = { ...order };
    const sale = await checkOrder(client, market, terms);
    const approved = await client.getContractStorage(terms.collection, referenceNftV5ApprovedStorageKey(terms.tokenId));
    const accounts = [buyer, market, terms.collection, terms.seller].map(s => bytesToHex(id(s)));
    if (new Set(accounts).size !== 4 || bytesToHex(id(approved.value)) !== accounts[1])
        throw Error('Check buyer and token approval');
    return buildContractCallWithValueTransaction({ nonce, senderHex: buyer, contractHex: market,
        calldata: sale.calldata, value: sale.value, accessList: { read: accounts, write: accounts } });
}
/** Match the final sale log and outer transaction on a trusted node, never an unscoped log alone. */
export async function verifyGameSettlement(client, expectedInstance, txId, market, order, buyer) {
    const terms = { ...order };
    const [sale, receipt, net] = await Promise.all([verifyGameListing(client, market, terms),
        client.getTransactionReceipt(txId), client.getNetworkInfo()]);
    const norm = (value) => bytesToHex(id(value));
    if (await gameInstance(client, net) !== expectedInstance || !receipt || receipt.success !== true ||
        !Number.isSafeInteger(receipt.block_height) || receipt.block_height < 1 ||
        !Number.isSafeInteger(receipt.tx_index) || receipt.tx_index < 0 ||
        receipt.finalized !== true || !receipt.contract || !receipt.sender || !receipt.block_hash ||
        norm(receipt.tx_id) !== norm(txId) || norm(receipt.contract) !== norm(market) || norm(receipt.sender) !== norm(buyer) ||
        receipt.attached_value !== String(terms.price) || receipt.block_height > net.finalized_height ||
        BigInt(receipt.block_height) > terms.lastHeight)
        throw Error('Unconfirmed game settlement');
    const block = await client.getBlockByHeight(receipt.block_height, true, false);
    const included = block?.receipts?.[receipt.tx_index];
    if (!block?.hash || block.header.height !== receipt.block_height || norm(block.hash) !== norm(receipt.block_hash) ||
        included?.success !== true || included.block_height !== receipt.block_height ||
        included.tx_index !== receipt.tx_index || norm(included.tx_id) !== norm(txId))
        throw Error('Settlement inclusion mismatch');
    const expected = '0x' + [terms.collection, terms.seller, buyer, terms.tokenId, bytesToHex(word(terms.price, 128))]
        .map(s => norm(s).slice(2)).join('');
    for (const row of [receipt, included]) {
        const log = row.logs[row.logs.length - 1];
        if (!log || log.topics.length !== 1 || norm(log.topics[0]) !== sale.topic || log.data.toLowerCase() !== expected)
            throw Error('Settlement event mismatch');
    }
    return receipt;
}
