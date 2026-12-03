using System;
using System.Collections.Generic;
using System.IO;
using System.Numerics;

namespace Boing
{
    /// <summary>
    /// Little-endian bincode 1.3 writer matching <c>boing-primitives</c> (see
    /// docs/BOING-SIGNED-TRANSACTION-ENCODING.md).
    /// </summary>
    public sealed class BincodeWriter
    {
        private readonly MemoryStream _ms = new MemoryStream();

        public static readonly BigInteger U128Max = (BigInteger.One << 128) - 1;

        public BincodeWriter Raw(ReadOnlySpan<byte> bytes)
        {
            _ms.Write(bytes.ToArray(), 0, bytes.Length);
            return this;
        }

        public BincodeWriter U8(byte v)
        {
            _ms.WriteByte(v);
            return this;
        }

        public BincodeWriter U32(uint v)
        {
            Span<byte> b = stackalloc byte[4];
            for (int i = 0; i < 4; i++) b[i] = (byte)(v >> (8 * i));
            return Raw(b);
        }

        public BincodeWriter U64(ulong v)
        {
            Span<byte> b = stackalloc byte[8];
            for (int i = 0; i < 8; i++) b[i] = (byte)(v >> (8 * i));
            return Raw(b);
        }

        public BincodeWriter U128(BigInteger v)
        {
            if (v.Sign < 0 || v > U128Max) throw new ArgumentOutOfRangeException(nameof(v), "value does not fit in u128");
            var b = new byte[16];
            var le = v.ToByteArray(); // little-endian two's complement, may carry a 0x00 sign byte
            Array.Copy(le, b, Math.Min(16, le.Length));
            return Raw(b);
        }

        /// <summary>Fixed 32 bytes with no length prefix (AccountId, hashes).</summary>
        public BincodeWriter Fixed32(byte[] v)
        {
            if (v == null || v.Length != 32) throw new ArgumentException("expected 32 bytes");
            return Raw(v);
        }

        /// <summary><c>Vec&lt;u8&gt;</c>: u64 length + bytes.</summary>
        public BincodeWriter Bytes(byte[] v)
        {
            U64((ulong)v.Length);
            return Raw(v);
        }

        /// <summary><c>Vec&lt;AccountId&gt;</c>: u64 count + 32 bytes each.</summary>
        public BincodeWriter AccountIds(IReadOnlyList<byte[]> ids)
        {
            U64((ulong)ids.Count);
            foreach (var id in ids) Fixed32(id);
            return this;
        }

        /// <summary><c>String</c>: u64 UTF-8 byte length + bytes.</summary>
        public BincodeWriter Str(string s) => Bytes(System.Text.Encoding.UTF8.GetBytes(s));

        public byte[] ToArray() => _ms.ToArray();
    }
}
