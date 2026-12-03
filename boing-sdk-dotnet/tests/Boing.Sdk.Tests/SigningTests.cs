using System;
using System.IO;
using System.Linq;
using System.Numerics;
using System.Text.Json;
using Boing;
using Xunit;

public class SigningTests
{
    private static JsonElement Fixture()
    {
        var path = Path.Combine(AppContext.BaseDirectory, "fixtures", "tx-signing-golden-vectors.json");
        return JsonDocument.Parse(File.ReadAllText(path)).RootElement;
    }

    private static string H(byte[] b) => Hex.Encode(b).Substring(2);

    public static TheoryData<string> VectorNames()
    {
        var d = new TheoryData<string>();
        foreach (var v in Fixture().GetProperty("vectors").EnumerateArray()) d.Add(v.GetProperty("name").GetString()!);
        return d;
    }

    [Theory]
    [MemberData(nameof(VectorNames))]
    public void MatchesRustGoldenVector(string name)
    {
        var f = Fixture();
        var v = f.GetProperty("vectors").EnumerateArray().Single(x => x.GetProperty("name").GetString() == name);
        var key = BoingKey.FromHex(f.GetProperty("signer_seed_hex").GetString()!);
        Assert.Equal(f.GetProperty("signer_public_key_hex").GetString(), H(key.Address));

        var p = v.GetProperty("payload");
        Payload payload = p.GetProperty("kind").GetString() switch
        {
            "transfer" => new TransferPayload(Hex.Decode32(p.GetProperty("to").GetString()!), BigInteger.Parse(p.GetProperty("amount").GetString()!)),
            "contractCall" => new ContractCallPayload(Hex.Decode32(p.GetProperty("contract").GetString()!), Hex.Decode(p.GetProperty("calldata").GetString()!)),
            var k => throw new InvalidOperationException(k),
        };
        var al = v.GetProperty("access_list");
        var accessList = new AccessList(
            al.GetProperty("read").EnumerateArray().Select(x => Hex.Decode32(x.GetString()!)),
            al.GetProperty("write").EnumerateArray().Select(x => Hex.Decode32(x.GetString()!)));
        var tx = new Transaction(ulong.Parse(v.GetProperty("nonce").GetString()!), Hex.Decode32(v.GetProperty("sender").GetString()!), payload, accessList)
        {
            PriorityTip = BigInteger.Parse(v.GetProperty("priority_tip").GetString()!),
            GasLimit = ulong.Parse(v.GetProperty("gas_limit").GetString()!),
        };
        var chainId = v.GetProperty("chain_id").GetUInt64();

        Assert.Equal(v.GetProperty("payload_bincode_hex").GetString(), H(payload.ToBincode()));
        Assert.Equal(v.GetProperty("access_list_bincode_hex").GetString(), H(accessList.ToBincode()));
        Assert.Equal(v.GetProperty("domain").GetString(), TxSigning.DomainFor(tx));
        Assert.Equal(v.GetProperty("preimage_hex").GetString(), H(TxSigning.Preimage(tx, chainId)));
        Assert.Equal(v.GetProperty("signing_digest_hex").GetString(), H(TxSigning.Digest(tx, chainId)));
        var signed = TxSigning.Sign(tx, key, chainId);
        Assert.Equal(v.GetProperty("signed_tx_bincode_hex").GetString(), H(signed));
        Assert.Equal(Hex.Encode(tx.Id()), BoingRpcClient.TxIdFromSignedHex(Hex.Encode(signed)));
    }

    [Fact]
    public void MatchesDocsSiteVectorAndTypeScriptTxId()
    {
        // docs-site "Sign without the SDK" and docs/BOING-SIGNED-TRANSACTION-ENCODING.md
        var key = new BoingKey(Enumerable.Repeat((byte)7, 32).ToArray());
        Assert.Equal("0xea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c", key.AddressHex);
        var tx = new Transaction(3, key.Address, new TransferPayload(Enumerable.Repeat((byte)9, 32).ToArray(), 5), new AccessList());
        Assert.Equal("d88a23702aa0c376d9e0f3b6a2c2948058fecda14b95d26843f5f902ece87899", H(TxSigning.Digest(tx, 6913)));
        Assert.Equal(
            "0x0300000000000000ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c0000000009090909090909090909090909090909090909090909090909090909090909090500000000000000000000000000000000000000000000000000000000000000400000000000000032298408431b5d341b380d6677f6a42d8c359026411d62bf5f7bdf12858d4990a1a7add651ae8edad6456f557833beed5167eced1509afe9bfcd5aac830ac807",
            TxSigning.SignHex(tx, key, 6913));
        // transactionIdFromSignedTransactionHex in @boing-network/boing-sdk
        Assert.Equal("0x781e5831eb7cc7aa79fb0111a86df1276dd7782ecdae1ca2b6cb9b59912e70c7", Hex.Encode(tx.Id()));
    }

    [Fact]
    public void BatchAndValuePayloadsMatchTypeScript()
    {
        var batch = new BatchPayload(new Payload[]
        {
            new TransferPayload(Enumerable.Repeat((byte)1, 32).ToArray(), 2),
            new ContractCallPayload(Enumerable.Repeat((byte)2, 32).ToArray(), new byte[] { 1, 2, 3 }),
        });
        Assert.Equal(
            "0x090000000200000000000000000000000101010101010101010101010101010101010101010101010101010101010101020000000000000000000000000000000100000002020202020202020202020202020202020202020202020202020202020202020300000000000000010203",
            Hex.Encode(batch.ToBincode()));
        var cwv = new ContractCallWithValuePayload(Enumerable.Repeat((byte)2, 32).ToArray(), new byte[] { 9 }, 7);
        Assert.Equal(
            "0x14000000020202020202020202020202020202020202020202020202020202020202020201000000000000000907000000000000000000000000000000",
            Hex.Encode(cwv.ToBincode()));
        Assert.Throws<ArgumentException>(() => new BatchPayload(Enumerable.Range(0, 17).Select(_ => (Payload)new TransferPayload(new byte[32], 1))));
        Assert.Throws<ArgumentOutOfRangeException>(() => new TransferPayload(new byte[32], BincodeWriter.U128Max + 1).ToBincode());
    }

    [Fact]
    public void WalletSignInVerifiesLikeBoingExpress()
    {
        var key = new BoingKey(Enumerable.Repeat((byte)7, 32).ToArray());
        const string msg = "Sign in to My Game\nNonce: 42";
        // Signature produced by @noble/ed25519 over BLAKE3(utf8(msg)), as boing_signMessage does.
        const string sig = "0xe5872c5a20230b9e3d3449a473b6b0fe64f57d861e43c4cffaf64cdb88e00fbd80ed456600d360da3980175928196a08537e857c5398519377f4dc774a55d103";
        Assert.Equal(sig, Hex.Encode(key.SignMessage(msg)));
        Assert.True(BoingKey.VerifyMessage(key.AddressHex, msg, sig));
        Assert.False(BoingKey.VerifyMessage(key.AddressHex, msg + "!", sig));
        Assert.False(BoingKey.VerifyMessage(BoingKey.Generate().AddressHex, msg, sig));
        Assert.False(BoingKey.VerifyMessage(key.AddressHex, msg, "0x1234"));
    }

    [Fact]
    public void ReferenceItemsMatchRustGoldenKeysAndLayout()
    {
        var alice = Enumerable.Repeat((byte)0xa1, 32).ToArray();
        Assert.Equal("0xe3eee8efe6fef3e4e7ecf5fee3e0edfef790a1a1a1a1a1a10000000000000007", Hex.Encode(ReferenceItems.BalanceKey(alice, 7)));
        var mint = ReferenceItems.Mint(alice, 7, 3);
        Assert.Equal(128, mint.Length);
        Assert.Equal(ReferenceItems.SelMint, mint[31]);
        Assert.Equal(3, mint[127]);
        Assert.Equal(7, mint[95]);
        Assert.Equal(ReferenceItems.SelBurn, ReferenceItems.Burn(alice, 7, 1)[31]);
        var batch = ReferenceItems.MintBatch(alice, new (ulong, BigInteger)[] { (1, 10), (2, 5) });
        Assert.Equal(96 + 64 * 2, batch.Length);
        Assert.Equal(2, batch[95]);
        Assert.Equal(96, ReferenceToken.Transfer(alice, 1).Length);
        var word = Words.U128(BigInteger.Parse("340282366920938463463374607431768211455"));
        Assert.Equal(BincodeWriter.U128Max, Words.ToU128(word));
    }
}
