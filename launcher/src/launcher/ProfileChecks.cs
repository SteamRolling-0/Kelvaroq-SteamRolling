// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text;
using System.Threading;

namespace Kelvaroq {
internal static class ProfileChecks {
    const string TitleId = "4F1A22C0", Config = "00000000-0000-0000-0000-00004f1a22c0", Game1 = "1111111111111111", Game2 = "2222222222222222";
    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException("profiles: " + what); }
    static string Refused(Action action) {
        try { action(); } catch (Problem p) { return p.Message; }
        return null;
    }
    static readonly Func<bool> Free = () => false, Held = () => true;
    static readonly DateTime Now = new DateTime(2026,12,10,12,0,0,DateTimeKind.Utc);
    static string Provider(string data) { return Path.Combine(data,TitleId,"saves",SaveFiles.User,Config); }
    static List<string> Names(string data) { return SaveFiles.List(data).Where(s => !s.Damaged).Select(s => s.Name).OrderBy(n => n,StringComparer.Ordinal).ToList(); }
    static bool Same(List<string> names,params string[] expected) { return names.SequenceEqual(expected.OrderBy(n => n,StringComparer.Ordinal)); }
    static string Digest(string folder) {
        if (!Directory.Exists(folder)) return "";
        return String.Join("\n",Files.Tree(folder).Where(File.Exists).OrderBy(f => f,StringComparer.OrdinalIgnoreCase)
            .Select(f => { using (var s = File.OpenRead(f)) return f.Substring(folder.Length) + " " + Files.Hash(s); }));
    }
    static List<string> InSnapshot(string root,string archive) {
        string stage = Path.Combine(root,"inspect-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(stage);
        Archives.Inspect(archive,stage);
        return Names(stage);
    }
    static string GameFile(string home,string key) { return GraphicsSettings.PathIn(Path.Combine(home,"games",key)); }
    static void SetUpscaler(string home,string key,string upscaler) {
        string dir = Path.Combine(home,"games",key);
        Directory.CreateDirectory(dir);
        var g = GraphicsSettings.Load(dir); g.Upscaler = upscaler; g.Save(dir,"launcher");
    }
    static string Upscaler(string home,string key) { return GraphicsSettings.LoadFile(GameFile(home,key)).Upscaler; }

    internal static void Run(string suite,string root,string home,Preferences p) {
        Need(Files.Within(Files.Full(p.data),Files.Full(root)) && Files.Within(Files.Full(home),Files.Full(root)),"the test's own folders");
        p.recent = 50;
        switch (suite) {
            case "playerProfiles": Profiles(root,home,p); break;
            case "startPoints": Points(root,home,p); break;
            default: throw new ArgumentException(suite);
        }
    }

    static void Profiles(string root,string home,Preferences p) {
        string history = Path.Combine(home,"snapshots");
        Need(PlayerProfiles.InUse(p) == null && p.ActiveData == p.data && PlayerProfiles.HistoryOf(p,home) == history,"the default profile: the data folder and home\\snapshots");
        SaveChecks.Save(Provider(p.data),"SARC0000","Harbor",1,4096,1);
        SetUpscaler(home,Game1,"dlss"); SetUpscaler(home,Game2,"dlss");
        p.Write(home);
        string mine = Digest(p.data);

        var b = PlayerProfiles.Create(p,home,"  Second run ",PlayerProfiles.Player,null,null,Now);
        Need(b.name == "Second run" && Files.Within(b.folder,PlayerProfiles.Root(p)) && Directory.Exists(PlayerProfiles.DataIn(b)) && p.profile == null,"made, not in use");
        Need(Refused(() => PlayerProfiles.Create(p,home,"second RUN",PlayerProfiles.Player,null,null,Now)) == "profileNameTaken" &&
            Refused(() => PlayerProfiles.Create(p,home,"  ",PlayerProfiles.Player,null,null,Now)) == "profileNameEmpty","a name taken or empty: refused");
        Need(Preferences.Load(home).profiles.Single().id == b.id,"kept in the settings");

        int copies = Archives.History(history).Count;
        Need(Refused(() => PlayerProfiles.Switch(p,home,b.id,"abc",Held,Now)) == "savesHeld" && p.profile == null && Archives.History(history).Count == copies &&
            Preferences.Load(home).profile == null,"held: nothing done");

        PlayerProfiles.Switch(p,home,b.id,"abc",Free,Now);
        var copy = Archives.History(history).First();
        Need(copy.Info.reason == "beforeSwitch" && InSnapshot(root,copy.Path).Contains("SARC0000"),"a copy of the leaving profile's saves first");
        Need(p.ActiveData == PlayerProfiles.DataIn(b) && PlayerProfiles.HistoryOf(p,home) == PlayerProfiles.HistoryIn(b) && Names(p.ActiveData).Count == 0,"B in use, its own data folder");
        Need(Digest(p.data) == mine,"A's data folder untouched");
        Need(Upscaler(home,Game1) == "dlss","no settings of B's yet: the games keep theirs");
        SaveChecks.Save(Provider(p.ActiveData),"SARC0001","Ferry",1,4096,2);
        SetUpscaler(home,Game1,"fsr");

        var again = Preferences.Load(home);
        Need(again.ActiveData == PlayerProfiles.DataIn(b) && Same(Names(again.ActiveData),"SARC0001"),"after a restart: B and its saves only");
        PlayerProfiles.Switch(again,home,PlayerProfiles.DefaultId,"abc",Free,Now);
        var bCopy = Archives.History(PlayerProfiles.HistoryIn(b)).First();
        Need(bCopy.Info.reason == "beforeSwitch" && Same(InSnapshot(root,bCopy.Path),"SARC0001"),"B's copy in B's own history");
        Need(again.ActiveData == again.data && Same(Names(again.ActiveData),"SARC0000") && Digest(again.data) == mine,"A again, its saves as they were");
        Need(Upscaler(home,Game1) == "dlss" && Upscaler(home,Game2) == "dlss","A's graphics settings back");

        var third = Preferences.Load(home);
        Need(third.ActiveData == third.data,"after a restart: A");
        PlayerProfiles.Switch(third,home,b.id,"abc",Free,Now);
        Need(Same(Names(third.ActiveData),"SARC0001") && Upscaler(home,Game1) == "fsr","B again: its saves and its settings");
        PlayerProfiles.Switch(third,home,PlayerProfiles.DefaultId,"abc",Free,Now);
        Need(Upscaler(home,Game1) == "dlss","and A again");

        string before1 = File.ReadAllText(GameFile(home,Game1));
        string refused;
        using (new FileStream(GameFile(home,Game2),FileMode.Open,FileAccess.Read,FileShare.Read))
            refused = Refused(() => PlayerProfiles.Switch(third,home,b.id,"abc",Free,Now));
        Need(refused == "graphicsUnwritable" && third.profile == null && Preferences.Load(home).profile == null && File.ReadAllText(GameFile(home,Game1)) == before1,
            "a game's file held: refused, the other game's file put back, A still in use (" + refused + ")");

        PlayerProfiles.Rename(third,home,b.id,"Test run");
        Need(Preferences.Load(home).profiles.Single().name == "Test run" && Refused(() => PlayerProfiles.Rename(third,home,b.id," ")) == "profileNameEmpty","renamed");
        PlayerProfiles.Switch(third,home,b.id,"abc",Free,Now);
        Need(Refused(() => PlayerProfiles.Remove(third,home,b.id,"abc",Free)) == "profileBusy","the profile in use is not deleted");
        PlayerProfiles.Switch(third,home,PlayerProfiles.DefaultId,"abc",Free,Now);
        Need(Refused(() => PlayerProfiles.Remove(third,home,b.id,"abc",Held)) == "savesHeld" && Directory.Exists(b.folder),"held: not deleted");
        string kept = PlayerProfiles.Remove(third,home,b.id,"abc",Free);
        Need(kept != null && Files.Within(kept,PlayerProfiles.Removed(third)) && Same(InSnapshot(root,kept),"SARC0001"),"a copy of its saves kept");
        Need(!Directory.Exists(b.folder) && !Directory.Exists(ProfileGraphics.Folder(home,b.id)) && Preferences.Load(home).profiles.Count == 0 && Digest(third.data) == mine,
            "deleted: its folder and settings, A untouched");

        var bad = Preferences.Load(home);
        string profiles = PlayerProfiles.Root(bad);
        bad.profiles.Add(new PlayerProfile { id = "aaaaaaaaaaaa", name = "Inside", kind = PlayerProfiles.Player, folder = Path.Combine(bad.data,"inside"), created = 1 });
        bad.profiles.Add(new PlayerProfile { id = "bbbbbbbbbbbb", name = "System", kind = PlayerProfiles.Player,
            folder = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Windows),"Temp","kelvaroq"), created = 1 });
        bad.profiles.Add(new PlayerProfile { id = "cccccccccccc", name = "Kind", kind = "other", folder = Path.Combine(profiles,"cccccccccccc"), created = 1 });
        bad.profiles.Add(new PlayerProfile { id = "dddddddddddd", name = "Fine", kind = PlayerProfiles.Player, folder = Path.Combine(profiles,"dddddddddddd"), created = 1 });
        bad.profiles.Add(new PlayerProfile { id = "dddddddddddd", name = "Twice", kind = PlayerProfiles.Player, folder = Path.Combine(profiles,"twice"), created = 1 });
        bad.profile = "aaaaaaaaaaaa";
        File.WriteAllText(Path.Combine(home,"settings"),Files.Json.Serialize(bad));
        var clean = Preferences.Load(home);
        Need(clean.profiles.Select(x => x.name).SequenceEqual(new[]{"Fine"}) && clean.profile == null && clean.ActiveData == clean.data,"a tampered profile dropped, the default one used");

        clean.profile = "dddddddddddd";
        string storage = Environment.GetEnvironmentVariable("KELVAROQ_LAUNCHER_STORAGE");
        try {
            Environment.SetEnvironmentVariable("KELVAROQ_LAUNCHER_STORAGE","0");
            Need(PlayerProfiles.InUse(clean) == null && PlayerProfiles.HistoryOf(clean,home) == history && clean.ActiveData == new Preferences().data,"no profile without the launcher's folders");
        } finally { Environment.SetEnvironmentVariable("KELVAROQ_LAUNCHER_STORAGE",storage); }
        Console.WriteLine("playerProfiles: default profile as before; switch held refused; copies before each switch; A, B, A across restarts with their own saves "
            + "and graphics settings; a held game file put back; rename, delete with a copy kept; tampered profiles dropped");
    }

    static void Points(string root,string home,Preferences p) {
        SaveChecks.Save(Provider(p.data),"SARC0000","Harbor",1,4096,1);
        SaveChecks.Save(Provider(p.data),"SettingsProfileSettings","Settings",1,1024,3);
        Directory.CreateDirectory(Path.Combine(p.data,TitleId,"storage","settings"));
        File.WriteAllText(Path.Combine(p.data,TitleId,"storage","settings","settings.xml"),"<mine/>");
        p.Write(home);
        string mine = Digest(p.data);

        string empty = Path.Combine(root,"empty-data");
        Directory.CreateDirectory(empty);
        Need(Refused(() => StartPoints.SaveOwn(home,empty,"abc","x",null,Now)) == "startNoSaves" && Refused(() => StartPoints.SaveOwn(home,p.data,"abc"," ",null,Now)) == "startNameEmpty",
            "nothing to start from, or no name: refused");
        var own = StartPoints.SaveOwn(home,p.data,"abc"," Harbor ","Night,\nbefore the ferry",Now);
        var listed = StartPoints.Mine(home).Single();
        Need(listed.Id == own.Id && listed.Name == "Harbor" && listed.Situation.StartsWith("Night,") && !listed.Situation.Contains("\n") && listed.Title == TitleId,"kept with its name and situation");
        string inspect = Path.Combine(root,"own-inspect");
        Directory.CreateDirectory(inspect);
        Archives.Inspect(own.Archive,inspect);
        Need(Files.Tree(inspect).Where(File.Exists).All(f => f.Substring(inspect.Length + 1).StartsWith(TitleId + "\\saves\\",StringComparison.OrdinalIgnoreCase)) &&
            Same(Names(inspect),"SARC0000","SettingsProfileSettings"),"its archive: the saves and nothing else");

        var x = StartPoints.Open(own,false,p,home,"abc",Free,Now,null);
        Need(x.kind == PlayerProfiles.Start && x.point == own.Id && x.name == "Harbor" && p.profile == x.id && p.ActiveData == PlayerProfiles.DataIn(x),"opened in a profile of its own");
        Need(Same(Names(p.ActiveData),"SARC0000","SettingsProfileSettings") && File.ReadAllText(Path.Combine(p.ActiveData,TitleId,"storage","settings","settings.xml")) == "<mine/>",
            "its saves, and the title's settings from the player's");
        Need(Digest(p.data) == mine && Archives.History(Path.Combine(home,"snapshots")).First().Info.reason == "beforeSwitch","the player's progress untouched, a copy of it first");

        SaveChecks.Save(Provider(p.ActiveData),"SARC0005","Later",1,4096,5);
        Need(StartPoints.Open(own,false,p,home,"abc",Free,Now,null).id == x.id && Names(p.ActiveData).Contains("SARC0005"),"opened again: where it was left");
        Need(Refused(() => StartPoints.Open(own,true,p,home,"abc",Held,Now,null)) == "savesHeld" && Names(p.ActiveData).Contains("SARC0005"),"held: nothing");
        StartPoints.Open(own,true,p,home,"abc",Free,Now,null);
        var played = Archives.History(PlayerProfiles.HistoryIn(x)).First();
        Need(!Names(p.ActiveData).Contains("SARC0005") && Names(p.ActiveData).Contains("SARC0000") && played.Info.reason == "beforeStart" &&
            InSnapshot(root,played.Path).Contains("SARC0005"),"started again: the played saves kept in its history first");
        Need(Digest(p.data) == mine,"the player's progress still untouched");

        var player = PlayerProfiles.Create(p,home,"Weekend",PlayerProfiles.Player,null,null,Now);
        Need(Refused(() => StartPoints.Fill(own,own.Archive,player,p,null,"abc",Free)) == "unsafePath" && Names(PlayerProfiles.DataIn(player)).Count == 0,
            "never into a player's profile");

        string bundled = Path.Combine(root,"bundled");
        SaveChecks.Save(Path.Combine(bundled,TitleId,"saves",SaveFiles.User,Config),"SARC0100","Bench",1,4096,7);
        File.WriteAllText(Path.Combine(bundled,Benchmark.OfficialMark),"{}");
        var bench = StartPoints.List(home,bundled,null,"en").First();
        Need(bench.Origin == StartPoints.OriginBenchmark && bench.Folder == bundled && bench.Title == TitleId,"the benchmark's save offered first");
        bench.Name = "Open world";
        var bx = StartPoints.Open(bench,false,p,home,"abc",Free,Now,null);
        Need(Same(Names(p.ActiveData),"SARC0100","SettingsProfileSettings") && Benchmark.Settled(Path.Combine(p.ActiveData,TitleId)) && bx.point == "benchmark",
            "the benchmark's save opened in its own profile, past the first screens");

        Team(root,home,p,mine);
        Console.WriteLine("startPoints: own point kept as saves only; opened in its own profile, the player's data untouched; again and started again "
            + "with the played saves kept; never into a player's profile; the benchmark's save; the team's signed catalog, its archive fetched and checked");
    }

    static void Team(string root,string home,Preferences p,string mine) {
        var key = new ChangelogChecks.ThrowawayKey();
        string good = Path.Combine(root,"team-good"), extra = Path.Combine(root,"team-extra"), made = Path.Combine(root,"team-made");
        SaveChecks.Save(Provider(good),"SARC0200","Docks",1,4096,9);
        SaveChecks.Save(Provider(extra),"SARC0201","Docks",1,4096,10);
        Directory.CreateDirectory(Path.Combine(extra,TitleId,"storage","settings"));
        File.WriteAllText(Path.Combine(extra,TitleId,"storage","settings","settings.xml"),"<theirs/>");
        byte[] goodZip = File.ReadAllBytes(Archives.Write(good,made,"abc","startPoint","Harbor at night")), extraZip = File.ReadAllBytes(Archives.Write(extra,made,"abc","startPoint","Extra"));
        Func<byte[],string> sha = bytes => { using (var s = new MemoryStream(bytes)) return Files.Hash(s); };
        Func<string,byte[],string,Dictionary<string,object>> entry = (id,zip,path) => new Dictionary<string,object> {
            {"id",id}, {"title",TitleId}, {"added","2026-12-10"},
            {"name",new Dictionary<string,object> { {"en","Harbor at night"}, {"fr","Le port la nuit"} }}, {"situation",new Dictionary<string,object> { {"en","Docks, 22:00"} }},
            {"archive",new Dictionary<string,object> { {"path",path ?? "start-points/" + sha(zip) + ".zip"}, {"size",zip.Length}, {"sha256",sha(zip)} }} };
        Func<string,byte[]> payload = channel => Encoding.UTF8.GetBytes(Files.Json.Serialize(new Dictionary<string,object> {
            {"format",StartPointChannel.Format}, {"version",1}, {"product","kelvaroq"}, {"channel",channel}, {"generated","2026-12-10T12:00:00Z"},
            {"points",new object[]{ entry("harbor-night",goodZip,null), entry("outside",goodZip,"../outside.zip"), entry("with-storage",extraZip,null) }} }));
        byte[] signedPayload = payload("testers");
        string catalogText = ChangelogChecks.Envelope(signedPayload,"start-test",key.Sign(signedPayload));
        string keyBefore = Environment.GetEnvironmentVariable("KELVAROQ_UPDATE_TEST_KEY"), nameBefore = Changelog.ChannelForTests;
        bool testKeysBefore = UpdateKeys.TestKeysForTests;
        try {
            UpdateKeys.TestKeysForTests = true;
            Changelog.ChannelForTests = "testers";
            Environment.SetEnvironmentVariable("KELVAROQ_UPDATE_TEST_KEY","start-test:" + Convert.ToBase64String(key.Public));

            File.WriteAllText(Path.Combine(home,StartPointChannel.CacheName),catalogText);
            var catalog = StartPointChannel.Cached(home,false);
            Need(catalog != null && catalog.Points.Select(e => e.Id).SequenceEqual(new[]{"harbor-night","with-storage"}) && catalog.SetAside.Count == 1,"the catalog read, one entry set aside");
            Need(StartPointChannel.Cached(home,false) != null && StartPointChannel.Cached(home,false).Points.Count == 2,"kept for offline");
            foreach (var kept in catalog.Points) {
                string at = StartPointChannel.Kept(home,kept);
                Directory.CreateDirectory(Path.GetDirectoryName(at));
                File.WriteAllBytes(at,kept.Sha256 == sha(goodZip) ? goodZip : extraZip);
            }
            byte[] other = payload("stable");
            Need(StartPointChannel.Open(ChangelogChecks.Envelope(other,"start-test",key.Sign(signedPayload)),"testers") == null,"a payload not the one signed: refused");
            Need(StartPointChannel.Open(ChangelogChecks.Envelope(other,"start-test",key.Sign(other)),"testers") == null,"another channel's: refused");
            Need(StartPointChannel.Open(ChangelogChecks.Envelope(signedPayload,"unknown",key.Sign(signedPayload)),"testers") == null,"an untrusted key: refused");
            var points = StartPoints.List(home,null,catalog,"fr");
            var harbor = points.Single(x => x.Id == "team-harbor-night");
            Need(harbor.Name == "Le port la nuit" && harbor.Situation == "Docks, 22:00" && harbor.Origin == StartPoints.OriginTeam,"the player's language, else English");
            var harborRu = StartPoints.List(home,null,catalog,"ru").Single(x => x.Id == "team-harbor-night");
            Need(harborRu.Name == "Harbor at night" && harborRu.Situation == "Docks, 22:00","a language the catalog lacks: English");
            Need(StartPointChannel.Localized(new Dictionary<string,string> { {"ru","Доки"}, {"de","Hafen"} },"fr") == "Hafen"
                && StartPointChannel.Localized(new Dictionary<string,string> { {"pt-BR","Docas"}, {"en","Docks"} },"pt-BR") == "Docas"
                && StartPointChannel.Localized(new Dictionary<string,string>(),"fr") == null && StartPointChannel.Localized(null,"fr") == null,"the fallbacks");
            Need(Locale.Codes.All(c => Shell.DemoHarborSituation.ContainsKey(c) && Shell.DemoHarborSituation[c].Length > 0),"the demonstration's situation in 7 languages");

            var wrong = new StartPointChannel.Entry { Id = "x", Title = TitleId, Path = harbor.Remote.Path, Size = harbor.Remote.Size, Sha256 = new string('0',64) };
            Need(Refused(() => StartPointChannel.Fetch(home,wrong)) == "startDownload" && !File.Exists(StartPointChannel.Kept(home,wrong)),"an archive that is not the catalog's: refused");

            var tx = StartPoints.Open(harbor,false,p,home,"abc",Free,Now,x => StartPointChannel.Fetch(home,x.Remote));
            Need(Same(Names(p.ActiveData),"SARC0200","SettingsProfileSettings") && tx.point == "team-harbor-night" && StartPointChannel.Matches(StartPointChannel.Kept(home,harbor.Remote),harbor.Remote),
                "a team's point fetched, checked and opened in its own profile");

            var storage = points.Single(x => x.Id == "team-with-storage");
            string inUse = p.profile;
            Need(Refused(() => StartPoints.Open(storage,false,p,home,"abc",Free,Now,x => StartPointChannel.Fetch(home,x.Remote))) == "startNotSaves" &&
                StartPoints.ProfileFor(p,storage.Id) == null && StartPoints.ProfileFor(Preferences.Load(home),storage.Id) == null && p.profile == inUse,
                "an archive with more than saves: refused, its profile removed");
            Need(Digest(p.data) == mine,"the player's progress untouched throughout");
        } finally {
            Environment.SetEnvironmentVariable("KELVAROQ_UPDATE_TEST_KEY",keyBefore);
            UpdateKeys.TestKeysForTests = testKeysBefore; Changelog.ChannelForTests = nameBefore;
        }
    }
}
}
