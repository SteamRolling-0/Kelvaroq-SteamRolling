// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.IO.Compression;
using System.Linq;
using System.Security.Cryptography;
using System.Text;
using System.Text.RegularExpressions;

namespace Kelvaroq {
internal static class Pub46Checks {
    static void Need(string suite,bool ok,string what) { if (!ok) throw new InvalidOperationException(suite + ": " + what); }

    internal sealed class Keys {
        internal readonly byte[] Seed = SHA256.Create().ComputeHash(Encoding.ASCII.GetBytes("kelvaroq public channel self-test key"));
        internal readonly byte[] Pq = PqNative.NewIdentity();
        internal readonly string PqPublic;
        internal Keys() {
            byte[] ed, ml, kid;
            PqNative.Public(Pq,out ed,out ml,out kid);
            PqPublic = Convert.ToBase64String(ed.Concat(ml).ToArray());
        }
        internal string Classical { get { return "pub46:" + Convert.ToBase64String(TestSigner.Public(Seed)); } }
    }
    internal sealed class Saved : IDisposable {
        readonly string name = Changelog.ChannelForTests, root = Updater.RootForTests;
        readonly bool testKeys = UpdateKeys.TestKeysForTests;
        readonly Dictionary<string,string> variables = new Dictionary<string,string>(StringComparer.Ordinal);
        internal Saved(params string[] names) {
            foreach (string n in names) variables[n] = Environment.GetEnvironmentVariable(n);
        }
        public void Dispose() {
            Changelog.ChannelForTests = name; UpdateKeys.TestKeysForTests = testKeys; Updater.RootForTests = root;
            foreach (var pair in variables) Environment.SetEnvironmentVariable(pair.Key,pair.Value);
        }
    }

    internal const string Older = "0.3.1-test.45";
    static string Hex(byte[] bytes) { return BitConverter.ToString(bytes).Replace("-","").ToLowerInvariant(); }
    internal static string Sha(byte[] bytes) { using (var sha = SHA256.Create()) return Hex(sha.ComputeHash(bytes)); }
    static byte[] Gzip(byte[] content) {
        using (var memory = new MemoryStream()) {
            using (var zip = new GZipStream(memory,CompressionMode.Compress,true)) zip.Write(content,0,content.Length);
            return memory.ToArray();
        }
    }
    internal static byte[] Manifest(string version,long sequence,Dictionary<string,byte[]> content,Dictionary<string,byte[]> blobs) {
        var files = new List<object>();
        foreach (var pair in content) {
            byte[] blob = Gzip(pair.Value);
            string sha = Sha(pair.Value);
            if (blobs != null) blobs[sha] = blob;
            files.Add(new Dictionary<string,object> { {"path",pair.Key}, {"size",(long)pair.Value.Length}, {"sha256",sha}, {"blob_size",(long)blob.Length} });
        }
        var manifest = new Dictionary<string,object> { {"format",1}, {"product","kelvaroq"}, {"channel","testers"}, {"version",version},
            {"sequence",sequence}, {"published","2026-12-15T00:00:00Z"}, {"expires","2099-01-01T00:00:00Z"}, {"rollout",100},
            {"notes",new Dictionary<string,string> { {"en","Public channel self-test"} }}, {"files",files} };
        return Encoding.UTF8.GetBytes(Files.Json.Serialize(manifest));
    }
    internal static string Channel(byte[] payload,Keys keys,bool classical,byte[] pq1,string tester) {
        var signatures = new List<object>();
        if (classical) signatures.Add(new Dictionary<string,object> { {"key","pub46"}, {"sig",Convert.ToBase64String(TestSigner.Sign(keys.Seed,payload))} });
        if (pq1 != null) signatures.Add(new Dictionary<string,object> { {"key",UpdateKeys.HybridId}, {"sig",Convert.ToBase64String(pq1)} });
        var file = new Dictionary<string,object>();
        if (tester != null) file["tester"] = tester;
        file["payload"] = Convert.ToBase64String(payload);
        file["signatures"] = signatures;
        return Files.Json.Serialize(file);
    }
    internal static byte[] Pq1(byte[] payload,Keys keys) {
        return PqNative.Sign(keys.Pq,Encoding.ASCII.GetBytes("kvupd-pq1\0").Concat(payload).ToArray());
    }
#if KELVAROQ_PC_BIND
    internal static byte[] DesktopProgram(int seed) {
        var head = new byte[4096];
        new Random(seed).NextBytes(head);
        head = head.Concat(Encoding.ASCII.GetBytes("KELVAROQ-BUILD-PQ1[" + new string(' ',TesterField.Size) + "]KV-END")).ToArray();
        return head.Concat(Encoding.ASCII.GetBytes("end of the program")).ToArray();
    }
    internal static string Claim(char c,string version = Older) {
        string scheme = Regex.Match(TesterField.Format.ToString(),@"\A\\A([a-z0-9]+):").Groups[1].Value;
        if (scheme.Length == 0) throw new InvalidOperationException("TesterField.Format: no scheme");
        var hex = new string(c,32);
        return scheme + ":" + hex + ":1:" + hex + ":" + version + ":1:" + new string(c,64) + ":" + new string(c,6746);
    }
    static string PersonalClaim { get { return Claim('a'); } }
    internal static void Kept(string root) {
        const string suite = "keptPub46";
        Need(suite,PqNative.Available,"kelvaroq_pq.dll beside the launcher, ABI 1");
        var keys = new Keys();
        using (new Saved("KELVAROQ_UPDATE_TEST_KEY","KELVAROQ_UPDATE_TEST_KEY_PQ1",KeptVersion.Switch)) {
            string updates = Path.Combine(root,"keptpub46-updates"), install = Path.Combine(root,"keptpub46-install");
            Updater.RootForTests = updates;
            UpdateKeys.TestKeysForTests = true;
            Changelog.ChannelForTests = "testers";
            Environment.SetEnvironmentVariable("KELVAROQ_UPDATE_TEST_KEY",keys.Classical);
            Environment.SetEnvironmentVariable("KELVAROQ_UPDATE_TEST_KEY_PQ1",keys.PqPublic);
            Environment.SetEnvironmentVariable(KeptVersion.Switch,null);
            Need(suite,KeptVersion.Enabled && UpdateKeys.Trusted().ContainsKey("pub46"),"the tests' keys, the kept version on");

            var program = DesktopProgram(45);
            var content = new Dictionary<string,byte[]>(StringComparer.Ordinal) {
                {"Kelvaroq.exe",Encoding.UTF8.GetBytes("kept main " + Older)},
                {"kelvaroq-desktop.exe",program},
                {UpdateManifest.FileList,Encoding.UTF8.GetBytes("{\"format\":1,\"files\":[\"Kelvaroq.exe\",\"kelvaroq-desktop.exe\"]}")} };
            byte[] payload = Manifest(Older,45,content,null);
            string personal = Channel(payload,keys,true,Pq1(payload,keys),PersonalClaim);
            string folder = KeptVersion.FolderOf(Directory.CreateDirectory(install).FullName,Older);
            string files = Path.Combine(folder,KeptVersion.FilesFolder);
            foreach (var pair in content) {
                string file = Path.Combine(files,UpdateManifest.Local(pair.Key));
                Directory.CreateDirectory(Path.GetDirectoryName(file));
                File.WriteAllBytes(file,pair.Value);
            }
            string desktop = Path.Combine(files,"kelvaroq-desktop.exe");
            TesterField.Install(desktop,Claim('b'));
            string read;
            Need(suite,Updater.HashFile(desktop) != Sha(program) && TesterField.BlankHash(desktop,out read) == Sha(program) && read == Claim('b'),
                "the kept launcher holds a claim, its program as published");
            File.WriteAllText(Path.Combine(folder,KeptVersion.RecordName),Files.Json.Serialize(new KeptRecord { format = 1, version = Older, channel = personal }));

            var kept = KeptVersion.Open(folder);
            Need(suite,kept != null && kept.Version == Older && kept.Manifest.files.Count == 3,"a personal channel file kept: taken, its claim not read");
            string outcome;
            try { outcome = KeptVersion.Verify(kept,install,Product.Version).Version; }
            catch (Problem e) { outcome = e.Message; }
            Need(suite,outcome == Older,"the kept launcher with a claim: checked as published (" + outcome + ")");
            var bytes = File.ReadAllBytes(desktop);
            bytes[100] ^= 1;
            File.WriteAllBytes(desktop,bytes);
            try { KeptVersion.Verify(kept,install,Product.Version); outcome = "taken"; }
            catch (Problem e) { outcome = e.Message; }
            Need(suite,outcome == "rollbackDamaged","a byte changed outside the field: refused (" + outcome + ")");

            var store = new UpdateStore(updates,install);
            Need(suite,KeptVersion.Remember(store,personal,Older) && KeptVersion.Channel(KeptVersion.InstalledPath(store),Older) == personal,
                "a personal channel file installed: kept");
            string publicFile = Channel(payload,keys,true,Pq1(payload,keys),null);
            Need(suite,KeptVersion.Remember(store,publicFile,Older) && File.ReadAllText(KeptVersion.InstalledPath(store),Encoding.UTF8) == publicFile,
                "the public channel's file in its place");
            var changed = (byte[])payload.Clone();
            changed[payload.Length / 2] ^= 1;
            bool taken;
            try { taken = KeptVersion.Remember(store,Channel(changed,keys,true,Pq1(payload,keys),PersonalClaim),Older); }
            catch (Problem) { taken = false; }
            Need(suite,!taken && File.ReadAllText(KeptVersion.InstalledPath(store),Encoding.UTF8) == publicFile,"a changed payload: refused, the public file stays");
        }
        Console.WriteLine("keptPub46: a kept launcher with a claim checked as published, a personal channel file taken without its claim, then replaced by the public one; tampering refused");
    }
#endif
}
}
