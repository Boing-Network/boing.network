using System;
using System.IO;
using System.Linq;
using System.Threading.Tasks;
using Boing;
using Xunit;

public class DeployTests
{
    private static readonly BoingKey Key = new BoingKey(Enumerable.Repeat((byte)7, 32).ToArray());

    private static string Artifact(string name)
    {
        // tests/bin/<cfg>/net8.0 -> repo root
        var dir = new DirectoryInfo(AppContext.BaseDirectory);
        while (dir != null && !Directory.Exists(Path.Combine(dir.FullName, "docs", "artifacts"))) dir = dir.Parent;
        Assert.NotNull(dir);
        return File.ReadAllText(Path.Combine(dir!.FullName, "docs", "artifacts", name)).Trim();
    }

    [Fact]
    public void TemplateBytecodeMatchesPinnedArtifacts()
    {
        Assert.Equal(TemplateBytecode.MultiTokenDeploy, Artifact("reference-multi-token-v1-deploy.hex"));
        Assert.Equal(TemplateBytecode.MultiTokenRuntime, Artifact("reference-multi-token-v1-runtime.hex"));
        Assert.Equal(TemplateBytecode.SoulboundItemsDeploy, Artifact("reference-soulbound-items-v1-deploy.hex"));
        Assert.Equal(TemplateBytecode.SoulboundItemsRuntime, Artifact("reference-soulbound-items-v1-runtime.hex"));
        Assert.Equal(TemplateBytecode.NftV4Deploy, Artifact("reference-nft-collection-v4-deploy.hex"));
        Assert.Equal(TemplateBytecode.NftV4Runtime, Artifact("reference-nft-collection-v4-runtime.hex"));
    }

    [Fact]
    public void DeployTransactionsMatchTypeScript()
    {
        // buildBoingTokenDeployTransaction({ nonce: 0, version: 4, name: 'Gold', symbol: 'GLD' }) in @boing-network/boing-sdk
        var fungible = new Transaction(0, Key.Address, Deploy.Payload(Template.FungibleV4, "Gold", "GLD"));
        Assert.Equal("0xb005ed4cdd7fb65f361bf651913866b5e15c2c70c07fac11e53e31280bb0285c", Hex.Encode(fungible.Id()));
        Assert.Equal(26104, TxSigning.SignHex(fungible, Key, 6913).Length);
        var v5 = new Transaction(0, Key.Address, Deploy.Payload(Template.FungibleV5, "Gold", "GLD"));
        Assert.Equal("0x763e371a4d3b467411f2d8b571782fa94e96bc03fb301f05328b9d83a24ab9f3", Hex.Encode(v5.Id()));
        Assert.Equal(29588, TxSigning.SignHex(v5, Key, 6913).Length);
        // Soulbound deploy with a name and no symbol.
        var sb = new Transaction(1, Key.Address, Deploy.Payload(Template.SoulboundItems, "Achievements"));
        Assert.Equal("0xe20fe20dceeb8c93c8d3b95149b50451b1239578d515c2dfa4cefd3328a619c6", Hex.Encode(sb.Id()));
        // predictNonceDerivedContractAddress
        Assert.Equal("0xb3a21ed0b44284fffa049d331c93f56a5096a1e880e546b92a0d4a06bb161af7", Hex.Encode(Deploy.PredictAddress(Key.Address, 0)));
        Assert.Equal("token", Deploy.Purpose(Template.FungibleV4));
        Assert.Equal("nft", Deploy.Purpose(Template.NftV4));
        Assert.Throws<ArgumentException>(() => Deploy.Payload(Template.MultiToken, "x", new string('S', 33)));
    }

    [Fact]
    public void MintFirstMatchesTypeScript()
    {
        var alice = Enumerable.Repeat((byte)0xa1, 32).ToArray();
        Assert.Equal(
            "0x0000000000000000000000000000000000000000000000000000000000000002a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a100000000000000000000000000000000000000000000000000000000000003e8",
            Hex.Encode(ReferenceToken.MintFirst(alice, 1000)));
    }

    [Fact]
    public async Task DeployTemplateReturnsPredictedAddress()
    {
        var node = new FakeNode { ChainNonce = 4 };
        var sender = new BoingSender(node, Key) { Simulate = false };
        var (contract, tx) = await sender.DeployTemplateAsync(Template.SoulboundItems, "Achievements", "ACH", waitForReceipt: false);
        Assert.Equal(4UL, tx.Nonce);
        Assert.Equal(Hex.Encode(Deploy.PredictAddress(Key.Address, 4)), contract);
    }
}
