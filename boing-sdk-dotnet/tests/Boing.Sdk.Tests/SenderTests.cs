using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;
using Boing;
using Xunit;

/// <summary>In-memory node: account nonce, per-sender pending cap, and mine() to include pending txs.</summary>
internal sealed class FakeNode : BoingRpcClient
{
    public ulong ChainNonce;
    public int Cap = 4;
    public readonly SortedDictionary<ulong, string> Pending = new SortedDictionary<ulong, string>();
    public readonly List<ulong> Submitted = new List<ulong>();
    public readonly List<ulong> Simulated = new List<ulong>();
    public Func<string, string?>? SimulateError;
    public Exception? FailNextSubmit;

    public FakeNode() : base("http://fake") { }

    public void Mine()
    {
        lock (this)
            while (Pending.Remove(ChainNonce)) ChainNonce++;
    }

    private static ulong NonceOf(string hex) => BitConverter.ToUInt64(Hex.Decode(hex), 0);

    private static JsonElement J(object o) => JsonDocument.Parse(JsonSerializer.Serialize(o)).RootElement.Clone();

    public override Task<JsonElement> CallAsync(string method, object?[] p, CancellationToken ct = default)
    {
        lock (this)
        {
            switch (method)
            {
                case "boing_getNetworkInfo": return Task.FromResult(J(new { chain_id = 6913 }));
                case "boing_getAccount": return Task.FromResult(J(new { balance = "0", nonce = ChainNonce, stake = "0" }));
                case "boing_simulateTransaction":
                {
                    var hex = (string)p[0]!;
                    Simulated.Add(NonceOf(hex));
                    if (NonceOf(hex) != ChainNonce) return Task.FromResult(J(new { success = false, gas_used = 0, error = "Invalid nonce" }));
                    var err = SimulateError?.Invoke(hex);
                    return Task.FromResult(err == null
                        ? J(new { success = true, gas_used = 21000, access_list_covers_suggestion = true })
                        : J(new { success = false, gas_used = 0, error = err }));
                }
                case "boing_submitTransaction":
                {
                    if (FailNextSubmit != null)
                    {
                        var e = FailNextSubmit;
                        FailNextSubmit = null;
                        throw e;
                    }
                    var hex = (string)p[0]!;
                    var n = NonceOf(hex);
                    if (n < ChainNonce) throw new BoingRpcException(-32000, $"stale nonce: account nonce is {ChainNonce}, tx nonce is {n}", method);
                    if (Pending.Count >= Cap) throw new BoingRpcException(-32000, $"Pending limit exceeded: sender has too many pending txs (max {Cap})", method);
                    Pending[n] = hex;
                    Submitted.Add(n);
                    return Task.FromResult(J(new { tx_hash = TxIdFromSignedHex(hex) }));
                }
                default: throw new InvalidOperationException(method);
            }
        }
    }
}

public class SenderTests
{
    private static readonly BoingKey Key = new BoingKey(Enumerable.Repeat((byte)7, 32).ToArray());
    private static readonly string To = "0x" + string.Concat(Enumerable.Repeat("0a", 32));
    private static readonly string Items = "0x" + string.Concat(Enumerable.Repeat("11", 32));

    [Fact]
    public async Task ConcurrentSendsGetConsecutiveNonces()
    {
        var node = new FakeNode { ChainNonce = 5 };
        var s = new BoingSender(node, Key) { Simulate = false };
        var results = await Task.WhenAll(Enumerable.Range(1, 3).Select(i => s.SendTransferAsync(To, i)));
        Assert.Equal(new ulong[] { 5, 6, 7 }, results.Select(r => r.Nonce).OrderBy(n => n));
        Assert.Equal(new ulong[] { 5, 6, 7 }, node.Submitted);
    }

    [Fact]
    public async Task WaitsForInclusionAtMaxPending()
    {
        var node = new FakeNode();
        int delays = 0;
        var s = new BoingSender(node, Key) { Simulate = false, MaxPending = 2, Delay = (t, ct) => { delays++; node.Mine(); return Task.CompletedTask; } };
        for (int i = 0; i < 5; i++) await s.SendTransferAsync(To, 1);
        Assert.Equal(new ulong[] { 0, 1, 2, 3, 4 }, node.Submitted);
        Assert.True(delays > 0);
        Assert.True(node.Pending.Count <= 2);
    }

    [Fact]
    public async Task FailedSendDoesNotUseANonce()
    {
        var node = new FakeNode { FailNextSubmit = new BoingRpcException(-32000, "insufficient balance for fee: have 0, need 1", "boing_submitTransaction") };
        var s = new BoingSender(node, Key) { Simulate = false };
        await Assert.ThrowsAsync<BoingRpcException>(() => s.SendTransferAsync(To, 1));
        Assert.Equal(0UL, (await s.SendTransferAsync(To, 1)).Nonce);
    }

    [Fact]
    public async Task BacksOffOnNodePendingLimit()
    {
        var node = new FakeNode { Cap = 1 };
        var s = new BoingSender(node, Key) { Simulate = false, MaxPending = 4, Delay = (t, ct) => { node.Mine(); return Task.CompletedTask; } };
        for (int i = 0; i < 3; i++) await s.SendContractCallAsync(Items, ReferenceItems.Mint(Key.Address, 1, 1));
        Assert.Equal(new ulong[] { 0, 1, 2 }, node.Submitted);
    }

    [Fact]
    public async Task SimulationFailureThrowsWithoutUsingANonce()
    {
        var fail = true;
        var node = new FakeNode { ChainNonce = 3, SimulateError = _ => fail ? "revert: not admin" : null };
        var s = new BoingSender(node, Key);
        var ex = await Assert.ThrowsAsync<BoingSimulationException>(() => s.SendContractCallAsync(Items, ReferenceItems.Mint(Key.Address, 1, 1)));
        Assert.Contains("not admin", ex.Message);
        fail = false;
        Assert.Equal(3UL, (await s.SendTransferAsync(To, 1)).Nonce);
        Assert.Equal(4UL, (await s.SendTransferAsync(To, 1)).Nonce);
        Assert.All(node.Simulated, n => Assert.Equal(3UL, n));
    }

    [Fact]
    public async Task OnSignedRunsBeforeSubmitAndCanBlockIt()
    {
        var node = new FakeNode();
        var seen = new List<SignedTx>();
        var s = new BoingSender(node, Key) { Simulate = false, OnSigned = t => { seen.Add(t); return Task.CompletedTask; } };
        var r = await s.SendTransferAsync(To, 1, tag: "reward-42");
        Assert.Single(seen);
        Assert.Equal("reward-42", seen[0].Tag);
        Assert.Equal(r.TxId, seen[0].TxId);
        Assert.Equal(seen[0].TxId, BoingRpcClient.TxIdFromSignedHex(seen[0].SignedHex));

        var node2 = new FakeNode();
        var s2 = new BoingSender(node2, Key) { Simulate = false, OnSigned = _ => throw new InvalidOperationException("db down") };
        await Assert.ThrowsAsync<InvalidOperationException>(() => s2.SendTransferAsync(To, 1));
        Assert.Empty(node2.Submitted);
    }

    [Fact]
    public async Task ResubmittingTheSameBytesIsSafe()
    {
        var node = new FakeNode { FailNextSubmit = new BoingRpcException(-32000, "Duplicate transaction", "boing_submitTransaction") };
        var tx = new Transaction(0, Key.Address, new TransferPayload(Hex.Decode32(To), 1));
        var hex = TxSigning.SignHex(tx, Key, 6913);
        Assert.Equal(Hex.Encode(tx.Id()), await node.SubmitTransactionAsync(hex));
    }
}
