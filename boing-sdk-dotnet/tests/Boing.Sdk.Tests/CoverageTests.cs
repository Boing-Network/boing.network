using System;
using System.IO;
using System.Linq;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;
using Xunit;

namespace Boing.Tests
{
    public class CoverageTests
    {
        private static readonly byte[] Id = Enumerable.Repeat((byte)17, 32).ToArray();

        // Same empty vote pairs as the TypeScript wire tests.
        private static byte[] Votes(int prefix)
        {
            var vote = new BincodeWriter().Raw(new byte[prefix]).Bytes(new byte[64]).ToArray();
            return Words.Concat(vote, vote);
        }

        [Fact]
        public void EncodersMatchSharedPayloadBytes()
        {
            var cases = new Payload[]
            {
                NativePayloads.Transfer(Id, 7),
                NativePayloads.ContractCall(Id, Id),
                NativePayloads.ContractDeploy(Id, Id),
                NativePayloads.ContractDeployWithPurpose(Id, "abc", Id, Id),
                NativePayloads.ContractDeployWithPurposeAndMetadata(Id, "abc", Id, "abc", "abc", Id),
                NativePayloads.Bond(7),
                NativePayloads.Unbond(7),
                NativePayloads.ClaimUnbond(),
                NativePayloads.QaPoolVote(Id, QaVote.Allow),
                NativePayloads.Batch(new[] { new TransferPayload(Id, 7) }),
                NativePayloads.ValidatorRegister(Id, new byte[64]),
                NativePayloads.ValidatorDeregister(Id),
                NativePayloads.ValidatorUnjail(Id),
                NativePayloads.NameCommit(Id),
                NativePayloads.NameRegister("abc", Id, Id, 1),
                NativePayloads.NameRenew("abc", 1),
                NativePayloads.NameTransfer("abc", Id),
                NativePayloads.NameSetTarget("abc", Id),
                NativePayloads.NameSetPrimary("abc"),
                NativePayloads.NameRelease("abc"),
                NativePayloads.ContractCallWithValue(Id, Id, 7),
                NativePayloads.PutBlob(3, "abc", Id),
                NativePayloads.BlobAnnounce(Id, 2, 3, "abc"),
                NativePayloads.RenewMediaBlobPin(Id, 2, 3),
                NativePayloads.PayBlobSample(Id, 2, 2),
                NativePayloads.RegisterBlobSampleOffer(Id, 2, 2, 7, 3),
                NativePayloads.SettleBlobSampleMatch(Id, 2, 2, Id),
                NativePayloads.CancelBlobSampleOffer(Id, 2),
                NativePayloads.ChallengeBlobSampleServe(Id, 2, 2, Id),
                NativePayloads.RespondBlobSampleServe(Id, 2, 2, Id, Id, Id, new[] { Id }),
                NativePayloads.SubmitSlashAppeal(3, Id),
                NativePayloads.ResolveSlashAppeal(3, true),
                NativePayloads.ResolveSlashAppealAttested(3, true, new byte[64]),
                NativePayloads.ResolveSlashAppealBlsAggregate(3, true, Id, new byte[96], new[] { new byte[48] }),
                NativePayloads.GrantBlobDownload(Id, Id),
                NativePayloads.RevokeBlobDownload(Id, Id),
                NativePayloads.ReportEquivocation(Votes(72)),
                NativePayloads.GovernancePropose("abc", Id),
                NativePayloads.GovernanceVote(3, true),
                NativePayloads.GovernanceAdvanceCooling(3),
                NativePayloads.ReportLiveness(new byte[52]),
                NativePayloads.BridgeLockToBase(7, 3, new byte[20]),
                NativePayloads.BridgeClaimFromBase(7, 3, Id, 3, Id, new byte[40]),
                NativePayloads.ReportEquivocationV2(Votes(92)),
                NativePayloads.VestingCreate(Id, 7, 3, 3, 2),
                NativePayloads.VestingClaim(3),
                NativePayloads.MultisigCreate(new[] { Id }, 1),
                NativePayloads.MultisigPropose(Id, NativePayloads.MultisigAction.Transfer(Id, 7), 3),
                NativePayloads.MultisigApprove(Id, 3, Id),
                NativePayloads.ReportLivenessV2(new byte[40]),
                NativePayloads.BridgeSetAttestor(Id),
            };
            using var vectors = JsonDocument.Parse(File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "fixtures", "sdk-payloads.json")));
            var entries = vectors.RootElement.EnumerateObject().ToArray();
            Assert.Equal(entries.Length, cases.Length);
            for (int i = 0; i < cases.Length; ++i)
                Assert.Equal("0x" + entries[i].Value.GetString(), Hex.Encode(cases[i].ToBincode()));
        }

        [Fact]
        public void RejectsInvalidFields()
        {
            Assert.Throws<ArgumentException>(() => NativePayloads.MultisigCreate(new[] { Id, Id }, 1));
            Assert.Throws<ArgumentException>(() => NativePayloads.BridgeLockToBase(1, 1, Id));
            Assert.Throws<ArgumentOutOfRangeException>(() => NativePayloads.NameRenew("player", 11));
            Assert.Throws<ArgumentOutOfRangeException>(() => NativePayloads.Bond(-1));
        }

        [Fact]
        public void HashedSlotsMatchRustVectors()
        {
            Assert.Equal("0x8bf38051e2a5b531da41c684fd0a1edb14ba1b113fbc78ee41c060928658e557", Hex.Encode(HashedStorage.FungibleV5Balance(Id)));
            Assert.Equal("0x536bbe7617240a68bd67be56c4c80ab40362125c959b1c9d4ba4f788c4f90a72", Hex.Encode(HashedStorage.MultiTokenV2Balance(Id, 7)));
            Assert.Equal("0xf63b40bd3c3033bdb2a3484cd8cca60e302f290e4792c4d6c1fbb5ab0e3d7075", Hex.Encode(HashedStorage.NftV5Owner(Enumerable.Repeat((byte)0x55, 32).ToArray())));
        }

        [Fact]
        public void NftMintUsesParallelIdAndMetadataArrays()
        {
            var a = Words.U64(1);
            var b = Words.U64(2);
            var x = Words.U64(3);
            var y = Words.U64(4);
            Assert.Equal(Words.Concat(Words.Selector(6), Id, Words.U64(2), a, b, x, y),
                ReferenceNft.MintBatch(Id, new[] { (a, x), (b, y) }));
            Assert.Throws<ArgumentException>(() => ReferenceNft.Transfer(Id, new byte[31]));
            Assert.Equal(Words.Concat(Words.Selector(8), Id, Words.U64(1)), ReferenceNft.SetApprovalForAll(Id, true));
        }

        private sealed class Capture : BoingRpcClient
        {
            public string Last = "";
            public override Task<JsonElement> CallAsync(string method, object?[] parameters, CancellationToken ct = default)
            {
                ct.ThrowIfCancellationRequested();
                Last = method + JsonSerializer.Serialize(parameters);
                return Task.FromResult(default(JsonElement));
            }
        }

        [Fact]
        public async Task ParametersPreserveNestedArraysAndOptionalPositions()
        {
            var rpc = new Capture();
            await rpc.CheckNamesAsync(new[] { "a", "b" });
            Assert.Equal("boing_checkNames[[\"a\",\"b\"]]", rpc.Last);
            await rpc.GovernanceVoteAsync(9, "v", false);
            Assert.Equal("boing_governanceVote[9,\"v\",false]", rpc.Last);
            await rpc.GetTokenMetadataAsync("token");
            Assert.Equal("boing_getTokenMetadata[{\"id\":\"token\"}]", rpc.Last);
            await rpc.SimulateContractCallAsync("contract", "data", atBlock: 12);
            Assert.Equal("boing_simulateContractCall[\"contract\",\"data\",null,12]", rpc.Last);
            await Assert.ThrowsAsync<OperationCanceledException>(() => rpc.GetValidatorsAsync(new CancellationToken(true)));
        }
    }
}
