// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Numerics;
using System.Security.Cryptography;

namespace Kelvaroq {
internal static class Ed25519 {
    static readonly BigInteger P = BigInteger.Pow(2,255) - 19;
    static readonly BigInteger L = BigInteger.Pow(2,252) + BigInteger.Parse("27742317777372353535851937790883648493");
    static readonly BigInteger D = Mod(-121665 * Inverse(121666));
    static readonly BigInteger SqrtMinusOne = BigInteger.ModPow(2,(P - 1) / 4,P);
    static readonly BigInteger[] Base = BasePoint();

    static BigInteger Mod(BigInteger a) { a %= P; return a.Sign < 0 ? a + P : a; }
    static BigInteger Inverse(BigInteger a) { return BigInteger.ModPow(Mod(a),P - 2,P); }
    static BigInteger Little(byte[] bytes,int offset,int count) {
        var copy = new byte[count + 1];
        Buffer.BlockCopy(bytes,offset,copy,0,count);
        return new BigInteger(copy);
    }

    static BigInteger[] Add(BigInteger[] p,BigInteger[] q) {
        BigInteger a = Mod((p[1] - p[0]) * (q[1] - q[0])), b = Mod((p[1] + p[0]) * (q[1] + q[0]));
        BigInteger c = Mod(2 * p[3] * q[3] * D), d = Mod(2 * p[2] * q[2]);
        BigInteger e = b - a, f = d - c, g = d + c, h = b + a;
        return new[]{ Mod(e * f), Mod(g * h), Mod(f * g), Mod(e * h) };
    }
    static BigInteger[] Multiply(BigInteger s,BigInteger[] p) {
        var q = new[]{ BigInteger.Zero, BigInteger.One, BigInteger.One, BigInteger.Zero };
        while (s.Sign > 0) {
            if (!s.IsEven) q = Add(q,p);
            p = Add(p,p);
            s >>= 1;
        }
        return q;
    }
    static bool Same(BigInteger[] p,BigInteger[] q) {
        return Mod(p[0] * q[2] - q[0] * p[2]).IsZero && Mod(p[1] * q[2] - q[1] * p[2]).IsZero;
    }
    static BigInteger? RecoverX(BigInteger y,int sign) {
        if (y >= P) return null;
        BigInteger x2 = Mod((y * y - 1) * Inverse(D * y * y + 1));
        if (x2.IsZero) { if (sign != 0) return null; return BigInteger.Zero; }
        BigInteger x = BigInteger.ModPow(x2,(P + 3) / 8,P);
        if (!Mod(x * x - x2).IsZero) x = Mod(x * SqrtMinusOne);
        if (!Mod(x * x - x2).IsZero) return null;
        if ((int)(x & 1) != sign) x = P - x;
        return x;
    }
    static BigInteger[] Decompress(byte[] bytes,int offset) {
        var copy = new byte[32];
        Buffer.BlockCopy(bytes,offset,copy,0,32);
        int sign = copy[31] >> 7;
        copy[31] &= 0x7f;
        BigInteger y = Little(copy,0,32);
        BigInteger? x = RecoverX(y,sign);
        if (x == null) return null;
        return new[]{ x.Value, y, BigInteger.One, Mod(x.Value * y) };
    }
    static BigInteger[] BasePoint() {
        BigInteger y = Mod(4 * Inverse(5));
        BigInteger x = RecoverX(y,0).Value;
        return new[]{ x, y, BigInteger.One, Mod(x * y) };
    }

    internal static bool Verify(byte[] publicKey,byte[] message,byte[] signature) {
        if (publicKey == null || message == null || signature == null || publicKey.Length != 32 || signature.Length != 64) return false;
        var a = Decompress(publicKey,0);
        if (a == null) return false;
        var r = Decompress(signature,0);
        if (r == null) return false;
        BigInteger s = Little(signature,32,32);
        if (s >= L) return false;
        byte[] digest;
        using (var sha = SHA512.Create()) {
            sha.TransformBlock(signature,0,32,null,0);
            sha.TransformBlock(publicKey,0,32,null,0);
            sha.TransformFinalBlock(message,0,message.Length);
            digest = sha.Hash;
        }
        BigInteger h = Little(digest,0,64) % L;
        return Same(Multiply(s,Base),Add(r,Multiply(h,a)));
    }
}
}
