// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;

namespace Kelvaroq {
internal static partial class PqNative {
    internal const int Kid = 16;
    const int Small = -2;
    [DefaultDllImportSearchPaths(DllImportSearchPath.ApplicationDirectory | DllImportSearchPath.System32)]
    [DllImport("kelvaroq_pq.dll",ExactSpelling = true,CallingConvention = CallingConvention.Cdecl)]
    static extern int kvpq_identity_new([Out] byte[] output,UIntPtr capacity,out UIntPtr length);
    [DefaultDllImportSearchPaths(DllImportSearchPath.ApplicationDirectory | DllImportSearchPath.System32)]
    [DllImport("kelvaroq_pq.dll",ExactSpelling = true,CallingConvention = CallingConvention.Cdecl)]
    static extern int kvpq_identity_public(byte[] blob,UIntPtr blobLength,[Out] byte[] ed,[Out] byte[] ml,[Out] byte[] kid);
    [DefaultDllImportSearchPaths(DllImportSearchPath.ApplicationDirectory | DllImportSearchPath.System32)]
    [DllImport("kelvaroq_pq.dll",ExactSpelling = true,CallingConvention = CallingConvention.Cdecl)]
    static extern int kvpq_sign(byte[] blob,UIntPtr blobLength,byte[] message,UIntPtr messageLength,[Out] byte[] signature);
    static void Need(int status,string what) { if (status != Ok) throw new CryptographicException("kelvaroq_pq: " + what + " (" + status + ")"); }
    internal static byte[] NewIdentity() {
        var buffer = new byte[1024];
        UIntPtr length;
        int status = kvpq_identity_new(buffer,(UIntPtr)buffer.Length,out length);
        if (status == Small) { buffer = new byte[checked((int)length.ToUInt64())]; status = kvpq_identity_new(buffer,(UIntPtr)buffer.Length,out length); }
        Need(status,"new identity");
        var blob = new byte[checked((int)length.ToUInt64())];
        Buffer.BlockCopy(buffer,0,blob,0,blob.Length);
        Array.Clear(buffer,0,buffer.Length);
        return blob;
    }
    internal static void Public(byte[] blob,out byte[] ed,out byte[] ml,out byte[] kid) {
        ed = new byte[EdPublic]; ml = new byte[MlPublic]; kid = new byte[Kid];
        Need(kvpq_identity_public(blob,(UIntPtr)blob.Length,ed,ml,kid),"identity");
    }
    internal static byte[] Sign(byte[] blob,byte[] message) {
        var signature = new byte[Signature];
        Need(kvpq_sign(blob,(UIntPtr)blob.Length,message,(UIntPtr)message.Length,signature),"sign");
        return signature;
    }
}
internal static partial class KvsigChecks {
    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException("kvsig1: " + what); }
    internal static void UpdatesHybrid(string root) {
        Need(PqNative.Available,"kelvaroq_pq.dll beside the launcher, ABI 1");
        var fixture = Files.Json.Deserialize<Dictionary<string,object>>(Encoding.UTF8.GetString(Convert.FromBase64String(Checks.UpdateFixture)));
        var signed = Files.Json.Deserialize<SignedChannel>((string)fixture["stable"]);
        byte[] payload = Convert.FromBase64String(signed.payload);
        byte[] blob = PqNative.NewIdentity(), other = PqNative.NewIdentity();
        byte[] ed, ml, kid;
        PqNative.Public(blob,out ed,out ml,out kid);
        byte[] domain = Encoding.ASCII.GetBytes("kvupd-pq1\0");
        Func<byte[],byte[],string> pq = (identity,message) => Convert.ToBase64String(PqNative.Sign(identity,message));
        string good = pq(blob,domain.Concat(payload).ToArray());
        byte[] goodBytes = Convert.FromBase64String(good);
        var edBad = (byte[])goodBytes.Clone(); edBad[10] ^= 1;
        var mlBad = (byte[])goodBytes.Clone(); mlBad[goodBytes.Length - 10] ^= 1;
        Func<bool,string[],string> envelope = (classical,pqs) => {
            var list = new List<ChannelSignature>();
            if (classical) list.Add(new ChannelSignature { key = signed.signatures[0].key, sig = signed.signatures[0].sig });
            foreach (string s in pqs) list.Add(new ChannelSignature { key = "pq1", sig = s });
            return Files.Json.Serialize(new SignedChannel { payload = signed.payload, signatures = list });
        };
        Func<string,string> refusal = text => {
            try { UpdateManifest.OpenKept(text,"9.9.9"); return null; }
            catch (Problem e) { return e.Message; }
        };
        string keyBefore = Environment.GetEnvironmentVariable("KELVAROQ_UPDATE_TEST_KEY"), pqBefore = Environment.GetEnvironmentVariable("KELVAROQ_UPDATE_TEST_KEY_PQ1");
        string rootBefore = Updater.RootForTests;
        bool testKeysBefore = UpdateKeys.TestKeysForTests;
        try {
            UpdateKeys.TestKeysForTests = true;
            Environment.SetEnvironmentVariable("KELVAROQ_UPDATE_TEST_KEY",(string)fixture["key"]);
            Environment.SetEnvironmentVariable("KELVAROQ_UPDATE_TEST_KEY_PQ1",Convert.ToBase64String(ed.Concat(ml).ToArray()));
            Need(UpdateKeys.Hybrid() != null && UpdateKeys.Hybrid().SequenceEqual(ed.Concat(ml)),"the test pq1 key, during a self-test");
            string a = Path.Combine(root,"hybrid-a");
            Updater.RootForTests = a;
            Need(refusal(envelope(true,new string[0])) == null && !HybridChannels.Holds(a,"stable"),"test1 alone, before any pq1: taken");
            Need(refusal(envelope(true,new[]{ Convert.ToBase64String(edBad) })) == "updateUntrusted","pq1's Ed25519 half damaged: refused, test1 good or not");
            Need(refusal(envelope(true,new[]{ Convert.ToBase64String(mlBad) })) == "updateUntrusted","pq1's ML-DSA-65 half damaged: refused");
            Need(refusal(envelope(true,new[]{ pq(blob,payload) })) == "updateUntrusted","pq1 without its domain (\"kvupd-pq1\\0\"): refused");
            Need(refusal(envelope(true,new[]{ pq(other,domain.Concat(payload).ToArray()) })) == "updateUntrusted","pq1 signed by another key: refused");
            Need(refusal(envelope(true,new[]{ good.Substring(0,good.Length - 8) })) == "updateUntrusted","pq1 cut short: refused");
            Need(refusal(envelope(true,new[]{ good, good })) == "updateUntrusted","two pq1 entries: refused");
            Need(!HybridChannels.Holds(a,"stable"),"refusals remember nothing");
            Need(refusal(envelope(true,new[]{ good })) == null && !HybridChannels.Holds(a,"stable"),"test1 and pq1 good: taken, nothing remembered");
            Directory.CreateDirectory(a);
            File.WriteAllText(Path.Combine(a,HybridChannels.FileName),"[\"stable\"]");
            Need(HybridChannels.Holds(a,"stable") && refusal(envelope(true,new string[0])) == "updateUntrusted","hybrid: test1 alone refused (no going back)");
            Need(refusal(envelope(false,new[]{ good })) == null,"pq1 alone: taken");
            Need(!HybridChannels.Holds(a,"beta") && !HybridChannels.Holds(a,"testers"),"another channel is not concerned");
            Environment.SetEnvironmentVariable("KELVAROQ_UPDATE_TEST_KEY_PQ1",null);
            string b = Path.Combine(root,"hybrid-b");
            Updater.RootForTests = b;
            if (UpdateKeys.Hybrid() != null) {
                Need(UpdateKeys.Hybrid().Length == 1984,"the published pq1: 32 + 1952 bytes");
                Need(refusal(envelope(true,new[]{ good })) == "updateUntrusted" && !HybridChannels.Holds(b,"stable"),"a pq1 entry not signed by the published key: refused");
            } else Need(refusal(envelope(true,new[]{ good })) == null && !HybridChannels.Holds(b,"stable"),"no pq1 key published: the entry ignored, as test.29");
            Environment.SetEnvironmentVariable("KELVAROQ_UPDATE_TEST_KEY_PQ1",Convert.ToBase64String(ed.Concat(ml).ToArray()));
            string c = Path.Combine(root,"hybrid-c");
            Directory.CreateDirectory(c);
            File.WriteAllText(Path.Combine(c,HybridChannels.FileName),"{ not a list");
            Updater.RootForTests = c;
            Need(refusal(envelope(true,new string[0])) == "updateUntrusted","an unreadable memory: test1 alone refused");
            Need(refusal(envelope(true,new[]{ good })) == null,"a pq1 file taken");
        } finally {
            Environment.SetEnvironmentVariable("KELVAROQ_UPDATE_TEST_KEY",keyBefore);
            Environment.SetEnvironmentVariable("KELVAROQ_UPDATE_TEST_KEY_PQ1",pqBefore);
            UpdateKeys.TestKeysForTests = testKeysBefore; Updater.RootForTests = rootBefore;
            Array.Clear(blob,0,blob.Length); Array.Clear(other,0,other.Length);
        }
        Console.WriteLine("updatesHybrid: pq1 required when present (each half, domain, key, length, once), pq1 alone, no going back, per channel, published key, unreadable memory");
    }
}
}
