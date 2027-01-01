using System.Numerics;
using System.Threading;
using System.Threading.Tasks;

namespace Boing
{
    /// <summary>Use only for templates with hashed slots. Legacy contracts keep their original layout.</summary>
    public static class HashedStorage
    {
        private static byte[] Key(string tag, params byte[][] parts)
        {
            var w = new BincodeWriter().Raw(Words.Tag(tag));
            foreach (var part in parts) w.Fixed32(part);
            return Blake3.Hash(w.ToArray());
        }

        public static byte[] FungibleV5Balance(byte[] holder) => Key("BOING_REF_FUNGIBLE_BAL_V5", holder);
        public static byte[] FungibleV5Allowance(byte[] owner, byte[] spender) => Key("BOING_REF_FUNGIBLE_ALW_V5", owner, spender);
        public static byte[] SecuredV3Balance(byte[] holder) => Key("BOING_REF_SECURED_BAL_V3", holder);
        public static byte[] SecuredV3Deny(byte[] holder) => Key("BOING_REF_SECURED_DENY_V3", holder);
        public static byte[] SecuredV3Cooldown(byte[] holder) => Key("BOING_REF_SECURED_COOLDOWN_V3", holder);
        public static byte[] LpShareV3Balance(byte[] holder) => Key("BOING_LP_SHARE_BAL_V3", holder);
        public static byte[] LpVaultV4Share(byte[] holder) => Key("BOING_LP_VAULT_SHARES_V4", holder);
        public static byte[] MultiTokenV2Balance(byte[] holder, ulong itemId) => Key("BOING_REFMT_BAL_V2", holder, Words.U64(itemId));
        public static byte[] NftV5Owner(byte[] tokenId) => Key("BOING_REFNFT_OWNER_V5", tokenId);
        public static byte[] NftV5Metadata(byte[] tokenId) => Key("BOING_REFNFT_METADATA_V5", tokenId);
        public static byte[] NftV5Approved(byte[] tokenId) => Key("BOING_REFNFT_APPROVED_V5", tokenId);
        public static byte[] NftV5Frozen(byte[] tokenId) => Key("BOING_REFNFT_FROZEN_V5", tokenId);
        public static byte[] NftV5Operator(byte[] owner, byte[] operatorId) => Key("BOING_REFNFT_OPERATOR_V5", owner, operatorId);

        public static async Task<BigInteger> GetItemBalanceAsync(BoingRpcClient rpc, string contract, string holder, ulong itemId, CancellationToken ct = default) =>
            Words.ToU128(await rpc.GetContractStorageAsync(contract, MultiTokenV2Balance(Hex.Decode32(holder), itemId), ct).ConfigureAwait(false));

        public static async Task<BigInteger> GetTokenBalanceAsync(BoingRpcClient rpc, string contract, string holder, CancellationToken ct = default) =>
            Words.ToU128(await rpc.GetContractStorageAsync(contract, FungibleV5Balance(Hex.Decode32(holder)), ct).ConfigureAwait(false));
    }
}
