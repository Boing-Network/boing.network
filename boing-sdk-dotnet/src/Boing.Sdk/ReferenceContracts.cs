using System;
using System.Collections.Generic;
using System.Linq;
using System.Numerics;
using System.Text;
using System.Threading;
using System.Threading.Tasks;

namespace Boing
{
    /// <summary>32-byte calldata / storage words (big-endian numbers, selector in the low byte of word 0).</summary>
    public static class Words
    {
        public static byte[] Selector(byte sel)
        {
            var w = new byte[32];
            w[31] = sel;
            return w;
        }

        public static byte[] U64(ulong v)
        {
            var w = new byte[32];
            for (int i = 0; i < 8; i++) w[31 - i] = (byte)(v >> (8 * i));
            return w;
        }

        public static byte[] U128(BigInteger v)
        {
            if (v.Sign < 0 || v > BincodeWriter.U128Max) throw new ArgumentOutOfRangeException(nameof(v), "value does not fit in u128");
            var w = new byte[32];
            var le = v.ToByteArray();
            for (int i = 0; i < 16 && i < le.Length; i++) w[31 - i] = le[i];
            return w;
        }

        /// <summary>u128 from the low 16 bytes of a big-endian word (balances, supplies).</summary>
        public static BigInteger ToU128(byte[] word)
        {
            if (word.Length != 32) throw new ArgumentException("expected a 32-byte word");
            var le = new byte[17];
            for (int i = 0; i < 16; i++) le[i] = word[31 - i];
            return new BigInteger(le);
        }

        /// <summary>ASCII tag zero-padded to 32 bytes (storage XOR masks and log topics).</summary>
        public static byte[] Tag(string ascii)
        {
            var w = new byte[32];
            var b = Encoding.ASCII.GetBytes(ascii);
            Array.Copy(b, w, b.Length);
            return w;
        }

        public static byte[] Xor(byte[] a, byte[] b)
        {
            var o = new byte[32];
            for (int i = 0; i < 32; i++) o[i] = (byte)(a[i] ^ b[i]);
            return o;
        }

        public static byte[] Concat(params byte[][] parts) => parts.SelectMany(p => p).ToArray();
    }

    /// <summary>
    /// Reference <b>multi-token</b> (shared game item types) and the <b>soulbound items</b> variant. Calldata and
    /// storage keys match docs/BOING-REFERENCE-MULTI-TOKEN.md. Item ids are u64, amounts u128.
    /// </summary>
    public static class ReferenceItems
    {
        public const byte SelBalanceOf = 0x20, SelTransfer = 0x21, SelMint = 0x22, SelSetItemMetadata = 0x23,
            SelMintBatch = 0x24, SelTransferBatch = 0x25, SelTotalSupply = 0x26, SelItemMetadata = 0x27,
            SelAdmin = 0x28, SelTransferAdmin = 0x29, SelBurn = 0x2a, SelSoulbound = 0x2b;

        public const int MaxBatch = 16;

        public static readonly byte[] BalanceXor = Words.Tag("BOING_REFMT_BAL_V1");
        public static readonly byte[] SupplyXor = Words.Tag("BOING_REFMT_SUPPLY_V1");
        public static readonly byte[] MetadataXor = Words.Tag("BOING_REFMT_META_V1");
        public static readonly byte[] TopicTransfer = Words.Tag("BOING_REFMT_TRANSFER_V1");

        private static byte[] ToItemAmount(byte sel, byte[] account, ulong itemId, BigInteger amount) =>
            Words.Concat(Words.Selector(sel), TransferPayload.Check32(account), Words.U64(itemId), Words.U128(amount));

        /// <summary>Admin: <c>mint(to, itemId, amount)</c>.</summary>
        public static byte[] Mint(byte[] to, ulong itemId, BigInteger amount) => ToItemAmount(SelMint, to, itemId, amount);

        /// <summary>Holder: <c>transfer(to, itemId, amount)</c>. Always fails on soulbound items.</summary>
        public static byte[] Transfer(byte[] to, ulong itemId, BigInteger amount) => ToItemAmount(SelTransfer, to, itemId, amount);

        /// <summary>Soulbound items only: holder discards, or admin revokes, <paramref name="amount"/> of <paramref name="from"/>'s item.</summary>
        public static byte[] Burn(byte[] from, ulong itemId, BigInteger amount) => ToItemAmount(SelBurn, from, itemId, amount);

        /// <summary>Admin: mint up to 16 (itemId, amount) entries to one player in one call.</summary>
        public static byte[] MintBatch(byte[] to, IReadOnlyList<(ulong itemId, BigInteger amount)> entries) => Batch(SelMintBatch, to, entries);

        public static byte[] TransferBatch(byte[] to, IReadOnlyList<(ulong itemId, BigInteger amount)> entries) => Batch(SelTransferBatch, to, entries);

        private static byte[] Batch(byte sel, byte[] to, IReadOnlyList<(ulong itemId, BigInteger amount)> entries)
        {
            if (entries.Count < 1 || entries.Count > MaxBatch) throw new ArgumentException($"need 1 to {MaxBatch} entries");
            var parts = new List<byte[]> { Words.Selector(sel), TransferPayload.Check32(to), Words.U64((ulong)entries.Count) };
            parts.AddRange(entries.Select(e => Words.U64(e.itemId)));
            parts.AddRange(entries.Select(e => Words.U128(e.amount)));
            return Words.Concat(parts.ToArray());
        }

        /// <summary>Admin: set the type-level 32-byte metadata hash for an item id.</summary>
        public static byte[] SetItemMetadata(ulong itemId, byte[] hash32) =>
            Words.Concat(Words.Selector(SelSetItemMetadata), Words.U64(itemId), TransferPayload.Check32(hash32));

        public static byte[] TransferAdmin(byte[] newAdmin) => Words.Concat(Words.Selector(SelTransferAdmin), TransferPayload.Check32(newAdmin));

        /// <summary>Storage key of <c>balance[itemId][account]</c>: <c>(account[0..24] || itemId_be8) ^ BalanceXor</c>.</summary>
        public static byte[] BalanceKey(byte[] account, ulong itemId)
        {
            var raw = new byte[32];
            Array.Copy(TransferPayload.Check32(account), raw, 24);
            for (int i = 0; i < 8; i++) raw[31 - i] = (byte)(itemId >> (8 * i));
            return Words.Xor(raw, BalanceXor);
        }

        public static byte[] SupplyKey(ulong itemId) => Words.Xor(Words.U64(itemId), SupplyXor);
        public static byte[] MetadataKey(ulong itemId) => Words.Xor(Words.U64(itemId), MetadataXor);

        /// <summary>Read a player's balance of one item (one storage read, no transaction).</summary>
        public static async Task<BigInteger> GetBalanceAsync(BoingRpcClient rpc, string contractHex, string holderHex, ulong itemId, CancellationToken ct = default) =>
            Words.ToU128(await rpc.GetContractStorageAsync(contractHex, BalanceKey(Hex.Decode32(holderHex), itemId), ct).ConfigureAwait(false));

        public static async Task<BigInteger> GetTotalSupplyAsync(BoingRpcClient rpc, string contractHex, ulong itemId, CancellationToken ct = default) =>
            Words.ToU128(await rpc.GetContractStorageAsync(contractHex, SupplyKey(itemId), ct).ConfigureAwait(false));
    }

    /// <summary>Reference NFT v4/v5 calldata. Each token ID and metadata hash is a 32-byte word.</summary>
    public static class ReferenceNft
    {
        private static byte[] Call(byte selector, params byte[][] args)
        {
            var w = new BincodeWriter().Raw(Words.Selector(selector));
            foreach (var arg in args) w.Fixed32(arg);
            return w.ToArray();
        }

        public static byte[] OwnerOf(byte[] id) => Call(3, id, new byte[32]);
        public static byte[] Transfer(byte[] to, byte[] id) => Call(4, to, id);
        public static byte[] SetMetadataHash(byte[] id, byte[] hash) => Call(5, id, hash);

        public static byte[] MintBatch(byte[] to, IReadOnlyList<(byte[] Id, byte[] Hash)> tokens)
        {
            if (tokens.Count < 1 || tokens.Count > 500) throw new ArgumentOutOfRangeException(nameof(tokens));
            var w = new BincodeWriter().Raw(Call(6, to, Words.U64((ulong)tokens.Count)));
            foreach (var token in tokens) w.Fixed32(token.Id);
            foreach (var token in tokens) w.Fixed32(token.Hash);
            return w.ToArray();
        }

        public static byte[] Approve(byte[] spender, byte[] id) => Call(7, spender, id);
        public static byte[] SetApprovalForAll(byte[] operatorId, bool approved) => Call(8, operatorId, Words.U64(approved ? 1UL : 0UL));
        public static byte[] GetApproved(byte[] id) => Call(9, id);
        public static byte[] IsApprovedForAll(byte[] owner, byte[] operatorId) => Call(10, owner, operatorId);
        public static byte[] Admin() => Call(11);
        public static byte[] TransferAdmin(byte[] newAdmin) => Call(12, newAdmin);
        public static byte[] FreezeMetadata(byte[] id) => Call(13, id);
        public static byte[] FreezeAllMetadata() => Call(14);
        public static byte[] MetadataHash(byte[] id) => Call(15, id);
        public static byte[] TotalMinted() => Call(16);
        public static byte[] IsMetadataFrozen(byte[] id) => Call(17, id);
    }

    /// <summary>Reference <b>fungible</b> token (in-game currency, v2/v4 layout).</summary>
    public static class ReferenceToken
    {
        public const byte SelTransfer = 0x01;
        public static readonly byte[] BalanceXor = Words.Tag("BOING_REFFUNGIBLE_BAL1");

        /// <summary><c>transfer(to, amount)</c> from the caller's balance (96 bytes).</summary>
        public static byte[] Transfer(byte[] to, BigInteger amount) =>
            Words.Concat(Words.Selector(SelTransfer), TransferPayload.Check32(to), Words.U128(amount));

        public const byte SelMintFirst = 0x02;

        /// <summary>One-time <c>mint_first(to, amount)</c> right after deploy: the whole fixed supply goes to <paramref name="to"/>.</summary>
        public static byte[] MintFirst(byte[] to, BigInteger amount) =>
            Words.Concat(Words.Selector(SelMintFirst), TransferPayload.Check32(to), Words.U128(amount));

        public static byte[] BalanceKey(byte[] holder) => Words.Xor(TransferPayload.Check32(holder), BalanceXor);

        public static async Task<BigInteger> GetBalanceAsync(BoingRpcClient rpc, string tokenHex, string holderHex, CancellationToken ct = default) =>
            Words.ToU128(await rpc.GetContractStorageAsync(tokenHex, BalanceKey(Hex.Decode32(holderHex)), ct).ConfigureAwait(false));
    }
}
