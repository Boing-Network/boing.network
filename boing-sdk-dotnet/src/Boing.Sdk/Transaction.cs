using System;
using System.Collections.Generic;
using System.Linq;
using System.Numerics;

namespace Boing
{
    /// <summary>A transaction payload. Only the variants games usually need are modelled here.</summary>
    public abstract class Payload
    {
        internal abstract void Encode(BincodeWriter w);

        /// <summary>Accounts this payload touches besides the sender (default access list).</summary>
        public abstract IReadOnlyList<byte[]> TouchedAccounts();

        public byte[] ToBincode()
        {
            var w = new BincodeWriter();
            Encode(w);
            return w.ToArray();
        }
    }

    /// <summary>Native BOING transfer (variant 0). Amount in base units (1 BOING = 10^18).</summary>
    public sealed class TransferPayload : Payload
    {
        public byte[] To { get; }
        public BigInteger Amount { get; }

        public TransferPayload(byte[] to, BigInteger amount)
        {
            To = Check32(to);
            Amount = amount;
        }

        internal override void Encode(BincodeWriter w) => w.U32(0).Fixed32(To).U128(Amount);
        public override IReadOnlyList<byte[]> TouchedAccounts() => new[] { To };

        internal static byte[] Check32(byte[] b)
        {
            if (b == null || b.Length != 32) throw new ArgumentException("account id must be 32 bytes");
            return b;
        }
    }

    /// <summary>Contract call (variant 1).</summary>
    public sealed class ContractCallPayload : Payload
    {
        public byte[] Contract { get; }
        public byte[] Calldata { get; }

        public ContractCallPayload(byte[] contract, byte[] calldata)
        {
            Contract = TransferPayload.Check32(contract);
            Calldata = calldata ?? throw new ArgumentNullException(nameof(calldata));
        }

        internal override void Encode(BincodeWriter w) => w.U32(1).Fixed32(Contract).Bytes(Calldata);
        public override IReadOnlyList<byte[]> TouchedAccounts() => new[] { Contract };
    }

    /// <summary>Contract call that also sends native BOING (variant 20).</summary>
    public sealed class ContractCallWithValuePayload : Payload
    {
        public byte[] Contract { get; }
        public byte[] Calldata { get; }
        public BigInteger Value { get; }

        public ContractCallWithValuePayload(byte[] contract, byte[] calldata, BigInteger value)
        {
            Contract = TransferPayload.Check32(contract);
            Calldata = calldata ?? throw new ArgumentNullException(nameof(calldata));
            Value = value;
        }

        internal override void Encode(BincodeWriter w) => w.U32(20).Fixed32(Contract).Bytes(Calldata).U128(Value);
        public override IReadOnlyList<byte[]> TouchedAccounts() => new[] { Contract };
    }

    /// <summary>
    /// Atomic batch of up to 16 transfers and contract calls (variant 9): one nonce, one fee, all or nothing.
    /// Pays 16 players in one transaction.
    /// </summary>
    public sealed class BatchPayload : Payload
    {
        public const int MaxCalls = 16;
        public IReadOnlyList<Payload> Calls { get; }

        public BatchPayload(IEnumerable<Payload> calls)
        {
            var list = calls.ToList();
            if (list.Count == 0 || list.Count > MaxCalls) throw new ArgumentException($"a batch needs 1 to {MaxCalls} calls");
            foreach (var c in list)
            {
                if (!(c is TransferPayload || c is ContractCallPayload || c is ContractCallWithValuePayload))
                    throw new ArgumentException("a batch may only hold transfers and contract calls");
            }
            Calls = list;
        }

        internal override void Encode(BincodeWriter w)
        {
            w.U32(9).U64((ulong)Calls.Count);
            foreach (var c in Calls)
            {
                switch (c)
                {
                    case TransferPayload t: w.U32(0).Fixed32(t.To).U128(t.Amount); break;
                    case ContractCallPayload k: w.U32(1).Fixed32(k.Contract).Bytes(k.Calldata); break;
                    case ContractCallWithValuePayload v: w.U32(2).Fixed32(v.Contract).Bytes(v.Calldata).U128(v.Value); break;
                }
            }
        }

        public override IReadOnlyList<byte[]> TouchedAccounts() => Calls.SelectMany(c => c.TouchedAccounts()).ToList();
    }

    /// <summary>Declared read / write account sets (parallel scheduling).</summary>
    public sealed class AccessList
    {
        public List<byte[]> Read { get; } = new List<byte[]>();
        public List<byte[]> Write { get; } = new List<byte[]>();

        public AccessList() { }

        public AccessList(IEnumerable<byte[]> read, IEnumerable<byte[]> write)
        {
            AddDistinct(Read, read);
            AddDistinct(Write, write);
        }

        /// <summary>Sender plus every touched account on both sides (what the SDKs use by default).</summary>
        public static AccessList For(byte[] sender, Payload payload)
        {
            var all = new[] { sender }.Concat(payload.TouchedAccounts()).ToList();
            return new AccessList(all, all);
        }

        /// <summary>Add accounts not already present.</summary>
        public void Merge(IEnumerable<byte[]> read, IEnumerable<byte[]> write)
        {
            AddDistinct(Read, read);
            AddDistinct(Write, write);
        }

        public byte[] ToBincode() => new BincodeWriter().AccountIds(Read).AccountIds(Write).ToArray();

        private static void AddDistinct(List<byte[]> list, IEnumerable<byte[]> items)
        {
            foreach (var i in items)
            {
                TransferPayload.Check32(i);
                if (!list.Any(x => x.AsSpan().SequenceEqual(i))) list.Add(i);
            }
        }
    }

    /// <summary>An unsigned transaction: nonce, sender, payload, access list, optional tip and gas limit.</summary>
    public sealed class Transaction
    {
        public ulong Nonce { get; set; }
        public byte[] Sender { get; }
        public Payload Payload { get; }
        public AccessList AccessList { get; set; }

        /// <summary>Optional priority tip in base units (0 = none).</summary>
        public BigInteger PriorityTip { get; set; }

        /// <summary>Optional declared gas limit (0 = network default).</summary>
        public ulong GasLimit { get; set; }

        public Transaction(ulong nonce, byte[] sender, Payload payload, AccessList? accessList = null)
        {
            Nonce = nonce;
            Sender = TransferPayload.Check32(sender);
            Payload = payload ?? throw new ArgumentNullException(nameof(payload));
            AccessList = accessList ?? AccessList.For(sender, payload);
        }

        /// <summary><c>bincode(Transaction)</c>: nonce, sender, payload, access list.</summary>
        public byte[] ToBincode() =>
            new BincodeWriter().U64(Nonce).Fixed32(Sender).Raw(Payload.ToBincode()).Raw(AccessList.ToBincode()).ToArray();

        /// <summary>Transaction id: BLAKE3(bincode(Transaction)). Same before and after signing.</summary>
        public byte[] Id() => Blake3.Hash(ToBincode());
    }
}
