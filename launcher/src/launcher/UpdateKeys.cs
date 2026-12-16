// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Text.RegularExpressions;

namespace Kelvaroq {
internal static class UpdateKeys {
    internal static readonly string[][] Published = new string[][] {
        new[]{"k1","d4pbp8LXYjG3zM2pdMn+D628LJIHnf3SyLs3N+ZslCI="},
#if TESTER
        new[]{"t1","i+4Bvs6ed2kKu9zYYq4ttKk2CX2OivzMXfMcOSP150Q="},
#endif
    };

    internal static bool TestKeysForTests;
    internal static Dictionary<string,byte[]> Trusted() {
        var keys = new Dictionary<string,byte[]>(StringComparer.Ordinal);
        foreach (var pair in Published) Add(keys,pair[0],pair[1]);
        string test = Environment.GetEnvironmentVariable("KELVAROQ_UPDATE_TEST_KEY");
        if (test != null && TestKeysForTests) {
            var parts = test.Split(new[]{':'},2);
            if (parts.Length == 2) Add(keys,parts[0].Trim(),parts[1].Trim());
        }
        return keys;
    }

    internal const string HybridId = "pq1";
    internal const string Pq1 = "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";
    internal const int HybridBytes = 32 + 1952;
    static readonly byte[] HybridDomain = System.Text.Encoding.ASCII.GetBytes("kvupd-pq1\0");
    internal static byte[] Hybrid() {
        string test = Environment.GetEnvironmentVariable("KELVAROQ_UPDATE_TEST_KEY_PQ1");
        if (test != null && TestKeysForTests) return Decode(test.Trim());
        return Decode(Pq1);
    }
    static byte[] Decode(string value) {
        try { var key = Convert.FromBase64String(value ?? ""); return key.Length == HybridBytes ? key : null; }
        catch (FormatException) { return null; }
    }
    internal static bool VerifyHybrid(byte[] key,byte[] payload,byte[] signature) {
        if (key == null || key.Length != HybridBytes || payload == null || signature == null || !PqNative.Available) return false;
        var ed = new byte[32]; var ml = new byte[1952];
        Buffer.BlockCopy(key,0,ed,0,32); Buffer.BlockCopy(key,32,ml,0,1952);
        var message = new byte[HybridDomain.Length + payload.Length];
        Buffer.BlockCopy(HybridDomain,0,message,0,HybridDomain.Length);
        Buffer.BlockCopy(payload,0,message,HybridDomain.Length,payload.Length);
        return PqNative.Verify(ed,ml,message,signature);
    }
    static void Add(Dictionary<string,byte[]> keys,string id,string value) {
        if (id == null || !Regex.IsMatch(id,@"\A[a-z0-9][a-z0-9-]{0,31}\z") || keys.ContainsKey(id)) return;
        try {
            var key = Convert.FromBase64String(value);
            if (key.Length == 32) keys[id] = key;
        } catch (FormatException) {}
    }
}
}
