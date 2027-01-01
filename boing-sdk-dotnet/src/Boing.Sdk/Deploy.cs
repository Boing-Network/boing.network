using System;
using System.Collections.Generic;
using System.Numerics;
using System.Text;
using System.Threading;
using System.Threading.Tasks;

namespace Boing
{
    /// <summary>
    /// Contract deploy with a Quality Gate purpose and optional name / symbol (variant 4,
    /// <c>ContractDeployWithPurposeAndMetadata</c>). The new contract's address is
    /// <see cref="Deploy.PredictAddress"/> of the deployer and the deploy transaction's nonce.
    /// </summary>
    public sealed class ContractDeployPayload : Payload
    {
        public const int MaxNameBytes = 256;
        public const int MaxSymbolBytes = 32;

        public byte[] Bytecode { get; }
        public string Purpose { get; }
        public byte[]? DescriptionHash { get; }
        public string? Name { get; }
        public string? Symbol { get; }

        public ContractDeployPayload(byte[] bytecode, string purpose, string? name = null, string? symbol = null, byte[]? descriptionHash = null)
        {
            Bytecode = bytecode ?? throw new ArgumentNullException(nameof(bytecode));
            if (bytecode.Length == 0) throw new ArgumentException("bytecode is empty");
            Purpose = purpose ?? throw new ArgumentNullException(nameof(purpose));
            if (name != null && Encoding.UTF8.GetByteCount(name) > MaxNameBytes) throw new ArgumentException($"name is longer than {MaxNameBytes} bytes");
            if (symbol != null && Encoding.UTF8.GetByteCount(symbol) > MaxSymbolBytes) throw new ArgumentException($"symbol is longer than {MaxSymbolBytes} bytes");
            Name = name;
            Symbol = symbol;
            DescriptionHash = descriptionHash;
        }

        internal override void Encode(BincodeWriter w)
        {
            w.U32(4).Bytes(Bytecode).Str(Purpose);
            if (DescriptionHash == null) w.U8(0); else w.U8(1).Bytes(DescriptionHash);
            if (Name == null) w.U8(0); else w.U8(1).Str(Name);
            if (Symbol == null) w.U8(0); else w.U8(1).Str(Symbol);
            w.U8(0); // create2_salt: None (nonce-derived address)
        }

        public override IReadOnlyList<byte[]> TouchedAccounts() => Array.Empty<byte[]>();
    }

    /// <summary>The reference templates a game can deploy without writing bytecode.</summary>
    public enum Template
    {
        /// <summary>Fixed-supply coin (mint once with <see cref="ReferenceToken.MintFirst"/>). Purpose <c>token</c>.</summary>
        FungibleV4,
        /// <summary>Stackable, tradeable game items; admin mints any time. Purpose <c>nft</c>.</summary>
        MultiToken,
        /// <summary>Items that can never be transferred (achievements, badges). Purpose <c>nft</c>.</summary>
        SoulboundItems,
        /// <summary>Unique NFTs, one owner per token id. Purpose <c>nft</c>.</summary>
        NftV4,
        // Hashed storage templates require the BLAKE3 opcode on the target network.
        FungibleV5,
        MultiTokenV2,
        SoulboundItemsV2,
        NftV5,
        SecuredV3,
    }

    public static class Deploy
    {
        public static string DeployHex(Template t)
        {
            switch (t)
            {
                case Template.FungibleV4: return TemplateBytecode.FungibleV4Deploy;
                case Template.MultiToken: return TemplateBytecode.MultiTokenDeploy;
                case Template.SoulboundItems: return TemplateBytecode.SoulboundItemsDeploy;
                case Template.NftV4: return TemplateBytecode.NftV4Deploy;
                case Template.FungibleV5: return TemplateBytecode.FungibleV5Deploy;
                case Template.MultiTokenV2: return TemplateBytecode.MultiTokenV2Deploy;
                case Template.SoulboundItemsV2: return TemplateBytecode.SoulboundItemsV2Deploy;
                case Template.NftV5: return TemplateBytecode.NftV5Deploy;
                case Template.SecuredV3: return TemplateBytecode.SecuredV3Deploy;
                default: throw new ArgumentOutOfRangeException(nameof(t));
            }
        }

        public static string Purpose(Template t) => t is Template.FungibleV4 or Template.FungibleV5 or Template.SecuredV3 ? "token" : "nft";

        /// <summary>Deploy payload for a reference template.</summary>
        public static ContractDeployPayload Payload(Template t, string? name = null, string? symbol = null) =>
            new ContractDeployPayload(Hex.Decode(DeployHex(t)), Purpose(t), name, symbol);

        /// <summary>Address of a contract deployed by <paramref name="deployer"/> in the tx with nonce <paramref name="nonce"/>: BLAKE3(deployer || nonce_le8).</summary>
        public static byte[] PredictAddress(byte[] deployer, ulong nonce) =>
            Blake3.Hash(new BincodeWriter().Fixed32(deployer).U64(nonce).ToArray());

        /// <summary>
        /// Deploy a reference template from this sender's key and wait for the receipt. The deployer becomes admin.
        /// Returns the new contract address. Check the deploy first with <c>boing_qaCheck</c> if you changed anything.
        /// </summary>
        public static async Task<(string Contract, SendResult Tx)> DeployTemplateAsync(
            this BoingSender sender, Template t, string? name = null, string? symbol = null, bool waitForReceipt = true, CancellationToken ct = default)
        {
            var r = await sender.SendAsync(Payload(t, name, symbol), null, null, ct).ConfigureAwait(false);
            var contract = Hex.Encode(PredictAddress(sender.Key.Address, r.Nonce));
            if (waitForReceipt)
            {
                var receipt = await sender.Rpc.WaitForReceiptAsync(r.TxId, ct: ct).ConfigureAwait(false);
                if (!receipt.Success) throw new InvalidOperationException($"deploy failed: {receipt.Error}");
            }
            return (contract, r);
        }
    }
}
