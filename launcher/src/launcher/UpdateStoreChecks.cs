using System;
using System.IO;
using System.Linq;
using System.Collections.Generic;
using System.Diagnostics;

namespace Kelvaroq {
internal static class UpdateStoreChecks {
    const string Before = "0.3.1-test.40", After = "0.3.1-test.41", Tag = "v" + After;

    static void Check(bool ok,string reason) {
        if (!ok) throw new InvalidOperationException("updateCopies: " + reason);
    }

    internal static UpdateRecord Plan(UpdateStore store,string root) {
        Directory.CreateDirectory(store.Install);
        string staged = Directory.CreateDirectory(Path.Combine(root,Tag,"staged")).FullName;
        File.WriteAllText(Path.Combine(staged,"sample.txt"),store.Install);
        return new UpdateRecord { tag = Tag, from = Before, install = store.Install, staged = staged,
            backup = Path.Combine(store.Install,".kelvaroq-backup-" + Before), state = "staged" };
    }

    static void Refused(UpdateStore store) {
        Check(store.Load() == null && store.Ready(Tag) == null,"foreign update offered");
        Check(Updater.Run(store,Tag,0,folder => { throw new Exception("foreign restart"); },TimeSpan.Zero) == "nothing",
            "foreign helper accepted");
        Updater.Confirm(store,After);
        Check(!Updater.RecoverIfInterrupted(store),"foreign recovery");
    }

    static void Scoped(string root,string first,string second) {
        var a = new UpdateStore(root,first);
        var b = new UpdateStore(root,second);
        var same = new UpdateStore(root,Path.Combine(first.ToUpperInvariant(),".") + "\\");
        Check(a.Root == same.Root && a.Root != b.Root && a.Helper != b.Helper,"wrong installation key");
        var one = Plan(a,a.Root);
        a.Publish(one);
        Check(same.Ready(Tag) != null && File.ReadAllText(UpdateStore.Owner(one)) == a.Install,"normalized owner lost");
        Refused(b);
        var two = Plan(b,b.Root);
        b.Publish(two);
        Check(a.Ready(Tag) != null && b.Ready(Tag) != null && a.Ready("v0.3.1-test.42") == null &&
            File.ReadAllText(Path.Combine(one.staged,"sample.txt")) == first,"same release overwritten");
        string journal = File.ReadAllText(a.Journal);
        File.Copy(b.Journal,a.Journal,true);
        Refused(a);
        File.WriteAllText(a.Journal,journal);
        File.Copy(UpdateStore.Owner(two),UpdateStore.Owner(one),true);
        Refused(a);
        foreach (string state in new[]{"applied","applying"}) {
            one.state = state;
            File.WriteAllText(a.Journal,Files.Json.Serialize(one));
            Refused(a);
        }
        one.state = "staged";
        File.WriteAllText(UpdateStore.Owner(one),first);
        one.staged = two.staged;
        File.WriteAllText(a.Journal,Files.Json.Serialize(one));
        Refused(a);
        one.staged = Path.Combine(a.Folder(Tag),"staged");
        one.install = second;
        File.WriteAllText(a.Journal,Files.Json.Serialize(one));
        Refused(a);
        one.install = first;
        one.backup = two.backup;
        File.WriteAllText(a.Journal,Files.Json.Serialize(one));
        Refused(a);
        File.WriteAllText(a.Journal,journal);
        var valid = a.Ready(Tag);
        Updater.Apply(valid,a);
        Check(!File.Exists(Path.Combine(first,UpdateStore.Marker)) && !File.Exists(Path.Combine(second,"sample.txt")),
            "stage marker shipped or wrong installation changed");
        Updater.Confirm(b,After);
        Check(a.Load().state == "applied" && !Updater.RecoverIfInterrupted(b),"foreign confirmation");
        Check(Updater.RecoverIfInterrupted(a) && !File.Exists(Path.Combine(first,"sample.txt")) &&
            b.Ready(Tag) != null,"local recovery affected second copy");
        var setup = Plan(b,b.Root);
        setup.backup = null;
        setup.staged = b.Folder(Tag);
        setup.installer = Path.Combine(setup.staged,"setup.exe");
        File.WriteAllText(setup.installer,"fixture");
        b.Publish(setup);
        Updater.Confirm(a,After);
        Check(b.Ready(Tag) != null && File.Exists(setup.installer),"other installer committed");
        Updater.Confirm(b,After);
        Check(b.Load().state == "done" && !File.Exists(setup.installer),"own installer not committed");
    }

    static void Legacy(string root,string first,string second) {
        var a = new UpdateStore(root,first);
        var b = new UpdateStore(root,second);
        var plan = Plan(a,root);
        string path = Path.Combine(root,"update.json");
        plan.install = first.ToUpperInvariant() + "\\";
        File.WriteAllText(path,Files.Json.Serialize(plan));
        Refused(b);
        Refused(a);
        string file = Path.Combine(first,"sample.txt");
        File.WriteAllText(file,"new");
        Directory.CreateDirectory(plan.backup);
        File.WriteAllText(Path.Combine(plan.backup,"sample.txt"),"old");
        plan.replaced.Add("sample.txt");
        plan.state = "applied";
        string pending = Files.Json.Serialize(plan);
        File.WriteAllText(path,pending);
        Refused(b);
        Check(File.ReadAllText(path) == pending && File.ReadAllText(file) == "new","shared journal changed by another copy");
        Updater.Confirm(a,After);
        Check(Files.Json.Deserialize<UpdateRecord>(File.ReadAllText(path)).state == "confirmed","legacy helper left waiting");
        File.WriteAllText(path,pending);
        Check(Updater.RecoverIfInterrupted(a) && File.ReadAllText(file) == "old","legacy local rollback");
    }

    internal static void Notices(string root) {
        string queue = Path.Combine(root,"updates");
        var a = new UpdateStore(queue,Path.Combine(root,"personal"));
        var b = new UpdateStore(queue,Path.Combine(root,"machine"));
        var start = new ProcessStartInfo();
        a.ConfigureNotice(start);
        string first = start.EnvironmentVariables["KELVAROQ_NOTICE_FILE"];
        b.ConfigureNotice(start);
        string second = start.EnvironmentVariables["KELVAROQ_NOTICE_FILE"];
        Check(first == a.NoticePath && second == b.NoticePath && first != second,"notice crossed copies");
        LeftNotice(a,After);
        LeftNotice(b,After);
        b.ClearNotice(After);
        a.ClearNotice(Before);
        Check(File.Exists(first) && !File.Exists(second),"foreign notice removed");
        const string option = "KELVAROQ_COPY_NOTICES";
        string previous = Environment.GetEnvironmentVariable(option);
        try {
            Environment.SetEnvironmentVariable(option,"0");
            b.ConfigureNotice(start);
            Check(start.EnvironmentVariables["KELVAROQ_NOTICES"] == "0","shared notice fallback");
        } finally { Environment.SetEnvironmentVariable(option,previous); }
        Console.WriteLine("updateSignals: separate files OK");
    }
    static void LeftNotice(UpdateStore store,string version) {
        Directory.CreateDirectory(store.Root);
        File.WriteAllText(store.NoticePath,Files.Json.Serialize(new Dictionary<string,object> {
            {"id","update-" + Path.GetFileName(store.Root) + "-" + version}, {"kind","update"}, {"version",version} }));
    }


    internal static void LegacyNotice(string root) {
        const string option = "KELVAROQ_LEGACY_NOTICE";
        string saved = Environment.GetEnvironmentVariable(option);
        try {
            foreach (bool all in new[]{false,true}) {
                string work = Path.Combine(root,all ? "machine" : "user");
                string queue = Path.Combine(work,"updates");
                string journal = Path.Combine(queue,"update.json"), notice = Path.Combine(work,"notice.json");
                var a = new UpdateStore(queue,Path.Combine(work,"A"));
                var b = new UpdateStore(queue,Path.Combine(work,"B"));
                var plan = Plan(a,queue);
                var text = new Dictionary<string,string>();
                foreach (string code in InterfaceLanguages.Bundled.Take(all ? InterfaceLanguages.Bundled.Length : 7))
                    text[code] = code + " " + After;
                string body = Files.Json.Serialize(new { id = "update-" + After, kind = "update", version = After, text = text });
                Action publish = () => {
                    Files.WriteAtomic(notice,body);
                    plan.state = "applied";
                    Files.WriteAtomic(journal,Files.Json.Serialize(plan));
                };
                publish();
                Updater.Confirm(b,After);
                Check(File.Exists(notice) && a.Pending().state == "applied","other copy consumed legacy notice");
                Environment.SetEnvironmentVariable(option,"0");
                Updater.Confirm(a,After);
                Check(File.Exists(notice),"disabled cleanup");
                Environment.SetEnvironmentVariable(option,null);
                publish();
                var record = a.Pending();
                record.state = "confirmed";
                Files.WriteAtomic(notice,body);
                a.Save(record);
                Check(File.Exists(notice),"republished notice removed");
                publish();
                record = a.Pending();
                record.state = "confirmed";
                Files.WriteAtomic(journal,Files.Json.Serialize(Plan(b,queue)));
                bool refused = false;
                try { a.Save(record); } catch (Problem e) { refused = e.Message == "updatePackage"; }
                Check(refused && File.Exists(notice) &&
                    Files.Json.Deserialize<UpdateRecord>(File.ReadAllText(journal)).install == b.Install,"foreign publication lost");
                publish();
                Updater.Confirm(a,After);
                Check(!File.Exists(notice),"confirmed notice still offered");
            }
        } finally { Environment.SetEnvironmentVariable(option,saved); }
        Console.WriteLine("legacyNotice: both confirmation paths OK");
    }

    internal static void Minimized(string root) {
        string queue = Path.Combine(root,"updates");
        var a = new UpdateStore(queue,Path.Combine(root,"personal"));
        var b = new UpdateStore(queue,Path.Combine(root,"machine"));
        string mark = Path.Combine(queue,"start-minimized");
        string journal = Path.Combine(queue,"update.json");
        var record = Plan(a,queue);
        var now = DateTime.UtcNow;
        File.WriteAllText(mark,now.Ticks.ToString());
        File.WriteAllText(journal,Files.Json.Serialize(record));
        Check(!a.TakeMinimized(After,now) && File.Exists(mark),"staged restart consumed");
        record.state = "applied";
        File.WriteAllText(journal,Files.Json.Serialize(record));
        Check(!b.TakeMinimized(After,now) && !a.TakeMinimized(Before,now) && File.Exists(mark),"foreign restart");
        const string option = "KELVAROQ_LEGACY_MINIMIZED";
        string previous = Environment.GetEnvironmentVariable(option);
        try {
            Environment.SetEnvironmentVariable(option,"0");
            Check(!a.TakeMinimized(After,now) && File.Exists(mark),"disabled restart");
        } finally { Environment.SetEnvironmentVariable(option,previous); }
        Check(a.TakeMinimized(After,now.AddMinutes(4)) && !File.Exists(mark),"shared restart lost");
        File.WriteAllText(mark,now.Ticks.ToString());
        Check(!a.TakeMinimized(After,now.AddMinutes(5)) && !File.Exists(mark),"expired restart");
        Directory.CreateDirectory(a.Root);
        File.WriteAllText(a.MinimizedPath,now.Ticks.ToString());
        Check(a.TakeMinimized(After,now) && !a.TakeMinimized(After,now),"local restart not consumed once");
        Console.WriteLine("updateMinimized: owner and expiry OK");
    }

    internal static void Run(string root) {
        foreach (bool all in new[]{false,true}) {
            string work = Path.Combine(root,all ? "from-machine" : "from-user");
            string first = Path.Combine(work,all ? "machine" : "personal");
            string second = Path.Combine(work,all ? "personal" : "machine");
            Scoped(Path.Combine(work,"new"),first,second);
            Legacy(Path.Combine(work,"old"),first,second);
        }
        const string option = "KELVAROQ_UPDATE_ISOLATION";
        string previous = Environment.GetEnvironmentVariable(option);
        try {
            var store = new UpdateStore(Path.Combine(root,"disabled"),Path.Combine(root,"single"));
            store.Publish(Plan(store,store.Root));
            Environment.SetEnvironmentVariable(option,"0");
            Refused(store);
            bool blocked = false;
            try { store.Begin(Tag); } catch (Problem e) { blocked = e.Message == "updatesUnavailable"; }
            Check(blocked,"disabled preparation accepted");
        } finally { Environment.SetEnvironmentVariable(option,previous); }
        Console.WriteLine("updateCopies: both scopes and legacy helper OK");
    }
}
}
