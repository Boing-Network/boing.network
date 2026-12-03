using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Net.Http;
using System.Numerics;
using System.Text;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;

namespace Boing
{
    /// <summary>A JSON-RPC error from the node (<c>code</c>, <c>message</c>, optional <c>data</c>).</summary>
    public sealed class BoingRpcException : Exception
    {
        public int Code { get; }
        public string Method { get; }
        public JsonElement? RpcData { get; }

        public BoingRpcException(int code, string message, string method, JsonElement? data = null)
            : base($"{method}: {message} (code {code})")
        {
            Code = code;
            Method = method;
            RpcData = data;
            RpcMessage = message;
        }

        /// <summary>The node's message without the method prefix.</summary>
        public string RpcMessage { get; }

        /// <summary>Same signed bytes are already in the mempool (treat as success).</summary>
        public bool IsAlreadyInMempool =>
            (RpcData.HasValue && RpcData.Value.ValueKind == JsonValueKind.Object && RpcData.Value.TryGetProperty("reason", out var r) &&
             r.ValueKind == JsonValueKind.String && r.GetString() == "already_in_mempool") ||
            (Code == -32000 && RpcMessage.IndexOf("duplicate transaction", StringComparison.OrdinalIgnoreCase) >= 0);

        /// <summary><c>stale nonce: account nonce is N, tx nonce is M</c>.</summary>
        public bool IsStaleNonce => RpcMessage.IndexOf("stale nonce", StringComparison.OrdinalIgnoreCase) >= 0;

        /// <summary>Per-sender pending caps (pending or free-tx pending limit exceeded).</summary>
        public bool IsPendingLimit => RpcMessage.IndexOf("pending limit exceeded", StringComparison.OrdinalIgnoreCase) >= 0;
    }

    public sealed class AccountInfo
    {
        public BigInteger Balance { get; set; }
        public ulong Nonce { get; set; }
        public BigInteger Stake { get; set; }
    }

    public sealed class SimulationResult
    {
        public bool Success { get; set; }
        public string? Error { get; set; }
        public ulong GasUsed { get; set; }
        public string? ReturnData { get; set; }
        public bool? AccessListCoversSuggestion { get; set; }
        public List<byte[]> SuggestedRead { get; } = new List<byte[]>();
        public List<byte[]> SuggestedWrite { get; } = new List<byte[]>();
        public JsonElement Raw { get; set; }
    }

    public sealed class Receipt
    {
        public string TxId { get; set; } = "";
        public ulong BlockHeight { get; set; }
        public bool Success { get; set; }
        public ulong GasUsed { get; set; }
        public string ReturnData { get; set; } = "0x";
        public string? Error { get; set; }
        /// <summary>The full receipt JSON (logs and any newer fields).</summary>
        public JsonElement Raw { get; set; }
    }

    /// <summary>
    /// Minimal Boing JSON-RPC client. Every method maps to one RPC call; <see cref="CallAsync"/> reaches any
    /// method the node supports (see docs/RPC-API-SPEC.md).
    /// </summary>
    public class BoingRpcClient
    {
        public const string TestnetUrl = "https://testnet-rpc.boing.network/";

        private readonly HttpClient _http;
        private readonly string _url;
        private long _id;
        private ulong? _chainId;

        public BoingRpcClient(string url = TestnetUrl, HttpClient? http = null)
        {
            _url = url;
            _http = http ?? new HttpClient { Timeout = TimeSpan.FromSeconds(30) };
        }

        /// <summary>Send any JSON-RPC method. Returns the <c>result</c> element (cloned).</summary>
        public virtual async Task<JsonElement> CallAsync(string method, object?[] parameters, CancellationToken ct = default)
        {
            var id = Interlocked.Increment(ref _id);
            var body = JsonSerializer.Serialize(new Dictionary<string, object?>
            {
                ["jsonrpc"] = "2.0",
                ["id"] = id,
                ["method"] = method,
                ["params"] = parameters,
            });
            using (var req = new HttpRequestMessage(HttpMethod.Post, _url) { Content = new StringContent(body, Encoding.UTF8, "application/json") })
            using (var res = await _http.SendAsync(req, ct).ConfigureAwait(false))
            {
                var text = await res.Content.ReadAsStringAsync().ConfigureAwait(false);
                if (!res.IsSuccessStatusCode && string.IsNullOrWhiteSpace(text))
                    throw new BoingRpcException((int)res.StatusCode, $"HTTP {(int)res.StatusCode}", method);
                JsonDocument doc;
                try
                {
                    doc = JsonDocument.Parse(text);
                }
                catch (JsonException)
                {
                    throw new BoingRpcException((int)res.StatusCode, $"HTTP {(int)res.StatusCode}: non-JSON response", method);
                }
                using (doc)
                {
                    var root = doc.RootElement;
                    if (root.TryGetProperty("error", out var err) && err.ValueKind == JsonValueKind.Object)
                    {
                        var code = err.TryGetProperty("code", out var c) && c.TryGetInt32(out var ci) ? ci : -32000;
                        var msg = err.TryGetProperty("message", out var m) ? m.GetString() ?? "" : "";
                        JsonElement? data = err.TryGetProperty("data", out var d) ? d.Clone() : (JsonElement?)null;
                        throw new BoingRpcException(code, msg, method, data);
                    }
                    if (!res.IsSuccessStatusCode) throw new BoingRpcException((int)res.StatusCode, $"HTTP {(int)res.StatusCode}", method);
                    return root.TryGetProperty("result", out var result) ? result.Clone() : default;
                }
            }
        }

        /// <summary>Chain id from <c>boing_getNetworkInfo</c> (cached): 6913 testnet, 6914 mainnet.</summary>
        public async Task<ulong> GetChainIdAsync(CancellationToken ct = default)
        {
            if (_chainId.HasValue) return _chainId.Value;
            var info = await CallAsync("boing_getNetworkInfo", Array.Empty<object>(), ct).ConfigureAwait(false);
            _chainId = ReadU64(info.GetProperty("chain_id"));
            return _chainId.Value;
        }

        public Task<JsonElement> GetNetworkInfoAsync(CancellationToken ct = default) =>
            CallAsync("boing_getNetworkInfo", Array.Empty<object>(), ct);

        public async Task<AccountInfo> GetAccountAsync(string addressHex, CancellationToken ct = default)
        {
            var r = await CallAsync("boing_getAccount", new object[] { Norm32(addressHex) }, ct).ConfigureAwait(false);
            return new AccountInfo
            {
                Balance = ReadBig(r, "balance"),
                Nonce = r.TryGetProperty("nonce", out var n) ? ReadU64(n) : 0,
                Stake = ReadBig(r, "stake"),
            };
        }

        public async Task<SimulationResult> SimulateTransactionAsync(string signedHex, CancellationToken ct = default)
        {
            var r = await CallAsync("boing_simulateTransaction", new object[] { signedHex }, ct).ConfigureAwait(false);
            var s = new SimulationResult
            {
                Raw = r,
                Success = r.TryGetProperty("success", out var ok) && ok.ValueKind == JsonValueKind.True,
                Error = r.TryGetProperty("error", out var e) && e.ValueKind == JsonValueKind.String ? e.GetString() : null,
                GasUsed = r.TryGetProperty("gas_used", out var g) ? ReadU64(g) : 0,
                ReturnData = r.TryGetProperty("return_data", out var rd) && rd.ValueKind == JsonValueKind.String ? rd.GetString() : null,
            };
            if (r.TryGetProperty("access_list_covers_suggestion", out var cov) && (cov.ValueKind == JsonValueKind.True || cov.ValueKind == JsonValueKind.False))
                s.AccessListCoversSuggestion = cov.GetBoolean();
            if (r.TryGetProperty("suggested_access_list", out var sal) && sal.ValueKind == JsonValueKind.Object)
            {
                if (sal.TryGetProperty("read", out var rr)) s.SuggestedRead.AddRange(rr.EnumerateArray().Select(x => Hex.Decode32(x.GetString()!)));
                if (sal.TryGetProperty("write", out var ww)) s.SuggestedWrite.AddRange(ww.EnumerateArray().Select(x => Hex.Decode32(x.GetString()!)));
            }
            return s;
        }

        /// <summary>
        /// Submit signed bytes. Returns the tx id. A "duplicate transaction" answer means the same bytes are already
        /// pending, so it also returns the id instead of throwing (safe to resubmit after a crash).
        /// </summary>
        public async Task<string> SubmitTransactionAsync(string signedHex, CancellationToken ct = default)
        {
            try
            {
                var r = await CallAsync("boing_submitTransaction", new object[] { signedHex }, ct).ConfigureAwait(false);
                foreach (var key in new[] { "tx_id", "tx_hash" })
                {
                    if (r.ValueKind == JsonValueKind.Object && r.TryGetProperty(key, out var h) && h.ValueKind == JsonValueKind.String && IsHash(h.GetString()!))
                        return h.GetString()!.ToLowerInvariant();
                }
            }
            catch (BoingRpcException e) when (e.IsAlreadyInMempool)
            {
            }
            return TxIdFromSignedHex(signedHex);
        }

        public async Task<Receipt?> GetTransactionReceiptAsync(string txIdHex, CancellationToken ct = default)
        {
            var r = await CallAsync("boing_getTransactionReceipt", new object[] { Norm32(txIdHex) }, ct).ConfigureAwait(false);
            if (r.ValueKind != JsonValueKind.Object) return null;
            return new Receipt
            {
                Raw = r,
                TxId = r.TryGetProperty("tx_id", out var id) ? id.GetString() ?? "" : "",
                BlockHeight = r.TryGetProperty("block_height", out var bh) ? ReadU64(bh) : 0,
                Success = r.TryGetProperty("success", out var s) && s.ValueKind == JsonValueKind.True,
                GasUsed = r.TryGetProperty("gas_used", out var g) ? ReadU64(g) : 0,
                ReturnData = r.TryGetProperty("return_data", out var rd) ? rd.GetString() ?? "0x" : "0x",
                Error = r.TryGetProperty("error", out var e) && e.ValueKind == JsonValueKind.String ? e.GetString() : null,
            };
        }

        /// <summary>Poll until the tx is included (about one 2 s block). Finality is immediate on commit.</summary>
        public async Task<Receipt> WaitForReceiptAsync(string txIdHex, TimeSpan? timeout = null, TimeSpan? interval = null, CancellationToken ct = default)
        {
            var deadline = DateTime.UtcNow + (timeout ?? TimeSpan.FromSeconds(60));
            for (;;)
            {
                var r = await GetTransactionReceiptAsync(txIdHex, ct).ConfigureAwait(false);
                if (r != null) return r;
                if (DateTime.UtcNow >= deadline) throw new TimeoutException($"no receipt for {txIdHex}");
                await Task.Delay(interval ?? TimeSpan.FromSeconds(1), ct).ConfigureAwait(false);
            }
        }

        /// <summary>One 32-byte storage word (<c>boing_getContractStorage</c>); missing slots read as zero.</summary>
        public async Task<byte[]> GetContractStorageAsync(string contractHex, byte[] key32, CancellationToken ct = default)
        {
            var r = await CallAsync("boing_getContractStorage", new object[] { Norm32(contractHex), Hex.Encode(key32) }, ct).ConfigureAwait(false);
            var v = r.ValueKind == JsonValueKind.Object && r.TryGetProperty("value", out var val) ? val.GetString() : r.ValueKind == JsonValueKind.String ? r.GetString() : null;
            return v == null ? new byte[32] : Hex.Decode32(v);
        }

        /// <summary>Resolve <c>name.boing</c> to an address (active names only), or null.</summary>
        public async Task<string?> ResolveNameAsync(string name, CancellationToken ct = default)
        {
            var r = await CallAsync("boing_resolveName", new object[] { name }, ct).ConfigureAwait(false);
            return r.ValueKind == JsonValueKind.Object && r.TryGetProperty("target", out var t) ? t.GetString()?.ToLowerInvariant() : null;
        }

        /// <summary>Verified primary name of an address (e.g. <c>alice</c>), or null.</summary>
        public async Task<string?> ReverseNameAsync(string addressHex, CancellationToken ct = default)
        {
            var r = await CallAsync("boing_reverseName", new object[] { Norm32(addressHex) }, ct).ConfigureAwait(false);
            return r.ValueKind == JsonValueKind.Object && r.TryGetProperty("name", out var n) ? n.GetString() : null;
        }

        /// <summary>Tx id from signed bytes: BLAKE3 of the transaction part (everything before the signature).</summary>
        public static string TxIdFromSignedHex(string signedHex)
        {
            var b = Hex.Decode(signedHex);
            // The signature is "u64 64 || 64 bytes", followed by 0, 16 or 24 trailer bytes.
            foreach (var trailer in new[] { 0, 16, 24 })
            {
                int sigLenAt = b.Length - trailer - 64 - 8;
                if (sigLenAt < 1) continue;
                bool is64 = b[sigLenAt] == 64;
                for (int i = 1; i < 8 && is64; i++) is64 = b[sigLenAt + i] == 0;
                if (is64) return Hex.Encode(Blake3.Hash(b.AsSpan(0, sigLenAt).ToArray()));
            }
            throw new FormatException("not a signed transaction");
        }

        private static bool IsHash(string s) => s.Length == 66 && s.StartsWith("0x", StringComparison.Ordinal);

        internal static string Norm32(string hex) => Hex.Encode(Hex.Decode32(hex));

        internal static ulong ReadU64(JsonElement e) =>
            e.ValueKind == JsonValueKind.String ? ulong.Parse(e.GetString()!, CultureInfo.InvariantCulture) : e.GetUInt64();

        private static BigInteger ReadBig(JsonElement obj, string name)
        {
            if (!obj.TryGetProperty(name, out var e)) return BigInteger.Zero;
            return e.ValueKind == JsonValueKind.String
                ? BigInteger.Parse(e.GetString()!, CultureInfo.InvariantCulture)
                : new BigInteger(e.GetUInt64());
        }
    }
}
