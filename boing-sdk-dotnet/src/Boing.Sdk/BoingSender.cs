using System;
using System.Numerics;
using System.Threading;
using System.Threading.Tasks;

namespace Boing
{
    /// <summary>Simulation said the transaction would fail. No nonce was used.</summary>
    public sealed class BoingSimulationException : Exception
    {
        public SimulationResult Simulation { get; }

        public BoingSimulationException(string message, SimulationResult sim) : base(message) => Simulation = sim;
    }

    public sealed class SendResult
    {
        public string TxId { get; set; } = "";
        public ulong Nonce { get; set; }
    }

    /// <summary>Signed bytes handed to <see cref="BoingSender.OnSigned"/> before submit, for crash recovery.</summary>
    public sealed class SignedTx
    {
        public string TxId { get; set; } = "";
        public ulong Nonce { get; set; }
        public string SignedHex { get; set; } = "";
        public object? Tag { get; set; }
    }

    /// <summary>
    /// Sends transactions from one server key, safely from many threads or requests at once. Sends run one at a
    /// time and get consecutive nonces; each is simulated first (fixing the access list and catching failures
    /// before a nonce is used); at most <see cref="MaxPending"/> wait for inclusion; a <c>stale nonce</c> answer
    /// resyncs and the node's pending limits back off. A failed send throws and does not use up a nonce.
    /// Use one sender per key per process.
    /// </summary>
    public sealed class BoingSender
    {
        private readonly BoingRpcClient _rpc;
        private readonly BoingKey _key;
        private readonly SemaphoreSlim _lock = new SemaphoreSlim(1, 1);
        private ulong? _next;
        private ulong _chain;

        /// <summary>Most txs waiting for inclusion at once. Default 4 (the node's untipped pending limit).</summary>
        public int MaxPending { get; set; } = 4;
        public bool Simulate { get; set; } = true;
        public TimeSpan PollInterval { get; set; } = TimeSpan.FromSeconds(1);
        public TimeSpan MaxWait { get; set; } = TimeSpan.FromMinutes(2);

        /// <summary>
        /// Called with the signed bytes before each submit. Store them; after a crash, resubmit the same bytes with
        /// <see cref="BoingRpcClient.SubmitTransactionAsync"/> instead of building a new transaction, so nobody is paid twice.
        /// If it throws, nothing is submitted.
        /// </summary>
        public Func<SignedTx, Task>? OnSigned { get; set; }

        /// <summary>Injected for tests.</summary>
        public Func<TimeSpan, CancellationToken, Task> Delay { get; set; } = (t, ct) => Task.Delay(t, ct);

        public BoingSender(BoingRpcClient rpc, BoingKey key)
        {
            _rpc = rpc;
            _key = key;
        }

        public BoingKey Key => _key;

        public BoingRpcClient Rpc => _rpc;

        /// <summary>Send native BOING (base units; 1 BOING = 10^18).</summary>
        public Task<SendResult> SendTransferAsync(string toHex, BigInteger amount, object? tag = null, CancellationToken ct = default) =>
            SendAsync(new TransferPayload(Hex.Decode32(toHex), amount), null, tag, ct);

        /// <summary>Call a contract (item mint, token transfer, ...).</summary>
        public Task<SendResult> SendContractCallAsync(string contractHex, byte[] calldata, object? tag = null, CancellationToken ct = default) =>
            SendAsync(new ContractCallPayload(Hex.Decode32(contractHex), calldata), null, tag, ct);

        /// <summary>Forget the local nonce (e.g. a pending tx was dropped) and read it from chain on the next send.</summary>
        public void Resync() => _next = null;

        public async Task<SendResult> SendAsync(Payload payload, AccessList? accessList = null, object? tag = null, CancellationToken ct = default)
        {
            await _lock.WaitAsync(ct).ConfigureAwait(false);
            try
            {
                return await RunAsync(payload, accessList, tag, ct).ConfigureAwait(false);
            }
            finally
            {
                _lock.Release();
            }
        }

        private async Task RefreshChainNonce(CancellationToken ct) =>
            _chain = (await _rpc.GetAccountAsync(_key.AddressHex, ct).ConfigureAwait(false)).Nonce;

        private async Task<SendResult> RunAsync(Payload payload, AccessList? accessList, object? tag, CancellationToken ct)
        {
            var chainId = await _rpc.GetChainIdAsync(ct).ConfigureAwait(false);
            var deadline = DateTime.UtcNow + MaxWait;
            await RefreshChainNonce(ct).ConfigureAwait(false);
            if (!_next.HasValue || _next.Value < _chain) _next = _chain;

            var al = accessList ?? AccessList.For(_key.Address, payload);
            if (Simulate) al = await SimulateAsync(payload, al, chainId, ct).ConfigureAwait(false);

            int staleRetries = 0;
            for (;;)
            {
                while (_next.Value - _chain >= (ulong)Math.Max(1, MaxPending))
                {
                    if (DateTime.UtcNow >= deadline) throw new TimeoutException($"{MaxPending} transactions still pending after {MaxWait}");
                    await Delay(PollInterval, ct).ConfigureAwait(false);
                    await RefreshChainNonce(ct).ConfigureAwait(false);
                }
                var nonce = _next.Value;
                var tx = new Transaction(nonce, _key.Address, payload, al);
                var signedHex = TxSigning.SignHex(tx, _key, chainId);
                var txId = Hex.Encode(tx.Id());
                if (OnSigned != null)
                    await OnSigned(new SignedTx { TxId = txId, Nonce = nonce, SignedHex = signedHex, Tag = tag }).ConfigureAwait(false);
                try
                {
                    var id = await _rpc.SubmitTransactionAsync(signedHex, ct).ConfigureAwait(false);
                    _next = nonce + 1;
                    return new SendResult { TxId = id, Nonce = nonce };
                }
                catch (BoingRpcException e) when (e.IsStaleNonce && staleRetries < 3)
                {
                    staleRetries++;
                    await RefreshChainNonce(ct).ConfigureAwait(false);
                    _next = _chain > nonce ? _chain : nonce + 1;
                }
                catch (BoingRpcException e) when (e.IsPendingLimit)
                {
                    if (DateTime.UtcNow >= deadline) throw;
                    var target = _chain + 1;
                    do
                    {
                        await Delay(PollInterval, ct).ConfigureAwait(false);
                        await RefreshChainNonce(ct).ConfigureAwait(false);
                    } while (_chain < target && _next.Value - _chain > 1 && DateTime.UtcNow < deadline);
                }
            }
        }

        /// <summary>Simulate at the on-chain nonce (simulation rejects future nonces) and widen the access list.</summary>
        private async Task<AccessList> SimulateAsync(Payload payload, AccessList al, ulong chainId, CancellationToken ct)
        {
            SimulationResult? last = null;
            for (int attempt = 0; attempt < 6; attempt++)
            {
                var probe = new Transaction(_chain, _key.Address, payload, al);
                last = await _rpc.SimulateTransactionAsync(TxSigning.SignHex(probe, _key, chainId), ct).ConfigureAwait(false);
                if (last.Success) return al;
                if (last.AccessListCoversSuggestion == false && (last.SuggestedRead.Count > 0 || last.SuggestedWrite.Count > 0))
                {
                    var widened = new AccessList(al.Read, al.Write);
                    widened.Merge(last.SuggestedRead, last.SuggestedWrite);
                    if (widened.Read.Count == al.Read.Count && widened.Write.Count == al.Write.Count) break;
                    al = widened;
                    continue;
                }
                break;
            }
            throw new BoingSimulationException(last?.Error ?? "simulation failed", last!);
        }
    }
}
