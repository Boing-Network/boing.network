using System;
using System.Collections.Generic;
using System.Linq;
using System.Numerics;
using System.Text;

namespace Boing
{
    public enum QaVote : uint { Allow, Reject, Abstain }

    /// <summary>Native payloads in node discriminant order. Supply base units, raw account
    /// bytes and, for consensus reports and bridge claims, already encoded evidence.
    /// Encoding does not imply activation. Simulate against the target network before sending.</summary>
    public static class NativePayloads
    {
        private sealed class Encoded : Payload
        {
            private readonly byte[] _bytes;
            private readonly byte[][] _accounts;

            internal Encoded(BincodeWriter writer, params byte[][] accounts)
            {
                _bytes = writer.ToArray();
                _accounts = accounts.Select(a => a.ToArray()).ToArray();
            }

            internal override void Encode(BincodeWriter writer) => writer.Raw(_bytes);
            public override IReadOnlyList<byte[]> TouchedAccounts() => _accounts;
        }

        private static BincodeWriter Start(uint variant) => new BincodeWriter().U32(variant);
        private static byte Flag(bool value) => (byte)(value ? 1 : 0);
        private static byte[] Fixed(byte[] value, int size) =>
            value != null && value.Length == size ? value : throw new ArgumentException($"Expected {size} bytes");
        private static byte[] Evidence(byte[] value) =>
            value != null && value.Length > 0 ? value : throw new ArgumentException("Missing encoded evidence");
        private static byte Years(byte years) =>
            years >= 1 && years <= 10 ? years : throw new ArgumentOutOfRangeException(nameof(years));
        private static byte[] OptionalString(string? value) =>
            value == null ? new byte[] { 0 } : new BincodeWriter().U8(1).Str(value).ToArray();
        private static byte[] OptionalBytes(byte[]? value) =>
            value == null ? new byte[] { 0 } : new BincodeWriter().U8(1).Bytes(value).ToArray();
        private static byte[] Salt(byte[]? value) =>
            value == null ? new byte[] { 0 } : new BincodeWriter().U8(1).Fixed32(value).ToArray();

        // null selects Forever. A prunable blob carries its TTL in blocks.
        private static byte[] Retention(ulong? ttlBlocks) =>
            ttlBlocks.HasValue ? Start(0).U64(ttlBlocks.Value).ToArray() : Start(1).ToArray();

        private static byte[] PublicKeys(IReadOnlyList<byte[]> keys)
        {
            var w = new BincodeWriter().U64((ulong)keys.Count);
            foreach (var key in keys) w.Raw(Fixed(key, 48));
            return w.ToArray();
        }

        private static byte[] Owners(IReadOnlyList<byte[]> owners, byte threshold)
        {
            if (owners.Count > 16 || threshold < 1 || threshold > owners.Count ||
                owners.Select(x => Convert.ToBase64String(x)).Distinct().Count() != owners.Count)
                throw new ArgumentException("Expected 1–16 distinct owners and a valid threshold");
            return new BincodeWriter().AccountIds(owners).U8(threshold).ToArray();
        }

        public sealed class MultisigAction
        {
            internal byte[] Bytes { get; }
            internal byte[][] Accounts { get; }
            private MultisigAction(byte[] bytes, params byte[][] accounts)
            {
                Bytes = bytes;
                Accounts = accounts;
            }

            public static MultisigAction Transfer(byte[] to, BigInteger amount) =>
                new MultisigAction(Start(0).Fixed32(to).U128(amount).ToArray(), to.ToArray());

            public static MultisigAction SetOwners(IReadOnlyList<byte[]> owners, byte threshold) =>
                new MultisigAction(Start(1).Raw(Owners(owners, threshold)).ToArray());

            public byte[] Hash() =>
                Blake3.Hash(Encoding.UTF8.GetBytes("boing.multisig.action.v1\0").Concat(Bytes).ToArray());
        }

        public static Payload Transfer(byte[] to, BigInteger amount) =>
            new TransferPayload(to, amount);

        public static Payload ContractCall(byte[] contract, byte[] calldata) =>
            new ContractCallPayload(contract, calldata);

        public static Payload ContractDeploy(byte[] bytecode, byte[]? create2Salt = null) =>
            new Encoded(Start(2).Bytes(bytecode).Raw(Salt(create2Salt)));

        public static Payload ContractDeployWithPurpose(byte[] bytecode, string purposeCategory, byte[]? descriptionHash, byte[]? create2Salt = null) =>
            new Encoded(Start(3).Bytes(bytecode).Str(purposeCategory).Raw(OptionalBytes(descriptionHash)).Raw(Salt(create2Salt)));

        public static Payload ContractDeployWithPurposeAndMetadata(byte[] bytecode, string purposeCategory, byte[]? descriptionHash, string? assetName, string? assetSymbol, byte[]? create2Salt = null) =>
            new Encoded(Start(4).Bytes(bytecode).Str(purposeCategory).Raw(OptionalBytes(descriptionHash)).Raw(OptionalString(assetName)).Raw(OptionalString(assetSymbol)).Raw(Salt(create2Salt)));

        public static Payload Bond(BigInteger amount) =>
            new Encoded(Start(5).U128(amount));

        public static Payload Unbond(BigInteger amount) =>
            new Encoded(Start(6).U128(amount));

        public static Payload ClaimUnbond() =>
            new Encoded(Start(7));

        public static Payload QaPoolVote(byte[] subject, QaVote vote)
        {
            if (!Enum.IsDefined(typeof(QaVote), vote)) throw new ArgumentOutOfRangeException(nameof(vote));
            return new Encoded(Start(8).Fixed32(subject).U32((uint)vote));
        }

        public static Payload Batch(IEnumerable<Payload> calls) =>
            new BatchPayload(calls);

        public static Payload ValidatorRegister(byte[] nodeId, byte[] nodeSignature) =>
            new Encoded(Start(10).Fixed32(nodeId).Bytes(Fixed(nodeSignature, 64)), nodeId);

        public static Payload ValidatorDeregister(byte[] nodeId) =>
            new Encoded(Start(11).Fixed32(nodeId), nodeId);

        public static Payload ValidatorUnjail(byte[] nodeId) =>
            new Encoded(Start(12).Fixed32(nodeId), nodeId);

        public static Payload NameCommit(byte[] commitment) =>
            new Encoded(Start(13).Fixed32(commitment));

        public static Payload NameRegister(string name, byte[] salt, byte[] target, byte years) =>
            new Encoded(Start(14).Str(name).Fixed32(salt).Fixed32(target).U8(Years(years)), target);

        public static Payload NameRenew(string name, byte years) =>
            new Encoded(Start(15).Str(name).U8(Years(years)));

        public static Payload NameTransfer(string name, byte[] newOwner) =>
            new Encoded(Start(16).Str(name).Fixed32(newOwner), newOwner);

        public static Payload NameSetTarget(string name, byte[] target) =>
            new Encoded(Start(17).Str(name).Fixed32(target), target);

        public static Payload NameSetPrimary(string? name) =>
            new Encoded(Start(18).Raw(OptionalString(name)));

        public static Payload NameRelease(string name) =>
            new Encoded(Start(19).Str(name));

        public static Payload ContractCallWithValue(byte[] contract, byte[] calldata, BigInteger value) =>
            new ContractCallWithValuePayload(contract, calldata, value);

        public static Payload PutBlob(ulong? ttlBlocks, string contentType, byte[] data) =>
            new Encoded(Start(21).Raw(Retention(ttlBlocks)).Str(contentType).Bytes(data));

        public static Payload BlobAnnounce(byte[] blobId, uint size, ulong? ttlBlocks, string contentType) =>
            new Encoded(Start(22).Fixed32(blobId).U32(size).Raw(Retention(ttlBlocks)).Str(contentType));

        public static Payload RenewMediaBlobPin(byte[] blobId, uint size, ulong extendBlocks) =>
            new Encoded(Start(23).Fixed32(blobId).U32(size).U64(extendBlocks));

        public static Payload PayBlobSample(byte[] blobId, uint chunkIndex, uint chunkCount) =>
            new Encoded(Start(24).Fixed32(blobId).U32(chunkIndex).U32(chunkCount));

        public static Payload RegisterBlobSampleOffer(byte[] blobId, uint chunkIndex, uint chunkCount, BigInteger askFee, ulong expiresAtHeight) =>
            new Encoded(Start(25).Fixed32(blobId).U32(chunkIndex).U32(chunkCount).U128(askFee).U64(expiresAtHeight));

        public static Payload SettleBlobSampleMatch(byte[] blobId, uint chunkIndex, uint chunkCount, byte[] provider) =>
            new Encoded(Start(26).Fixed32(blobId).U32(chunkIndex).U32(chunkCount).Fixed32(provider), provider);

        public static Payload CancelBlobSampleOffer(byte[] blobId, uint chunkIndex) =>
            new Encoded(Start(27).Fixed32(blobId).U32(chunkIndex));

        public static Payload ChallengeBlobSampleServe(byte[] blobId, uint chunkIndex, uint chunkCount, byte[] provider) =>
            new Encoded(Start(28).Fixed32(blobId).U32(chunkIndex).U32(chunkCount).Fixed32(provider), provider);

        public static Payload RespondBlobSampleServe(byte[] blobId, uint chunkIndex, uint chunkCount, byte[] challenger, byte[] chunkHash, byte[] chunksRoot, IReadOnlyList<byte[]> siblings) =>
            new Encoded(Start(29).Fixed32(blobId).U32(chunkIndex).U32(chunkCount).Fixed32(challenger).Fixed32(chunkHash).Fixed32(chunksRoot).AccountIds(siblings), challenger);

        public static Payload SubmitSlashAppeal(ulong slashId, byte[] evidence) =>
            new Encoded(Start(30).U64(slashId).Bytes(evidence));

        public static Payload ResolveSlashAppeal(ulong appealId, bool approved) =>
            new Encoded(Start(31).U64(appealId).U8(Flag(approved)));

        public static Payload ResolveSlashAppealAttested(ulong appealId, bool approved, byte[] ballotSignature) =>
            new Encoded(Start(32).U64(appealId).U8(Flag(approved)).Raw(Fixed(ballotSignature, 64)));

        public static Payload ResolveSlashAppealBlsAggregate(ulong appealId, bool approved, byte[] signerBitset, byte[] aggregateSignature, IReadOnlyList<byte[]> signerBlsPubkeys) =>
            new Encoded(Start(33).U64(appealId).U8(Flag(approved)).Bytes(signerBitset).Raw(Fixed(aggregateSignature, 96)).Raw(PublicKeys(signerBlsPubkeys)));

        public static Payload GrantBlobDownload(byte[] blobId, byte[] grantee) =>
            new Encoded(Start(34).Fixed32(blobId).Fixed32(grantee), grantee);

        public static Payload RevokeBlobDownload(byte[] blobId, byte[] grantee) =>
            new Encoded(Start(35).Fixed32(blobId).Fixed32(grantee), grantee);

        public static Payload ReportEquivocation(byte[] evidence) =>
            new Encoded(Start(36).Raw(Evidence(evidence)));

        public static Payload GovernancePropose(string targetKey, byte[] targetValue) =>
            new Encoded(Start(37).Str(targetKey).Bytes(targetValue));

        public static Payload GovernanceVote(ulong proposalId, bool approve) =>
            new Encoded(Start(38).U64(proposalId).U8(Flag(approve)));

        public static Payload GovernanceAdvanceCooling(ulong proposalId) =>
            new Encoded(Start(39).U64(proposalId));

        public static Payload ReportLiveness(byte[] evidence) =>
            new Encoded(Start(40).Raw(Evidence(evidence)));

        public static Payload BridgeLockToBase(BigInteger amount, ulong destChainId, byte[] destRecipient) =>
            new Encoded(Start(41).U128(amount).U64(destChainId).Raw(Fixed(destRecipient, 20)));

        public static Payload BridgeClaimFromBase(BigInteger amount, ulong sourceChainId, byte[] burnId, ulong burnNonce, byte[] recipient, byte[] evidence) =>
            new Encoded(Start(42).U128(amount).U64(sourceChainId).Fixed32(burnId).U64(burnNonce).Fixed32(recipient).Raw(Evidence(evidence)), recipient);

        public static Payload ReportEquivocationV2(byte[] evidence) =>
            new Encoded(Start(43).Raw(Evidence(evidence)));

        public static Payload VestingCreate(byte[] beneficiary, BigInteger amount, ulong firstUnlockTime, ulong periodSecs, uint periodCount)
        {
            if (amount <= 0 || periodCount < 1 || periodCount > 1200) throw new ArgumentException("Invalid vesting amount or period count");
            return new Encoded(Start(44).Fixed32(beneficiary).U128(amount).U64(firstUnlockTime).U64(periodSecs).U32(periodCount), beneficiary);
        }

        public static Payload VestingClaim(ulong scheduleId) =>
            new Encoded(Start(45).U64(scheduleId));

        public static Payload MultisigCreate(IReadOnlyList<byte[]> owners, byte threshold) =>
            new Encoded(Start(46).Raw(Owners(owners, threshold)));

        public static Payload MultisigPropose(byte[] multisig, MultisigAction action, ulong expiresAt) =>
            new Encoded(Start(47).Fixed32(multisig).Raw(action.Bytes).U64(expiresAt), action.Accounts.Prepend(multisig).ToArray());

        public static Payload MultisigApprove(byte[] multisig, ulong proposalId, byte[] actionHash) =>
            new Encoded(Start(48).Fixed32(multisig).U64(proposalId).Fixed32(actionHash), multisig);

        public static Payload ReportLivenessV2(byte[] evidence) =>
            new Encoded(Start(49).Raw(Evidence(evidence)));

        public static Payload BridgeSetAttestor(byte[] attestor) =>
            new Encoded(Start(50).Fixed32(attestor), attestor);
    }
}
