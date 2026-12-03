using System;
using System.Text;

namespace Boing
{
    /// <summary>Lower-case <c>0x</c> hex helpers.</summary>
    public static class Hex
    {
        public static string Encode(ReadOnlySpan<byte> bytes)
        {
            var sb = new StringBuilder(2 + bytes.Length * 2);
            sb.Append("0x");
            foreach (var b in bytes) sb.Append(b.ToString("x2"));
            return sb.ToString();
        }

        public static byte[] Decode(string hex)
        {
            if (hex == null) throw new ArgumentNullException(nameof(hex));
            var s = hex.Trim();
            if (s.StartsWith("0x", StringComparison.OrdinalIgnoreCase)) s = s.Substring(2);
            if (s.Length % 2 != 0) throw new FormatException("hex string has an odd length");
            var o = new byte[s.Length / 2];
            for (int i = 0; i < o.Length; i++)
            {
                int hi = Nibble(s[2 * i]), lo = Nibble(s[2 * i + 1]);
                o[i] = (byte)((hi << 4) | lo);
            }
            return o;
        }

        /// <summary>Parse a 32-byte account id / hash (64 hex chars, optional 0x).</summary>
        public static byte[] Decode32(string hex)
        {
            var b = Decode(hex);
            if (b.Length != 32) throw new FormatException("expected 32 bytes (64 hex characters)");
            return b;
        }

        private static int Nibble(char c)
        {
            if (c >= '0' && c <= '9') return c - '0';
            if (c >= 'a' && c <= 'f') return c - 'a' + 10;
            if (c >= 'A' && c <= 'F') return c - 'A' + 10;
            throw new FormatException($"invalid hex character '{c}'");
        }
    }
}
