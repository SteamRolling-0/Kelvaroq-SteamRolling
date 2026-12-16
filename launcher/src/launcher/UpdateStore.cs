using System;
using System.IO;
using System.Linq;
using System.Text;

namespace Kelvaroq {
internal sealed partial class UpdateStore {
    internal readonly string Install, Root;
    readonly string common;
    internal static UpdateStore Current { get { return new UpdateStore(Updater.Root,Product.Base); } }

    internal static bool Enabled { get { return Product.Enabled("KELVAROQ_UPDATE_ISOLATION"); } }

    internal UpdateStore(string root,string install) {
        common = Normalize(root);
        Install = Normalize(install);
        using (var bytes = new MemoryStream(Encoding.UTF8.GetBytes(Install.ToUpperInvariant())))
            Root = Path.Combine(common,Files.Hash(bytes).Substring(0,24));
    }

    static string Normalize(string path) {
        if (String.IsNullOrWhiteSpace(path) || !Path.IsPathRooted(path) || Path.GetPathRoot(path).Length < 3)
            throw new ArgumentException("Expected an absolute installation directory");
        string result = Path.GetFullPath(path);
        if (result == Path.GetPathRoot(result)) throw new ArgumentException("Unexpected root directory");
        return result.TrimEnd('\\');
    }

    static bool Same(string left,string right) {
        return Files.Names.Equals(Normalize(left),Normalize(right));
    }

    internal string Helper { get { return Path.Combine(Root,"helper"); } }
    internal string Journal { get { return Path.Combine(Root,"update.json"); } }
    string SharedJournal { get { return Path.Combine(common,"update.json"); } }
    internal string Folder(string tag) {
        if (Release.Number(tag) == null) throw new Problem("updatePackage");
        return Path.Combine(Root,tag);
    }
    internal const string Marker = ".kelvaroq-installation";
    internal static string Owner(UpdateRecord record) { return Path.Combine(record.staged,Marker); }

    internal void Begin(string tag) {
        if (!Enabled) throw new Problem("updatesUnavailable");
        foreach (string folder in new[]{ Folder(tag), Path.Combine(Folder(tag),"staged") }) {
            string path = Path.Combine(folder,Marker);
            Files.NoLinks(path);
            if (File.Exists(path)) File.Delete(path);
        }
    }

    internal void Publish(UpdateRecord record) {
        if (!Enabled || !Matches(record,Root)) throw new Problem("updatePackage");
        File.WriteAllText(Owner(record),Install,new UTF8Encoding(false));
        Save(record);
    }

    bool Matches(UpdateRecord r,string root) {
        if (r == null || r.format != 1 || Release.Number(r.tag) == null || Release.Number("v" + r.from) == null ||
            !Same(r.install,Install) || r.replaced == null || r.removed == null || r.added == null) return false;
        string folder = Path.Combine(root,r.tag);
        if (r.installer != null)
            return r.state != "applied" && r.state != "applying" && r.backup == null && Same(r.staged,folder) && Same(Path.GetDirectoryName(r.installer),folder) &&
                r.installer.EndsWith(".exe",StringComparison.OrdinalIgnoreCase);
        Files.NoLinks(Path.Combine(Install,".kelvaroq-backup-" + r.from));
        return Same(r.staged,Path.Combine(folder,"staged")) &&
            Same(r.backup,Path.Combine(Install,".kelvaroq-backup-" + r.from)) &&
            r.replaced.Concat(r.added).Concat(r.removed).All(name =>
                name != null && UpdateManifest.SafePath(name.Replace('\\','/')));
    }

    UpdateRecord Read(bool legacy,bool hintOnly = false) {
        try {
            string path = legacy ? SharedJournal : Journal;
            if (!File.Exists(path)) return null;
            Files.NoLinks(path);
            var snapshot = legacy ? SharedUpdateFile.Read(path) : null;
            var r = Files.Json.Deserialize<UpdateRecord>(legacy ? snapshot.Text : File.ReadAllText(path,Encoding.UTF8));
            if (!Matches(r,legacy ? common : Root)) return null;
            r.install = Install;
            if (!legacy && r.state != "done" && !Owns(r)) return null;
            if (r.state == "staged" && !hintOnly) {
                if (legacy || !Enabled || !Directory.Exists(r.staged) ||
                    (r.installer != null && !File.Exists(r.installer))) return null;
            }
            r.Legacy = legacy;
            r.SharedPlan = snapshot;
            if (legacy && r.state == "applied") r.SharedNotice = snapshot.Notice(r.tag,true);
            return r;
        } catch (Exception e) {
            if (e is ArgumentException || e is InvalidOperationException || e is NotSupportedException || Diagnostics.Unavailable(e)) return null;
            throw;
        }
    }

    bool Owns(UpdateRecord r) {
        Files.NoLinks(Owner(r));
        Files.NoLinks(r.installer ?? r.staged);
        return Same(File.ReadAllText(Owner(r),Encoding.UTF8),Install);
    }

    internal UpdateRecord Load() { return Read(false); }

    internal UpdateRecord Pending() {
        var r = Load();
        if (r != null && (r.state == "applying" || r.state == "applied")) return r;
        var shared = Read(true);
        return shared != null && (shared.state == "applying" || shared.state == "applied") ? shared : r;
    }

    internal static bool Resume { get { return Product.Enabled("KELVAROQ_UPDATE_RESUME"); } }

    internal UpdateRecord Ready(string tag) {
        var r = Load();
        return r != null && r.state == "staged" && r.tag == tag ? r : null;
    }

    internal void Require(UpdateRecord r) {
        if (!Matches(r,r.Legacy ? common : Root)) throw new Problem("updatePackage");
        if (!r.Legacy && r.state != "done" && !Owns(r)) throw new Problem("updatePackage");
        if (r.Legacy) {
            var current = Read(true);
            if (current == null || r.SharedPlan == null || !r.SharedPlan.Same(current.SharedPlan) ||
                current.tag != r.tag || current.from != r.from ||
                (current.state != "applied" && current.state != "applying")) throw new Problem("updatePackage");
        }
    }

    internal void Save(UpdateRecord r) {
        Require(r);
        string path = r.Legacy ? SharedJournal : Journal;
        Directory.CreateDirectory(Path.GetDirectoryName(path));
        string temp = path + ".new";
        using (var s = new FileStream(temp,FileMode.Create,FileAccess.Write,FileShare.None)) {
            var bytes = new UTF8Encoding(false).GetBytes(Files.Json.Serialize(r));
            s.Write(bytes,0,bytes.Length);
            s.Flush(true);
        }
        Files.Publish(temp,path);
        if (r.Legacy && r.state == "confirmed" && r.SharedNotice != null) r.SharedNotice.RetireNotice();
    }
}
}
