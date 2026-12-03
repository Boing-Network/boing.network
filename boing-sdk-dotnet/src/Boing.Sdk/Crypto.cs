using System;
using System.Numerics;
using System.Text;
using Org.BouncyCastle.Crypto.Digests;
using Org.BouncyCastle.Crypto.Parameters;
using Org.BouncyCastle.Crypto.Signers;

namespace Boing
{
    /// <summary>BLAKE3-256.</summary>
    public static class Blake3
    {
        public static byte[] Hash(byte[] data)
        {
            var d = new Blake3Digest(256);
            d.BlockUpdate(data, 0, data.Length);
            var o = new byte[32];
            d.DoFinal(o, 0);
            return o;
        }
    }

    /// <summary>
    /// An Ed25519 key. The 32-byte public key <em>is</em> the Boing account id. Keep the seed on your server;
    /// never ship it in a game client.
    /// </summary>
    public sealed class BoingKey
    {
        private readonly Ed25519PrivateKeyParameters _priv;

        /// <summary>32-byte account id (Ed25519 public key).</summary>
        public byte[] Address { get; }

        public string AddressHex => Hex.Encode(Address);

        public BoingKey(byte[] seed32)
        {
            if (seed32 == null || seed32.Length != 32) throw new ArgumentException("seed must be 32 bytes");
            _priv = new Ed25519PrivateKeyParameters(seed32, 0);
            Address = _priv.GeneratePublicKey().GetEncoded();
        }

        public static BoingKey FromHex(string seedHex) => new BoingKey(Hex.Decode32(seedHex));

        /// <summary>A new random key (System.Security.Cryptography RNG).</summary>
        public static BoingKey Generate()
        {
            var seed = new byte[32];
            using (var rng = System.Security.Cryptography.RandomNumberGenerator.Create()) rng.GetBytes(seed);
            return new BoingKey(seed);
        }

        /// <summary>Raw Ed25519 signature (64 bytes) over <paramref name="message"/>.</summary>
        public byte[] Sign(byte[] message)
        {
            var s = new Ed25519Signer();
            s.Init(true, _priv);
            s.BlockUpdate(message, 0, message.Length);
            return s.GenerateSignature();
        }

        /// <summary>Same as Boing Express <c>boing_signMessage</c>: Ed25519 over BLAKE3(UTF-8 message).</summary>
        public byte[] SignMessage(string message) => Sign(Blake3.Hash(MessageBytes(message)));

        /// <summary>
        /// Verify a wallet sign-in: Ed25519 over BLAKE3(message) by <paramref name="addressHex"/>. A message that
        /// starts with <c>0x</c> is treated as raw hex bytes, like the wallet does.
        /// </summary>
        public static bool VerifyMessage(string addressHex, string message, string signatureHex)
        {
            try
            {
                var pub = new Ed25519PublicKeyParameters(Hex.Decode32(addressHex), 0);
                var sig = Hex.Decode(signatureHex);
                if (sig.Length != 64) return false;
                var v = new Ed25519Signer();
                v.Init(false, pub);
                var digest = Blake3.Hash(MessageBytes(message));
                v.BlockUpdate(digest, 0, digest.Length);
                return v.VerifySignature(sig);
            }
            catch (Exception)
            {
                return false;
            }
        }

        internal static byte[] MessageBytes(string message) =>
            message.StartsWith("0x", StringComparison.OrdinalIgnoreCase) ? Hex.Decode(message) : Encoding.UTF8.GetBytes(message);
    }

    /// <summary>Signing digest and signed-transaction bytes (chain-bound v2, tip and gas-limit domains).</summary>
    public static class TxSigning
    {
        public const string DomainV2 = "BOING_TX_V2";
        public const string DomainPriority = "BOING_TX_PRIORITY";
        public const string DomainGas = "BOING_TX_GAS";

        public static string DomainFor(Transaction tx) =>
            tx.GasLimit > 0 ? DomainGas : tx.PriorityTip > BigInteger.Zero ? DomainPriority : DomainV2;

        private static bool HasTrailer(Transaction tx) => tx.GasLimit > 0 || tx.PriorityTip > BigInteger.Zero;

        /// <summary>Bytes hashed for the signature (see docs/BOING-SIGNED-TRANSACTION-ENCODING.md).</summary>
        public static byte[] Preimage(Transaction tx, ulong chainId)
        {
            var w = new BincodeWriter()
                .Raw(Encoding.ASCII.GetBytes(DomainFor(tx)))
                .U64(chainId)
                .U64(tx.Nonce)
                .Fixed32(tx.Sender)
                .Raw(tx.Payload.ToBincode())
                .Raw(tx.AccessList.ToBincode());
            if (HasTrailer(tx)) w.U128(tx.PriorityTip);
            if (tx.GasLimit > 0) w.U64(tx.GasLimit);
            return w.ToArray();
        }

        public static byte[] Digest(Transaction tx, ulong chainId) => Blake3.Hash(Preimage(tx, chainId));

        /// <summary>Signed transaction bytes for <c>boing_submitTransaction</c>.</summary>
        public static byte[] Sign(Transaction tx, BoingKey key, ulong chainId)
        {
            if (!key.Address.AsSpan().SequenceEqual(tx.Sender)) throw new ArgumentException("key does not match the transaction sender");
            var sig = key.Sign(Digest(tx, chainId));
            return Assemble(tx, sig);
        }

        /// <summary>tx bytes || u64 64 || signature || [tip u128] || [gas limit u64].</summary>
        public static byte[] Assemble(Transaction tx, byte[] signature64)
        {
            if (signature64.Length != 64) throw new ArgumentException("signature must be 64 bytes");
            var w = new BincodeWriter().Raw(tx.ToBincode()).U64(64).Raw(signature64);
            if (HasTrailer(tx)) w.U128(tx.PriorityTip);
            if (tx.GasLimit > 0) w.U64(tx.GasLimit);
            return w.ToArray();
        }

        public static string SignHex(Transaction tx, BoingKey key, ulong chainId) => Hex.Encode(Sign(tx, key, chainId));
    }
}
