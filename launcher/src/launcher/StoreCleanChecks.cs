// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Text;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;

namespace Kelvaroq {
internal static class StoreCleanChecks {
    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException("storeClean: " + what); }
    static string Put(string file,int bytes) {
        Directory.CreateDirectory(Path.GetDirectoryName(file));
        File.WriteAllBytes(file,new byte[bytes]);
        return file;
    }
    static string Text(string file,string text) {
        Directory.CreateDirectory(Path.GetDirectoryName(file));
        File.WriteAllText(file,text,new UTF8Encoding(false));
        return file;
    }
    static void Age(string path,DateTime when) {
        if (Directory.Exists(path)) {
            foreach (string e in Directory.GetFileSystemEntries(path,"*",SearchOption.AllDirectories))
                if (Directory.Exists(e)) Directory.SetLastWriteTimeUtc(e,when); else File.SetLastWriteTimeUtc(e,when);
            Directory.SetLastWriteTimeUtc(path,when);
        } else File.SetLastWriteTimeUtc(path,when);
    }
    static bool Junction(string link,string target) {
        try {
            var p = Process.Start(new ProcessStartInfo("cmd.exe","/c mklink /J \"" + link + "\" \"" + target + "\"") { CreateNoWindow = true, UseShellExecute = false, RedirectStandardOutput = true });
            p.StandardOutput.ReadToEnd(); p.WaitForExit(10000);
            return Directory.Exists(link) && (File.GetAttributes(link) & FileAttributes.ReparsePoint) != 0;
        } catch (Exception e) { if (e is System.ComponentModel.Win32Exception || e is IOException || e is InvalidOperationException) return false; throw; }
    }
    internal static StoreClean.Places PlacesIn(string root) {
        string home = Path.Combine(root,"home");
        return new StoreClean.Places { Home = home, Logs = home, Updates = Path.Combine(root,"local","Kelvaroq","updates"), Install = Path.Combine(root,"install"),
            Cache = Path.Combine(root,"cache"), Data = Path.Combine(root,"data"), Temp = Path.Combine(root,"temp"), Version = "0.3.1-test.42" };
    }

    internal static void Run(string root) {
        Need(StoreClean.Enabled,"on by default");
        var p = PlacesIn(root);
        var now = DateTime.UtcNow;
        var old = now.AddDays(-10);
        string up = p.Updates;
        Directory.CreateDirectory(p.Install);
        Put(Path.Combine(p.Install,"Kelvaroq.exe"),10);

        Text(Path.Combine(up,"update.json"),"{\"format\":1,\"tag\":\"v0.3.1-test.41\",\"state\":\"done\"}");
        string t5 = Path.Combine(up,"v0.3.1-test.5"), t41 = Path.Combine(up,"v0.3.1-test.41"), t43 = Path.Combine(up,"v0.3.1-test.43"), t44 = Path.Combine(up,"v0.3.1-test.44");
        Put(Path.Combine(t5,"blobs","a.gz"),1000); Put(Path.Combine(t41,"staged","native","kelvaroq-engine.exe"),2000);
        Put(Path.Combine(t43,"blobs","b.gz.partial"),300); Put(Path.Combine(t44,"blobs","c.gz"),400); Age(t44,old);
        Put(Path.Combine(up,"helper","kelvaroq-desktop.exe"),50);
        Put(Path.Combine(up,"notes","x"),5);
        string t6 = Path.Combine(up,"v0.3.1-test.6");
        Put(Path.Combine(t6,"saves","slot"),7);
        string own = new UpdateStore(up,p.Install).Root;
        Text(Path.Combine(own,"update.json"),"{\"format\":1,\"tag\":\"v0.3.1-test.43\",\"state\":\"staged\",\"backup\":"
            + Files.Json.Serialize(Path.Combine(p.Install,".kelvaroq-backup-0.3.1-test.42")) + "}");
        Put(Path.Combine(own,"v0.3.1-test.43","staged","Kelvaroq.exe"),60); Put(Path.Combine(own,"helper","kelvaroq-desktop.exe"),50);
        Put(Path.Combine(own,"v0.3.1-test.40","blobs","d.gz"),70);
        string other = Path.Combine(up,"0123456789abcdef01234567");
        Put(Path.Combine(other,"v0.3.1-test.40","blobs","e.gz"),80);
        Put(Path.Combine(other,"v0.3.1-test.39","blobs","f.gz"),90); Age(Path.Combine(other,"v0.3.1-test.39"),old);
        string b41 = Path.Combine(p.Install,".kelvaroq-backup-0.3.1-test.41"), b42 = Path.Combine(p.Install,".kelvaroq-backup-0.3.1-test.42"), bx = Path.Combine(p.Install,".kelvaroq-backup-x");
        Put(Path.Combine(b41,"Kelvaroq.exe"),100); Put(Path.Combine(b42,"Kelvaroq.exe"),100); Put(Path.Combine(bx,"Kelvaroq.exe"),100);
        Need(!StoreClean.Updating(up),"staged and done: no update under way");
        string s1 = Path.Combine(p.Temp,"Kelvaroq-Setup-0123456789"), s2 = Path.Combine(p.Temp,"Kelvaroq-Setup-abcdef0123"),
            s3 = Path.Combine(p.Temp,"Kelvaroq-Setup-1111111111"), s4 = Path.Combine(p.Temp,"Kelvaroq-Setup-zz");
        Put(Path.Combine(s1,"Kelvaroq-Setup.exe"),2000); Text(Path.Combine(s1,"install.log"),"log"); Age(s1,now.AddDays(-2));
        Put(Path.Combine(s2,"Kelvaroq-Setup.exe"),2000);
        Put(Path.Combine(s3,"Kelvaroq-Setup.exe"),2000); Text(Path.Combine(s3,"notes.txt"),"mine"); Age(s3,now.AddDays(-2));
        Put(Path.Combine(s4,"Kelvaroq-Setup.exe"),2000); Age(s4,now.AddDays(-2));
        string c = p.Cache;
        Put(Path.Combine(c,"images","former-image-0123456789abcdef.dll"),500); Put(Path.Combine(c,"images","kelvaroq-image-0123456789abcdef.dll"),500);
        Put(Path.Combine(c,"pipelines","host-pipelines.bin"),600); Put(Path.Combine(c,"pipelines","early-pipelines.txt"),10);
        Put(Path.Combine(c,"pipelines","precompile.lock"),0); Put(Path.Combine(c,"pipelines","warm-v1","0002de32"),66);
        Put(Path.Combine(c,"pipelines","precompiled-v1.txt"),10);
        Put(Path.Combine(c,"series-x","images","kelvaroq-image-0123456789abcdef.dll"),500);
        Put(Path.Combine(c,"series-x","pipelines","series-x","created-pipelines.bin"),100);
        string home = p.Home;
        for (int i = 0; i < 45; i++) Age(Put(Path.Combine(home,"crash-2026121" + (i % 10) + "-" + i.ToString("000") + ".dmp"),100),now.AddMinutes(-i));
        Text(Path.Combine(home,"crash-20261210-000.txt"),"report");
        string outbox = Path.Combine(home,"outbox");
        for (int i = 0; i < 12; i++) Age(Put(Path.Combine(outbox,"r" + i.ToString("00") + ".kvseal"),100),now.AddDays(-2).AddMinutes(-i));
        Age(Put(Path.Combine(outbox,"x.kvseal.part"),10),now.AddDays(-2)); Put(Path.Combine(outbox,"y.kvseal.part"),10);
        string runs = Benchmark.Runs(home);
        var runNames = new List<string>();
        for (int i = 0; i < 102; i++) {
            string run = Path.Combine(runs,old.AddMinutes(-i).ToString("yyyyMMdd-HHmmss",System.Globalization.CultureInfo.InvariantCulture));
            Put(Path.Combine(run,"7952987A","saves","SARC0000~0","slot"),20); Text(Path.Combine(run,"graphics.json"),"{}"); Put(Path.Combine(run,"presents.csv"),30);
            Age(run,old.AddMinutes(-i)); runNames.Add(run);
        }
        string youngRun = Path.Combine(runs,now.ToString("yyyyMMdd-HHmmss",System.Globalization.CultureInfo.InvariantCulture) + "-" + Guid.NewGuid().ToString("N"));
        Put(Path.Combine(youngRun,"presents.csv"),30);
        Put(Path.Combine(runs,"first","results.json"),5); Age(Path.Combine(runs,"first"),old.AddDays(-30));
        string sessions = Path.Combine(home,MeasuredSession.Folder);
        string auto = Path.Combine(sessions,"auto-20261211-205659-701d3de7299a42b3983f407508132901");
        Put(Path.Combine(auto,"presents.csv"),40); Age(auto,old.AddDays(-30));
        var sessionNames = new List<string>();
        for (int i = 0; i < 22; i++) {
            string s = Path.Combine(sessions,old.AddHours(-i).ToString("yyyyMMdd-HHmmss",System.Globalization.CultureInfo.InvariantCulture) + "-" + Guid.NewGuid().ToString("N"));
            Put(Path.Combine(s,"presents.csv"),50); Age(s,old.AddHours(-i)); sessionNames.Add(s);
        }
        Text(Path.Combine(home,"settings"),"{}"); Text(Path.Combine(home,"kvsig1-identity"),"sealed"); Text(Path.Combine(home,"kvsig1-state.json"),"{}");
        Put(Path.Combine(p.Data,"7952987A","saves","SARC0000~0","slot"),20);
        Put(Path.Combine(home,"snapshots","20261206-222323-5014232-4e5e121df40642d79472b55b53bb70f1.zip"),20);

        var before = StoreClean.Measure(p,now);
        Func<List<StoreClean.Kind>,string,StoreClean.Kind> kind = (list,k) => list.First(x => x.Key == k);
        Need(before.Count == StoreClean.Kinds.Length && before.All(k => k.Measured),"every kind measured");
        Need(kind(before,"updates").Freeable >= 1000 + 2000 + 400 + 50 + 70 + 90 + 100 + 2000 + 5 && kind(before,"saves").Freeable == 0
            && kind(before,"saves").Bytes == 20 && kind(before,"logs").Freeable >= 5 * 100 + 2 * 100 + 10 && kind(before,"benches").Freeable == 3 * 52 + 2 * 50
            && kind(before,"shaders").Freeable == 500 + 600 + 10 + 66,"what a clean would free (updates " + kind(before,"updates").Freeable + ", logs "
            + kind(before,"logs").Freeable + ", benches " + kind(before,"benches").Freeable + ")");

        var lines = new List<string>();
        var busy = StoreClean.Run(p,() => true,now,lines.Add);
        Need(busy.Busy && busy.Removed == 0 && Directory.Exists(t5) && lines.Count == 1,"an engine running: nothing removed");

        lines.Clear();
        var done = StoreClean.Run(p,() => false,now,lines.Add);
        Func<string,bool> gone = path => !Directory.Exists(path) && !File.Exists(path);
        Need(gone(t5) && gone(t41) && gone(t44) && gone(Path.Combine(up,"helper")) && !gone(t43) && !gone(Path.Combine(up,"notes")),"the shared folder's downloads");
        Need(File.Exists(Path.Combine(t6,"saves","slot")),"a save inside a stale download stays");
        Need(!gone(Path.Combine(own,"v0.3.1-test.43")) && !gone(Path.Combine(own,"helper")) && gone(Path.Combine(own,"v0.3.1-test.40")),"this installation's folder: the staged update and its helper stay");
        Need(!gone(Path.Combine(other,"v0.3.1-test.40")) && gone(Path.Combine(other,"v0.3.1-test.39")),"another installation's folder: only the old download");
        Need(gone(b41) && !gone(b42) && !gone(bx) && File.Exists(Path.Combine(p.Install,"Kelvaroq.exe")),"an update's previous files: the named backup stays");
        Need(gone(s1) && !gone(s2) && !gone(s3) && !gone(s4),"the installer's temporary folders");
        Need(gone(Path.Combine(c,"images","former-image-0123456789abcdef.dll")) && !gone(Path.Combine(c,"images","kelvaroq-image-0123456789abcdef.dll"))
            && gone(Path.Combine(c,"pipelines","host-pipelines.bin")) && gone(Path.Combine(c,"pipelines","warm-v1")) && gone(Path.Combine(c,"pipelines","early-pipelines.txt"))
            && File.Exists(Path.Combine(c,"pipelines","precompiled-v1.txt")) && File.Exists(Path.Combine(c,"series-x","images","kelvaroq-image-0123456789abcdef.dll"))
            && File.Exists(Path.Combine(c,"series-x","pipelines","series-x","created-pipelines.bin")),"the earliest layout only");
        var dumps = Directory.GetFiles(home,"crash-*.dmp");
        Need(dumps.Length == 40 && dumps.All(f => File.GetLastWriteTimeUtc(f) > now.AddMinutes(-40.5)) && File.Exists(Path.Combine(home,"crash-20261210-000.txt")),"40 crash dumps, the newest, their report kept");
        Need(Directory.GetFiles(outbox,"*.kvseal").Length == 10 && gone(Path.Combine(outbox,"r11.kvseal")) && gone(Path.Combine(outbox,"r10.kvseal"))
            && gone(Path.Combine(outbox,"x.kvseal.part")) && File.Exists(Path.Combine(outbox,"y.kvseal.part")),"10 unsent reports; an interrupted write a day old");
        Need(runNames.Take(99).All(r => !gone(r)) && runNames.Skip(99).All(gone) && !gone(youngRun) && !gone(Path.Combine(runs,"first")),"100 benchmark runs, the oldest go with their copies");
        Need(sessionNames.Take(20).All(r => !gone(r)) && sessionNames.Skip(20).All(gone) && !gone(auto),"20 measured sessions; the automatic ones are not this cap's");
        Need(File.Exists(Path.Combine(home,"settings")) && File.Exists(Path.Combine(home,"kvsig1-identity")) && File.Exists(Path.Combine(home,"kvsig1-state.json"))
            && File.Exists(Path.Combine(p.Data,"7952987A","saves","SARC0000~0","slot")) && Directory.GetFiles(Path.Combine(home,"snapshots")).Length == 1,"the settings, the identity, the saves and their snapshots stay");
        Need(lines.Any(l => l.StartsWith("Storage: update download ",StringComparison.Ordinal) && l.Contains(" removed, ")) && lines.Any(l => l.Contains("v0.3.1-test.6") && l.Contains(" left in place, "))
            && lines.Any(l => l.StartsWith("Storage: benchmark runs in ",StringComparison.Ordinal) && l.Contains(" 3 of the oldest removed")) && done.Removed > 0 && done.Bytes > 0,
            "each removal said:\n" + String.Join("\n",lines));
        var after = StoreClean.Measure(p,now);
        Need(kind(after,"logs").Freeable == 0 && kind(after,"benches").Freeable == 0 && kind(after,"shaders").Freeable == 0 && kind(after,"updates").Freeable < kind(before,"updates").Freeable,"measured again");

        string bad = Path.Combine(up,"fedcba9876543210fedcba98");
        Text(Path.Combine(bad,"update.json"),"{not json");
        Put(Path.Combine(bad,"v0.3.1-test.1","blobs","g.gz"),10); Age(Path.Combine(bad,"v0.3.1-test.1"),old);
        Put(Path.Combine(p.Install,".kelvaroq-backup-0.3.1-test.30","Kelvaroq.exe"),10);
        Need(!StoreClean.StaleDownloads(p,now).Any(x => x.StartsWith(bad,StringComparison.OrdinalIgnoreCase)) && StoreClean.StaleBackups(p).Count == 0 && StoreClean.Updating(up),
            "an unreadable journal holds its folder and every backup");
        File.Delete(Path.Combine(bad,"update.json"));
        Text(Path.Combine(own,"update.json"),"{\"format\":1,\"tag\":\"v0.3.1-test.43\",\"state\":\"applied\"}");
        Need(StoreClean.Updating(up),"an applied update is under way");

        Refusals(root,p);
        Caps(root,now);
        Links(root,p,now);
        foreach (string code in Locale.Codes) {
            var l = new Locale(code,code);
            foreach (string k in new[]{"diskUse","diskClean","diskCleanTitle","diskNothing","diskMove"}.Concat(StoreClean.Kinds.Select(x => "diskUse." + x)))
                Need(l.T(k).Trim().Length > 0,"the words in " + code + ": " + k);
            Need(l.T("diskFreeable","3 GiB").Contains("3 GiB") && l.T("diskFreed","3 GiB").Contains("3 GiB") && l.T("diskCleanConfirm","3 GiB").Contains("3 GiB")
                && l.T("staleOldCacheHeld","3 GiB").Contains("3 GiB") && l.T("moveNoRoom","D:","9","2").Contains("D:"),"the sizes in " + code);
        }
        Console.WriteLine("storeClean: stale downloads, backups and installer folders, the earliest cache layout and what passes the caps removed; staged, recent, unreadable,"
            + " saves, settings, identity and links kept; nothing while an engine runs (" + done.Removed + " removals, " + done.Bytes + " bytes)");
    }
    static void Refusals(string root,StoreClean.Places p) {
        var done = new StoreClean.Done();
        string slot = Path.Combine(p.Data,"7952987A","saves","SARC0000~0","slot");
        Need(!StoreClean.Remove(Path.Combine(p.Data,"7952987A","saves"),p.Data,"test",done) && File.Exists(slot),"a saves folder");
        Need(!StoreClean.Remove(Path.Combine(p.Data,"7952987A"),p.Data,"test",done) && File.Exists(slot),"a title holding saves");
        Need(!StoreClean.Remove(Path.Combine(p.Home,"settings"),p.Home,"test",done) && File.Exists(Path.Combine(p.Home,"settings")),"the settings");
        Need(!StoreClean.Guarded(p.Home,Path.Combine(p.Home,"kvsig1-identity")),"a 45's kvsig1-identity still guarded");
        Need(!StoreClean.Remove(p.Home,p.Home,"test",done) && Directory.Exists(p.Home),"the root itself");
        string outside = Put(Path.Combine(root,"elsewhere","mine.txt"),3);
        Need(!StoreClean.Remove(outside,p.Home,"test",done) && File.Exists(outside),"outside the root");
        Need(!StoreClean.Remove(Path.Combine(p.Home,"..","elsewhere","mine.txt"),p.Home,"test",done) && File.Exists(outside),"outside the root by ..");
        Need(done.Kept == 6 && done.Removed == 0 && done.Lines.Count == 6 && done.Lines.All(l => l.Contains(" left in place, ")),"each refusal said");
        string run = Path.Combine(root,"copies","20261201-000000");
        Put(Path.Combine(run,"7952987A","saves","slot"),5); Text(Path.Combine(run,"graphics.json"),"{}");
        Need(!StoreClean.Remove(run,Path.Combine(root,"copies"),"test",done) && Directory.Exists(run),"a folder with saves, not a run's copies");
        Need(StoreClean.Remove(run,Path.Combine(root,"copies"),"test",done,true) && !Directory.Exists(run),"a run's copies");
    }
    static void Caps(string root,DateTime now) {
        string folder = Path.Combine(root,"caps");
        for (int i = 0; i < 4; i++) Age(Put(Path.Combine(folder,"a" + i + ".dmp"),1000),now.AddDays(-3).AddMinutes(-i));
        var cap = new StoreClean.Cap { Kind = "test", Folder = folder, Pattern = new System.Text.RegularExpressions.Regex(@"\Aa[0-9]\.dmp\z"), Count = 10, Bytes = 2500 };
        var over = StoreClean.Over(cap,now);
        Need(over.Count == 2 && over[0].EndsWith("a3.dmp") && over[1].EndsWith("a2.dmp"),"the bytes: two kept, the oldest first");
        Age(Put(Path.Combine(folder,"a9.dmp"),5000),now.AddDays(-1));
        over = StoreClean.Over(cap,now);
        Need(over.Count == 4 && !over.Any(o => o.EndsWith("a9.dmp")),"the newest kept whatever its size");
        cap.Count = 0;
        Need(StoreClean.Over(cap,now).Count == 5,"a count of 0: none kept");
        cap.MinAgeDays = 2;
        Need(StoreClean.Over(cap,now).Count == 4 && !StoreClean.Over(cap,now).Any(o => o.EndsWith("a9.dmp")),"the young kept");
        Need(StoreClean.Over(new StoreClean.Cap { Kind = "test", Folder = Path.Combine(root,"none"), Pattern = cap.Pattern, Count = 1 },now).Count == 0,"a missing folder");
    }
    static void Links(string root,StoreClean.Places p,DateTime now) {
        string victim = Path.Combine(root,"victim"), kept = Put(Path.Combine(victim,"keep.txt"),3);
        string stale = Path.Combine(p.Updates,"v0.3.1-test.7");
        Put(Path.Combine(stale,"blobs","h.gz"),10);
        if (!Junction(Path.Combine(stale,"link"),victim)) { Console.WriteLine("storeClean: no junction made here (mklink /J): the links not run"); return; }
        var done = StoreClean.Run(p,() => false,now,null);
        Need(Directory.Exists(stale) && File.Exists(kept) && done.Lines.Any(l => l.Contains("v0.3.1-test.7") && l.Contains(" left in place, ")),"a link inside a download");
        Directory.Delete(Path.Combine(stale,"link"));
        string linked = Path.Combine(root,"linked"), victim2 = Path.Combine(root,"victim2"), inside = Put(Path.Combine(victim2,"v0.3.1-test.3","x"),3);
        Need(Junction(linked,victim2),"a second junction");
        var d2 = new StoreClean.Done();
        Need(!StoreClean.Remove(Path.Combine(linked,"v0.3.1-test.3"),linked,"test",d2) && File.Exists(inside),"a link on the way");
        string runs = Benchmark.Runs(p.Home), victim3 = Path.Combine(root,"victim3"), third = Put(Path.Combine(victim3,"presents.csv"),3);
        Need(Junction(Path.Combine(runs,"20200101-000000"),victim3),"a third junction");
        Age(victim3,now.AddDays(-400));
        var cap = StoreClean.Capped(p).First(x => x.Kind == "benchmark runs");
        cap.Count = 0;
        Need(!StoreClean.Over(cap,now).Any(o => o.EndsWith("20200101-000000")) && File.Exists(third),"a link among a cap's entries");
        Directory.Delete(Path.Combine(runs,"20200101-000000")); Directory.Delete(linked);
    }

    internal static void Old(string root) {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("storeOld: " + what); };
        string cache = Path.Combine(root,"cache");
        Action<string[],string> put = (parts,text) => Text(Path.Combine(new[]{ cache }.Concat(parts).ToArray()),text);
        Func<string[],bool> has = parts => File.Exists(Path.Combine(new[]{ cache }.Concat(parts).ToArray()));
        var t0 = new DateTime(2026,12,8,20,0,0);
        need(CacheKeeper.Retire(cache,"k1",false,t0) == null,"a fresh cache");
        put(new[]{"shared","shaders","ab","t1"},"translation"); put(new[]{"shared","blobs","cd","b1"},"blob");
        put(new[]{"series-x","pipelines","series-x","created-pipelines.bin"},"records");
        string a1 = CacheKeeper.Retire(cache,"k2",true,t0.AddMinutes(1));
        need(a1 != null && CacheKeeper.Recorded(a1) == "k1" && CacheKeeper.Restored == null && !has(new[]{"shared","blobs","cd","b1"}),"set aside with its key");
        put(new[]{"shared","blobs","ef","b2"},"blob2");
        string a2 = CacheKeeper.Retire(cache,"k1",true,t0.AddMinutes(2));
        need(a2 != null && CacheKeeper.Recorded(a2) == "k2" && CacheKeeper.Recorded(cache) == "k1","the newer generation set aside in turn");
        need(CacheKeeper.Restored != null && Files.Names.Equals(CacheKeeper.Restored,a1) && !Directory.Exists(a1) && has(new[]{"shared","blobs","cd","b1"})
            && has(new[]{"shared","shaders","ab","t1"}) && !has(new[]{"shared","blobs","ef","b2"}) && File.Exists(Path.Combine(a2,"shared-blobs","ef","b2")),"a return to k1 takes its generation back");
        need(has(new[]{"series-x","pipelines","series-x","created-pipelines.bin"}),"the lists kept");
        var gens = CacheKeeper.Generations(cache);
        need(gens.Count == 1 && Files.Names.Equals(gens[0],a2),"one generation left");
        need(CacheKeeper.SetAsideAt(a2) == t0.AddMinutes(2) && CacheKeeper.SetAsideAt(Path.Combine(cache,"x")) == null,"when it was set aside");
        const long G = 1L << 30;
        var now = t0.AddHours(1);
        need(!CacheKeeper.Due(true,true,t0,now.AddDays(30),1,4 * G),"never while an update is under way");
        need(CacheKeeper.Due(false,true,t0,now,500 * G,4 * G),"a game prepared under this key");
        need(!CacheKeeper.Due(false,false,t0,now,500 * G,4 * G),"kept for now");
        need(CacheKeeper.Due(false,false,t0,t0.AddDays(CacheKeeper.KeepOldDays),500 * G,4 * G),"after KeepOldDays");
        need(CacheKeeper.Due(false,false,t0,now,11 * G,4 * G) && !CacheKeeper.Due(false,false,t0,now,12 * G,4 * G),"the disk short: under twice its size and the margin");
        need(!CacheKeeper.Due(false,false,t0,now,-1,4 * G) && CacheKeeper.Due(false,false,null,now,500 * G,4 * G),"a free space not given; a name of another launcher");
        Environment.SetEnvironmentVariable("KELVAROQ_STORE_CLEAN","0");
        try {
            need(!StoreClean.Enabled,"the switch off");
            put(new[]{"shared","blobs","gh","b3"},"blob3");
            string a3 = CacheKeeper.Retire(cache,"k2",true,t0.AddMinutes(3));
            need(a3 != null && CacheKeeper.Recorded(a3) == null && CacheKeeper.Restored == null && Directory.Exists(a2),"no key, nothing taken back");
        } finally { Environment.SetEnvironmentVariable("KELVAROQ_STORE_CLEAN",null); }
        Console.WriteLine("storeOld: each generation keeps its key, a return to it takes it back, one generation left; kept while an update is under way,"
            + " deleted once a game is prepared, after " + CacheKeeper.KeepOldDays + " days or when the disk runs short");
    }
}

internal sealed partial class Shell {
    internal static void StoreScreenChecks(string home) {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("storeScreen: " + what); };
        UiContext();
        bool still = Motion.Still; Motion.Still = true;
        string root = Path.GetDirectoryName(home), cache = Path.Combine(root,"cache"), data = Path.Combine(root,"data");
        StoreClean.TempForTests = Path.Combine(root,"store-temp");
        if (Product.ProfileDir == null) throw new InvalidOperationException("storeScreen: a profile of its own is needed");
        StoreClean.Automatic = true;
        Func<string,int,string> put = (file,bytes) => { Directory.CreateDirectory(Path.GetDirectoryName(file)); File.WriteAllBytes(file,new byte[bytes]); return file; };
        Func<string> said = () => {
            string text = "";
            foreach (string folder in new[]{ home, LogFiles.Folder }.Distinct(Files.Names)) {
                string log = Path.Combine(folder,"launcher.log");
                if (File.Exists(log)) text += File.ReadAllText(log);
            }
            return text;
        };
        try {
            string stale = put(Path.Combine(Updater.Root,"v0.1.0","blobs","a.gz"),3 << 20);
            string generation = DateTime.Now.AddHours(-1).ToString("yyyyMMdd-HHmmss",System.Globalization.CultureInfo.InvariantCulture);
            string oldBlob = put(Path.Combine(cache,CacheKeeper.OldFolder,generation,"shared-blobs","x"),2 << 20);
            string slot = put(Path.Combine(data,"7952987A","saves","SARC0000~0","slot"),64), identity = put(Path.Combine(home,"kvsig1-identity"),32);
            EnginePidsProbe = () => new int[0];
            var first = ShellIn(home,new Preferences { onboarded = true, language = "en", cache = cache, data = data });
            Pump(() => !File.Exists(stale) && said().Contains("Shader cache: the previous generation kept"),30000);
            need(!File.Exists(stale) && File.Exists(oldBlob) && File.Exists(slot) && File.Exists(identity),"the start: the download removed, the previous generation, the saves and the identity kept");
            need(said().Contains("Storage: update download ") && said().Contains("Shader cache: the previous generation kept until this engine has prepared a game"),
                "the start says what it removed and what it kept:\n" + said());
            put(stale,3 << 20);
            EnginePidsProbe = () => new[]{ 4242 };
            Shell shell = first;
            foreach (string code in Locale.Codes) {
                var p = new Preferences { onboarded = true, language = code, cache = cache, data = data };
                shell = ShellIn(home,p);
                shell.page = "settings"; shell.section = "storage"; shell.current = null; shell.lastPageFailure = null;
                shell.RenderPage(false);
                need(shell.lastPageFailure == null,code + ": the page built" + (shell.lastPageFailure == null ? "" : " (" + shell.lastPageFailure.Message + ")"));
                need(shell.diskUse != null && shell.diskUse.Count == StoreClean.Kinds.Length && shell.diskUse.All(k => k.Measured),code + ": every kind measured");
                var texts = LogicalTexts(shell.stage).ToList();
                need(texts.Contains(shell.T("diskUse")) && StoreClean.Kinds.All(k => texts.Contains(shell.T("diskUse." + k))),code + ": the card and its kinds");
                need(texts.Contains(shell.T("diskFreeable",shell.Size(3L << 20))) && texts.Contains(shell.T("diskFreeable",shell.Size(2L << 20))),code + ": what can be freed");
                need(shell.diskClean != null && shell.diskClean.IsEnabled,code + ": Clean offered");
                need(Logical(shell.stage).OfType<Button>().Any(b => System.Windows.Automation.AutomationProperties.GetName(b) == shell.T("diskMove")),code + ": Move to another disk offered");
                if (code == "fr")
                    need(shell.T("diskUse") == "Espace disque" && shell.T("diskClean") == "Nettoyer\u2026" && shell.T("diskUse.updates") == "Fichiers de mise \u00e0 jour","the French words");
            }
            need(File.Exists(stale) && File.Exists(oldBlob),"nothing removed while an engine runs");
            shell.diskClean.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
            need(LogicalTexts(shell.overlay).Contains(shell.T("diskCleanConfirm",shell.Size(5L << 20))) && File.Exists(stale) && File.Exists(oldBlob),"the question first, nothing removed");
            shell.CleanDisk(StoreClean.Places.Of(shell.prefs,home));
            need(shell.cleaned == -1 && File.Exists(stale),"an engine running: nothing removed");
            EnginePidsProbe = () => new int[0];
            shell.CleanDisk(StoreClean.Places.Of(shell.prefs,home));
            Pump(() => shell.cleaned >= 0,30000);
            need(shell.cleaned == (5L << 20) && !File.Exists(stale) && !File.Exists(oldBlob),"the download and the old shaders removed (" + shell.cleaned + " bytes)");
            need(File.Exists(slot) && File.Exists(identity),"the saves and the activation identity stay");
            need(said().Contains("Storage: old shaders deleted on the player's request (2 MB)"),"launcher.log says the player's clean");
            var demo = new Shell(home,new Preferences { onboarded = true, language = "fr" },true);
            demo.page = "settings"; demo.section = "storage"; demo.RenderPage(false);
            need(demo.diskUse != null && demo.diskUse.Sum(k => k.Freeable) > 0 && LogicalTexts(demo.stage).Contains(demo.T("diskUse")),"the demo's card");
        } finally { Motion.Still = still; StoreClean.TempForTests = null; EnginePidsProbe = null; StoreClean.Automatic = false; }
        Console.WriteLine("storeScreen: Disk space in every language, each kind and what can be freed, Clean asked first, the download and the old shaders removed,"
            + " the saves and the identity kept, the start's clean, nothing while an engine runs, each removal in launcher.log");
    }
}
}
