// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.IO.Compression;
using System.Linq;
using System.Numerics;
using System.Security.Cryptography;
using System.Text;
using System.Windows.Controls;

namespace Kelvaroq {
internal static class TestSigner {
    static readonly BigInteger P = BigInteger.Pow(2,255) - 19;
    static readonly BigInteger L = BigInteger.Pow(2,252) + BigInteger.Parse("27742317777372353535851937790883648493");
    static readonly BigInteger D = Mod(-121665 * Inverse(121666));
    static readonly BigInteger[] B = BasePoint();
    static BigInteger Mod(BigInteger a) { a %= P; return a.Sign < 0 ? a + P : a; }
    static BigInteger Inverse(BigInteger a) { return BigInteger.ModPow(Mod(a),P - 2,P); }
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
    static BigInteger[] BasePoint() {
        BigInteger y = Mod(4 * Inverse(5));
        BigInteger x2 = Mod((y * y - 1) * Inverse(D * y * y + 1));
        BigInteger x = BigInteger.ModPow(x2,(P + 3) / 8,P);
        if (!Mod(x * x - x2).IsZero) x = Mod(x * BigInteger.ModPow(2,(P - 1) / 4,P));
        if (!x.IsEven) x = P - x;
        return new[]{ x, y, BigInteger.One, Mod(x * y) };
    }
    static BigInteger Little(byte[] bytes,int offset,int count) {
        var copy = new byte[count + 1];
        Buffer.BlockCopy(bytes,offset,copy,0,count);
        return new BigInteger(copy);
    }
    static byte[] Bytes32(BigInteger n) {
        var raw = n.ToByteArray();
        var bytes = new byte[32];
        Buffer.BlockCopy(raw,0,bytes,0,Math.Min(32,raw.Length));
        return bytes;
    }
    static byte[] Encode(BigInteger[] p) {
        BigInteger z = Inverse(p[2]), x = Mod(p[0] * z), y = Mod(p[1] * z);
        var bytes = Bytes32(y);
        if (!x.IsEven) bytes[31] |= 0x80;
        return bytes;
    }
    static byte[] Sha512(params byte[][] parts) {
        using (var sha = SHA512.Create()) {
            foreach (var part in parts) sha.TransformBlock(part,0,part.Length,null,0);
            sha.TransformFinalBlock(new byte[0],0,0);
            return sha.Hash;
        }
    }
    static BigInteger Secret(byte[] h) {
        var a = new byte[32];
        Buffer.BlockCopy(h,0,a,0,32);
        a[0] &= 248; a[31] &= 127; a[31] |= 64;
        return Little(a,0,32);
    }
    internal static byte[] Public(byte[] seed) { return Encode(Multiply(Secret(Sha512(seed)),B)); }
    internal static byte[] Sign(byte[] seed,byte[] message) {
        var h = Sha512(seed);
        BigInteger a = Secret(h);
        byte[] pub = Encode(Multiply(a,B));
        var prefix = new byte[32];
        Buffer.BlockCopy(h,32,prefix,0,32);
        BigInteger r = Little(Sha512(prefix,message),0,64) % L;
        byte[] point = Encode(Multiply(r,B));
        BigInteger k = Little(Sha512(point,pub,message),0,64) % L;
        BigInteger s = (r + k * a) % L;
        var signature = new byte[64];
        Buffer.BlockCopy(point,0,signature,0,32);
        Buffer.BlockCopy(Bytes32(s),0,signature,32,32);
        return signature;
    }
}

internal static class KeptVersionChecks {
    internal const string Newer = "9.9.9";
    static void Need(string suite,bool ok,string what) { if (!ok) throw new InvalidOperationException(suite + ": " + what); }

    internal sealed class Package {
        internal string Version;
        internal readonly Dictionary<string,string> Files = new Dictionary<string,string>(StringComparer.Ordinal);
        internal string Channel;
        internal readonly Dictionary<string,byte[]> Blobs = new Dictionary<string,byte[]>(StringComparer.Ordinal);
    }
    static string Hex(byte[] bytes) { return BitConverter.ToString(bytes).Replace("-","").ToLowerInvariant(); }
    static string Sha(string text) { using (var sha = SHA256.Create()) return Hex(sha.ComputeHash(Encoding.UTF8.GetBytes(text))); }
    static byte[] Gzip(string text) {
        using (var memory = new MemoryStream()) {
            using (var zip = new GZipStream(memory,CompressionMode.Compress,true)) { var b = Encoding.UTF8.GetBytes(text); zip.Write(b,0,b.Length); }
            return memory.ToArray();
        }
    }
    internal static readonly byte[] Seed = SHA256.Create().ComputeHash(Encoding.ASCII.GetBytes("kelvaroq kept version self-test key"));
    internal static string Sign(Package p,string expires,byte[] seed,string key) {
        var files = new List<object>();
        foreach (var pair in p.Files) {
            var blob = Gzip(pair.Value);
            string sha = Sha(pair.Value);
            p.Blobs[sha] = blob;
            files.Add(new Dictionary<string,object> { {"path",pair.Key}, {"size",(long)Encoding.UTF8.GetByteCount(pair.Value)}, {"sha256",sha}, {"blob_size",(long)blob.Length} });
        }
        var manifest = new Dictionary<string,object> { {"format",1}, {"product","kelvaroq"}, {"channel","testers"}, {"version",p.Version},
            {"sequence",1L}, {"published","2026-12-15T00:00:00Z"}, {"expires",expires}, {"rollout",100},
            {"notes",new Dictionary<string,string> { {"en","Kept version self-test"} }}, {"files",files} };
        byte[] payload = Encoding.UTF8.GetBytes(Kelvaroq.Files.Json.Serialize(manifest));
        return Kelvaroq.Files.Json.Serialize(new SignedChannel { payload = Convert.ToBase64String(payload),
            signatures = new List<ChannelSignature> { new ChannelSignature { key = key, sig = Convert.ToBase64String(TestSigner.Sign(seed,payload)) } } });
    }
    static Package Make(string version,bool newer) {
        var p = new Package { Version = version };
        string side = newer ? "new" : "old";
        p.Files["Kelvaroq.exe"] = side + " main " + version;
        p.Files["kelvaroq-desktop.exe"] = side + " desktop " + version;
        p.Files["native/kelvaroq-engine.exe"] = side + " engine " + version;
        p.Files["native/build.json"] = "{\"cache_digest\":\"key-" + side + "\"}";
        p.Files["shared.dll"] = "the same in both releases";
        p.Files[newer ? "added.txt" : "old.txt"] = newer ? "only in the newer release" : "only in the older release";
        var listed = p.Files.Keys.Concat(new[]{UpdateManifest.FileList}).OrderBy(k => k,StringComparer.Ordinal).ToList();
        p.Files[UpdateManifest.FileList] = "{\"format\":1,\"files\":[" + String.Join(",",listed.Select(k => "\"" + k + "\"")) + "]}";
        return p;
    }

    internal sealed class Fixture {
        internal string Root, Install, Updates, Current;
        internal UpdateStore Store;
        internal Package Old, New;
        internal string SavedRoot, SavedKey;
        internal bool SavedTestKeys;
        internal readonly DateTime Made = new DateTime(2001,2,3,4,5,6,DateTimeKind.Utc);
        internal void Restore() {
            UpdateKeys.TestKeysForTests = SavedTestKeys; Updater.RootForTests = SavedRoot;
            Environment.SetEnvironmentVariable("KELVAROQ_UPDATE_TEST_KEY",SavedKey);
        }
        internal bool Holds(Package p) {
            foreach (var pair in p.Files)
                if (!File.Exists(Path.Combine(Install,UpdateManifest.Local(pair.Key))) || File.ReadAllText(Path.Combine(Install,UpdateManifest.Local(pair.Key))) != pair.Value) return false;
            var other = p == Old ? New : Old;
            return other.Files.Keys.Where(k => !p.Files.ContainsKey(k)).All(k => !File.Exists(Path.Combine(Install,UpdateManifest.Local(k))))
                && File.ReadAllText(Path.Combine(Install,"user.toml")) == "mine";
        }
        internal string KeptFolder(string version) { return KeptVersion.FolderOf(Install,version); }
        internal System.Diagnostics.Process Run(string args) {
            return System.Diagnostics.Process.Start(new System.Diagnostics.ProcessStartInfo(Path.Combine(Environment.SystemDirectory,"cmd.exe"),args) { UseShellExecute = false, CreateNoWindow = true });
        }
    }
    internal static Fixture Prepare(string root,string suite,bool update = true) {
        var f = new Fixture { Root = root, Current = Product.Version };
        f.SavedTestKeys = UpdateKeys.TestKeysForTests; f.SavedRoot = Updater.RootForTests; f.SavedKey = Environment.GetEnvironmentVariable("KELVAROQ_UPDATE_TEST_KEY");
        f.Updates = Path.Combine(root,"updates");
        f.Install = Directory.CreateDirectory(Path.Combine(root,"install")).FullName;
        Updater.RootForTests = f.Updates;
        UpdateKeys.TestKeysForTests = true;
        Environment.SetEnvironmentVariable("KELVAROQ_UPDATE_TEST_KEY","kept1:" + Convert.ToBase64String(TestSigner.Public(Seed)));
        Need(suite,UpdateKeys.Trusted().ContainsKey("kept1"),"the tests' key trusted during a self-test");
        f.Store = new UpdateStore(f.Updates,f.Install);
        f.Old = Make(f.Current,false); f.New = Make(Newer,true);
        f.Old.Channel = Sign(f.Old,"2001-01-01T00:00:00Z",Seed,"kept1");
        f.New.Channel = Sign(f.New,"2099-01-01T00:00:00Z",Seed,"kept1");
        foreach (var pair in f.Old.Files) {
            string file = Path.Combine(f.Install,UpdateManifest.Local(pair.Key));
            Directory.CreateDirectory(Path.GetDirectoryName(file));
            File.WriteAllText(file,pair.Value);
            File.SetCreationTimeUtc(file,f.Made);
        }
        File.WriteAllText(Path.Combine(f.Install,"user.toml"),"mine");
        Need(suite,KeptVersion.Remember(f.Store,f.Old.Channel,f.Current) || !KeptVersion.Enabled,"this build's channel file kept");
        if (update) Update(f,suite);
        return f;
    }
    static UpdateRecord Stage(Fixture f,string tag) {
        f.Store.Begin(tag);
        string folder = f.Store.Folder(tag), staged = Path.Combine(folder,"staged");
        Directory.CreateDirectory(staged);
        File.WriteAllText(Path.Combine(folder,KeptVersion.StagedName),f.New.Channel);
        foreach (var pair in f.New.Files) {
            string have = Path.Combine(f.Install,UpdateManifest.Local(pair.Key));
            if (File.Exists(have) && File.ReadAllText(have) == pair.Value) continue;
            string file = Path.Combine(staged,UpdateManifest.Local(pair.Key));
            Directory.CreateDirectory(Path.GetDirectoryName(file));
            File.WriteAllText(file,pair.Value);
        }
        var keep = new HashSet<string>(f.New.Files.Keys.Select(k => UpdateManifest.Local(k)),Files.Names);
        var record = new UpdateRecord { tag = tag, from = f.Current, install = f.Store.Install, staged = staged,
            backup = Path.Combine(f.Store.Install,".kelvaroq-backup-" + f.Current), state = "staged",
            removed = Updater.Shipped(f.Store.Install).Where(x => !keep.Contains(x) && File.Exists(Path.Combine(f.Store.Install,x))).ToList() };
        f.Store.Publish(record);
        return record;
    }
    internal static string Update(Fixture f,string suite) {
        string tag = "v" + Newer;
        var record = Stage(f,tag);
        Need(suite,record.state == "staged" && record.from == f.Current,"the update prepared");
        Need(suite,!KeptVersion.Enabled || KeptVersion.Channel(Path.Combine(f.Store.Folder(tag),KeptVersion.StagedName),Newer) != null,
            "the release's channel file beside its download");
        string outcome = Updater.Run(f.Store,record.tag,0,folder => { Updater.Confirm(f.Store,Newer); return f.Run("/c ping -n 2 127.0.0.1 >nul"); },TimeSpan.FromSeconds(30));
        Need(suite,outcome == "confirmed","the update confirmed: " + outcome);
        return record.backup;
    }

    internal static void Run(string root,string home,string suite) {
        if (suite == "keptVersion") Keeping(root);
        else if (suite == "versionSwitch") Switching(root);
        else Declining(root,home);
    }

    static void Keeping(string root) {
        const string suite = "keptVersion";
        var rfcSeed = Enumerable.Range(0,32).Select(i => Convert.ToByte("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60".Substring(i * 2,2),16)).ToArray();
        Need(suite,Hex(TestSigner.Public(rfcSeed)) == "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a" &&
            Hex(TestSigner.Sign(rfcSeed,new byte[0])) == "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
            "the tests' signer");
#if KELVAROQ_PC_BIND
        string program = Path.Combine(root,"tester-desktop.exe");
        var head = new byte[(1 << 20) - 100];
        new Random(43).NextBytes(head);
        byte[] open = Encoding.ASCII.GetBytes("KELVAROQ-BUILD-PQ1["), close = Encoding.ASCII.GetBytes("]KV-END"), tail = Encoding.ASCII.GetBytes("end of the program");
        using (var file = File.Create(program)) {
            file.Write(head,0,head.Length - open.Length); file.Write(open,0,open.Length);
            var blank = Encoding.ASCII.GetBytes(new string(' ',TesterField.Size)); file.Write(blank,0,blank.Length);
            file.Write(close,0,close.Length); file.Write(tail,0,tail.Length);
        }
        string shipped = Updater.HashFile(program);
        string claim = Pub46Checks.Claim('c',"0.3.1-test.42");
        TesterField.Install(program,claim);
        string read;
        Need(suite,Updater.HashFile(program) != shipped && TesterField.BlankHash(program,out read) == shipped && read == claim,"a tester's launcher not checked as shipped");
#endif
        string saved = Environment.GetEnvironmentVariable(KeptVersion.Switch);
        var f = Prepare(root,suite,false);
        try {
            Environment.SetEnvironmentVariable(KeptVersion.Switch,null);
            Need(suite,KeptVersion.Find(f.Install,f.Current) == null && KeptVersion.Folders(f.Install).Count == 0,"nothing kept before an update");
            string backup = Update(f,suite);
            Need(suite,f.Holds(f.New) && f.Store.Load().state == "done" && !Directory.Exists(backup) && !Directory.Exists(f.Store.Folder("v" + Newer)),
                "the update itself changed");
            string kept = f.KeptFolder(f.Current), files = Path.Combine(kept,KeptVersion.FilesFolder);
            var inside = KeptVersion.Relative(files).OrderBy(x => x,StringComparer.Ordinal).ToList();
            var expected = f.Old.Files.Keys.Where(k => k != "shared.dll").Select(UpdateManifest.Local).OrderBy(x => x,StringComparer.Ordinal).ToList();
            Need(suite,inside.SequenceEqual(expected,StringComparer.OrdinalIgnoreCase),"the files kept: " + String.Join(", ",inside));
            Need(suite,inside.All(x => File.ReadAllText(Path.Combine(files,x)) == f.Old.Files[x.Replace('\\','/')]),"a kept file changed");
            Need(suite,inside.All(x => File.GetCreationTimeUtc(Path.Combine(files,x)) == f.Made),"a kept file copied instead of moved");
            Need(suite,KeptVersion.Channel(KeptVersion.InstalledPath(f.Store),Newer) != null,"the new version's channel file not the installed one");
            var found = KeptVersion.Find(f.Install,Newer);
            Need(suite,found != null && found.Version == f.Current && KeptVersion.Find(f.Install,f.Current) == null,"the kept version not found, or offered to itself");
            Need(suite,KeptVersion.Verify(found,f.Install,Newer).Version == f.Current,"the kept version's whole check");
            Console.WriteLine("keptVersion: " + f.Current + " kept beside " + Newer + ", " + inside.Count + " files moved, none copied");

            string stale = f.KeptFolder("0.0.1"), junk = Path.Combine(f.Install,KeptVersion.Prefix + "x");
            Directory.CreateDirectory(Path.Combine(stale,KeptVersion.FilesFolder)); File.WriteAllText(Path.Combine(stale,KeptVersion.FilesFolder,"a.txt"),"a");
            Directory.CreateDirectory(junk);
            var places = new StoreClean.Places { Install = f.Install, Updates = f.Updates, Version = Newer, Home = Path.Combine(root,"home"), Temp = Path.Combine(root,"temp") };
            var swept = StoreClean.StaleKept(places).Select(Path.GetFileName).OrderBy(x => x,StringComparer.Ordinal).ToList();
            Need(suite,swept.SequenceEqual(new[]{KeptVersion.Prefix + "0.0.1",KeptVersion.Prefix + "x"}),"the clean's kept folders: " + String.Join(", ",swept));
            Need(suite,!StoreClean.StaleBackups(places).Any(),"a kept folder taken for an update's backup");
            File.WriteAllText(Path.Combine(f.Store.Root,VersionSwitch.JournalName),Files.Json.Serialize(new SwitchRecord { format = 1, install = f.Install,
                target = f.Current, from = Newer, state = "switching", incoming = new List<string>(), outgoing = new List<string>() }));
            Need(suite,StoreClean.StaleKept(places).Count == 0 && StoreClean.Updating(f.Updates),"the clean during a switch");
            File.Delete(Path.Combine(f.Store.Root,VersionSwitch.JournalName));
            StoreClean.Run(places,() => false,DateTime.UtcNow,null);
            Need(suite,!Directory.Exists(stale) && !Directory.Exists(junk) && KeptVersion.Find(f.Install,Newer) != null,"the clean removed the kept version, or left the others");
            KeptVersion.DropOthers(f.Install,f.Current);
            Need(suite,KeptVersion.Folders(f.Install).Count == 1,"one kept version only");

            string cache = Path.Combine(root,"cache"), keptGeneration = Path.Combine(cache,CacheKeeper.OldFolder,"20261201-000000"),
                otherGeneration = Path.Combine(cache,CacheKeeper.OldFolder,"20261202-000000");
            Directory.CreateDirectory(keptGeneration); File.WriteAllText(Path.Combine(keptGeneration,CacheKeeper.KeyFile),"key-old\n");
            Directory.CreateDirectory(otherGeneration); File.WriteAllText(Path.Combine(otherGeneration,CacheKeeper.KeyFile),"key-other\n");
            var held = KeptVersion.CacheKeys(f.Install);
            var removable = CacheKeeper.Removable(cache,held);
            Need(suite,held.SetEquals(new[]{"key-old"}) && removable.Count == 1 && Files.Names.Equals(removable[0],otherGeneration),"the kept version's shaders not kept");

            Environment.SetEnvironmentVariable(KeptVersion.Switch,"0");
            var off = Prepare(Path.Combine(root,"off"),suite,false);
            string offBackup = Update(off,suite);
            Need(suite,off.Holds(off.New) && !Directory.Exists(offBackup) && KeptVersion.Folders(off.Install).Count == 0 &&
                !File.Exists(KeptVersion.InstalledPath(off.Store)),"the switch off: something kept");
            Need(suite,off.Store.Load().state == "done" && off.Holds(off.New),"the switch off: the update changed");
            Console.WriteLine("keptVersion: one version only, the clean and the shader cache leave it, KELVAROQ_KEEP_PREVIOUS=0 keeps nothing");
        } finally { Environment.SetEnvironmentVariable(KeptVersion.Switch,saved); f.Restore(); }
    }

    static void Switching(string root) {
        const string suite = "versionSwitch";
        var f = Prepare(root,suite);
        int lockedBefore = Updater.LockedRetries;
        try {
            var kept = KeptVersion.Find(f.Install,Newer);
            Need(suite,kept != null && kept.Version == f.Current,"no kept version");
            string record = Path.Combine(kept.Folder,KeptVersion.RecordName), keptText = File.ReadAllText(record);
            Func<bool> untouched = () => f.Holds(f.New) && KeptVersion.Find(f.Install,Newer) != null && VersionSwitch.Load(f.Store) == null;
            Action<string,string> refused = (what,key) => {
                try { VersionSwitch.Plan(f.Store,kept,Newer); Need(suite,false,what + ": accepted"); }
                catch (Problem e) { Need(suite,e.Message == key && e.Args.Length == 1 && (string)e.Args[0] == f.Current,what + ": " + e.Message); }
            };
            var signed = Files.Json.Deserialize<KeptRecord>(keptText);
            var envelope = Files.Json.Deserialize<SignedChannel>(signed.channel);
            var bytes = Convert.FromBase64String(envelope.payload); bytes[bytes.Length / 2] ^= 1;
            envelope.payload = Convert.ToBase64String(bytes);
            File.WriteAllText(record,Files.Json.Serialize(new KeptRecord { format = 1, version = signed.version, channel = Files.Json.Serialize(envelope) }));
            Need(suite,KeptVersion.Find(f.Install,Newer) == null,"an altered signature offered");
            refused("an altered signature","rollbackUntrusted");
            var foreign = Make(f.Current,false);
            foreign.Channel = Sign(foreign,"2099-01-01T00:00:00Z",SHA256.Create().ComputeHash(Encoding.ASCII.GetBytes("another key")),"kept1");
            File.WriteAllText(record,Files.Json.Serialize(new KeptRecord { format = 1, version = f.Current, channel = foreign.Channel }));
            Need(suite,KeptVersion.Find(f.Install,Newer) == null,"a foreign signature offered");
            refused("a foreign signature","rollbackUntrusted");
            File.WriteAllText(record,keptText);
            Need(suite,untouched(),"the installation changed by a refusal");
            string engine = Path.Combine(kept.Content,"native","kelvaroq-engine.exe"), engineText = File.ReadAllText(engine);
            File.WriteAllText(engine,engineText.Substring(0,engineText.Length - 1) + "X");
            Need(suite,KeptVersion.Find(f.Install,Newer) != null,"sizes alone hide the row");
            refused("an altered kept file","rollbackDamaged");
            File.WriteAllText(engine,engineText);
            string shared = Path.Combine(f.Install,"shared.dll"), sharedText = File.ReadAllText(shared);
            File.WriteAllText(shared,sharedText.Substring(0,sharedText.Length - 1) + "X");
            refused("an altered shared file","rollbackDamaged");
            File.WriteAllText(shared,sharedText);
            File.WriteAllText(Path.Combine(kept.Content,"extra.dll"),"x");
            Need(suite,KeptVersion.Find(f.Install,Newer) == null,"an unsigned file offered");
            File.Delete(Path.Combine(kept.Content,"extra.dll"));
            Need(suite,untouched(),"the installation changed by a refusal");
            Console.WriteLine("versionSwitch: an altered signature, a foreign key, an altered file and an unsigned file refused, nothing moved");

            foreach (string failing in new[]{"exited","timeout","locked"}) {
                var plan = VersionSwitch.Plan(f.Store,KeptVersion.Find(f.Install,Newer),Newer);
                int starts = 0;
                string outcome;
                if (failing == "locked") {
                    Updater.LockedRetries = 3;
                    using (new FileStream(Path.Combine(f.Install,"native","kelvaroq-engine.exe"),FileMode.Open,FileAccess.Read,FileShare.None))
                        outcome = VersionSwitch.Run(f.Store,plan.target,0,folder => { starts++; return f.Run("/c exit 0"); },TimeSpan.FromSeconds(3));
                    Updater.LockedRetries = lockedBefore;
                } else outcome = VersionSwitch.Run(f.Store,plan.target,0,folder => {
                    starts++;
                    return f.Run(starts == 1 ? (failing == "exited" ? "/c exit 3" : "/c ping -n 30 127.0.0.1 >nul") : "/c exit 0");
                },TimeSpan.FromSeconds(3));
                var after = VersionSwitch.Load(f.Store);
                string reason = failing == "locked" ? @"locked:native\kelvaroq-engine.exe" : failing;
                Need(suite,outcome == "restored" && after.state == "restored" && after.reason == reason && starts == (failing == "locked" ? 1 : 2),
                    failing + ": " + outcome + " " + (after == null ? "?" : after.state + " " + after.reason) + " " + starts);
                Need(suite,f.Holds(f.New) && !Directory.Exists(f.KeptFolder(Newer)),failing + ": the version left not put back whole");
                var still = KeptVersion.Find(f.Install,Newer);
                Need(suite,still != null && still.Version == f.Current && KeptVersion.Verify(still,f.Install,Newer) != null,failing + ": the kept version lost");
                var said = VersionSwitch.Notice(f.Store,Newer);
                Need(suite,said != null && said.state == "restored" && VersionSwitch.Notice(f.Store,Newer) == null,failing + ": not said once");
                Need(suite,KeptVersion.Left(f.Store,f.Current) == null,failing + ": the version left marked");
            }
            Console.WriteLine("versionSwitch: an exit, no window in time and a held file each undone, every file back");

            var cut = VersionSwitch.Plan(f.Store,KeptVersion.Find(f.Install,Newer),Newer);
            string aside = Path.Combine(f.KeptFolder(Newer),KeptVersion.FilesFolder);
            Directory.CreateDirectory(Path.Combine(aside,"native"));
            File.Move(Path.Combine(f.Install,"native","kelvaroq-engine.exe"),Path.Combine(aside,"native","kelvaroq-engine.exe"));
            File.Move(Path.Combine(KeptVersion.FolderOf(f.Install,f.Current),KeptVersion.FilesFolder,"native","kelvaroq-engine.exe"),Path.Combine(f.Install,"native","kelvaroq-engine.exe"));
            File.Move(Path.Combine(f.Install,"added.txt"),Path.Combine(aside,"added.txt"));
            cut.state = "switching"; cut.helper = 0;
            File.WriteAllText(Path.Combine(f.Store.Root,VersionSwitch.JournalName),Files.Json.Serialize(cut));
            Need(suite,VersionSwitch.Recover(f.Store,Newer) && f.Holds(f.New) && VersionSwitch.Load(f.Store).reason == "interrupted" &&
                KeptVersion.Find(f.Install,Newer) != null && !VersionSwitch.Recover(f.Store,Newer),"a switch cut short not undone");
            VersionSwitch.Notice(f.Store,Newer);
            Console.WriteLine("versionSwitch: a switch cut short undone at the next start");

            var go = VersionSwitch.Plan(f.Store,KeptVersion.Find(f.Install,Newer),Newer);
            var inExpected = f.Old.Files.Keys.Where(k => k != "shared.dll").Select(UpdateManifest.Local);
            var outExpected = f.New.Files.Keys.Where(k => k != "shared.dll").Select(UpdateManifest.Local);
            Need(suite,go.incoming.OrderBy(x => x).SequenceEqual(inExpected.OrderBy(x => x)) && go.outgoing.OrderBy(x => x).SequenceEqual(outExpected.OrderBy(x => x)),
                "the plan: in " + String.Join(", ",go.incoming) + "; out " + String.Join(", ",go.outgoing));
            int opened = 0;
            string done = VersionSwitch.Run(f.Store,go.target,0,folder => { opened++; VersionSwitch.Confirm(f.Store,f.Current); return f.Run("/c ping -n 2 127.0.0.1 >nul"); },TimeSpan.FromSeconds(30));
            var journal = VersionSwitch.Load(f.Store);
            Need(suite,done == "done" && opened == 1 && journal.state == "done","the switch: " + done + " " + (journal == null ? "?" : journal.state));
            Need(suite,f.Holds(f.Old),"the kept version not in place");
            Need(suite,f.Old.Files.Keys.All(k => File.GetCreationTimeUtc(Path.Combine(f.Install,UpdateManifest.Local(k))) == f.Made),"a file copied instead of moved");
            Need(suite,!Directory.Exists(f.KeptFolder(f.Current)),"the kept version's folder left");
            var left = KeptVersion.Find(f.Install,f.Current);
            Need(suite,left != null && left.Version == Newer && KeptVersion.Verify(left,f.Install,f.Current) != null,"the version left not kept in turn");
            Need(suite,KeptVersion.Channel(KeptVersion.InstalledPath(f.Store),f.Current) != null,"the kept version's channel file not the installed one");
            Need(suite,KeptVersion.Left(f.Store,f.Current) == Newer,"the version left not marked");
            var told = VersionSwitch.Notice(f.Store,f.Current);
            Need(suite,told != null && told.target == f.Current && told.from == Newer && VersionSwitch.Notice(f.Store,f.Current) == null,"the switch not said once");
            Console.WriteLine("versionSwitch: back to " + f.Current + ", " + Newer + " kept in turn, nothing copied");

            var back = VersionSwitch.Plan(f.Store,left,f.Current);
            string again = VersionSwitch.Run(f.Store,back.target,0,folder => { VersionSwitch.Confirm(f.Store,Newer); return f.Run("/c ping -n 2 127.0.0.1 >nul"); },TimeSpan.FromSeconds(30));
            Need(suite,again == "done" && f.Holds(f.New) && KeptVersion.Find(f.Install,Newer) != null && KeptVersion.Find(f.Install,Newer).Version == f.Current,"back again: " + again);
            Need(suite,KeptVersion.Left(f.Store,Newer) == null,"a marker left after going forward");

            var late = VersionSwitch.Plan(f.Store,KeptVersion.Find(f.Install,Newer),Newer);
            late.state = "switched"; late.helper = 0;
            File.WriteAllText(Path.Combine(f.Store.Root,VersionSwitch.JournalName),Files.Json.Serialize(late));
            Need(suite,!VersionSwitch.Recover(f.Store,f.Current),"a switch waiting for its window undone by that version");
            Need(suite,VersionSwitch.Recover(f.Store,Newer) && VersionSwitch.Load(f.Store).state == "restored" && f.Holds(f.New),"a switch whose version never opened not undone");
            Console.WriteLine("versionSwitch: back again in one click; a helper gone handled at the next start");
        } finally { Updater.LockedRetries = lockedBefore; f.Restore(); }
    }

    static void Declining(string root,string home) {
        const string suite = "versionDeclined";
        string saved = Environment.GetEnvironmentVariable(KeptVersion.Switch);
        var f = Prepare(root,suite,false);
        try {
            Environment.SetEnvironmentVariable(KeptVersion.Switch,null);
            string current = Product.Version, newer = Newer, newest = "9.9.10";
            var store = UpdateStore.Current;
            KeptVersion.Leave(store,newer,current);
            Need(suite,KeptVersion.Left(store,current) == newer,"the version left");
            Need(suite,KeptVersion.Left(store,newer) == null,"the marker once that version is installed again");

            Shell.KeptVersionWindow(home,suite,newer,f.New.Channel,newest);
            KeptVersion.Leave(store,current,newer);
            Need(suite,KeptVersion.Left(store,current) == null,"the marker cleared");
            foreach (string code in Locale.Codes) {
                var words = new Locale(code);
                string to = words.T("rollbackTo","0.3.1-test.42"), body = words.T("rollbackDoneBody","0.3.1-test.43");
                Need(suite,to.Contains("0.3.1-test.42") && body.Contains("0.3.1-test.43") && !String.IsNullOrWhiteSpace(words.T("keptHint")),code + ": the words");
                Need(suite,code == "en" || (to != new Locale("en").T("rollbackTo","0.3.1-test.42") && words.T("keptHint") != new Locale("en").T("keptHint")),code + ": not translated");
                Need(suite,words.T("rollbackAsk","0.3.1-test.42") != to && !words.T("rollbackAskBody").Contains("0.3.1-test.42"),code + ": the question says its title again");
            }
            Console.WriteLine("versionDeclined: the version left marked, the row in " + Locale.Codes.Length + " languages");
        } finally { Environment.SetEnvironmentVariable(KeptVersion.Switch,saved); f.Restore(); }
    }
}

internal sealed partial class Shell {
    internal static void KeptVersionWindow(string home,string suite,string left,string leftChannel,string newest) {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException(suite + ": " + what); };
        UiContext();
        var shell = new Shell(home,new Preferences { onboarded = true, language = "en" },false);
        shell.keptVersion = new Kept { Version = left, Folder = "" };
        var page = new StackPanel();
        shell.UpdatesSection(page);
        var texts = LogicalTexts(page).ToList();
        need(texts.Contains(shell.T("keptLeft")) && texts.Contains(shell.T("keptHint")) && texts.Contains(shell.T("rollbackTo",left)),"the kept version's row: " + String.Join(" | ",texts));
        shell.keptVersion = null;
        page = new StackPanel();
        shell.UpdatesSection(page);
        need(!LogicalTexts(page).Contains(shell.T("rollbackTo",left)),"a row without its kept files");
        string previous = DemoPrevious(Product.Version);
        shell.keptVersion = new Kept { Version = previous, Folder = "" };
        page = new StackPanel();
        shell.UpdatesSection(page);
        texts = LogicalTexts(page).ToList();
        need(texts.Contains(shell.T("keptPrevious")) && texts.Contains(shell.T("rollbackTo",previous)),"the previous version's row");
        need(shell.overlay != null,"no overlay for the question");
        shell.AskRollback(shell.keptVersion);
        var asked = LogicalTexts(shell.overlay).ToList();
        need(asked.Contains(shell.T("rollbackAsk",previous)) && asked.Contains(shell.T("rollbackAskBody")) && asked.Contains(shell.T("rollbackConfirm")),"the question: " + String.Join(" | ",asked));
    }
}
}
