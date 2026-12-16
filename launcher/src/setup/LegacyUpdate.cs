using System;
using System.IO;
using System.Web.Script.Serialization;

namespace Kelvaroq {
internal sealed class LegacyUpdate {
    readonly SharedUpdateFile snapshot, notice;
    readonly SetupTarget target;

    sealed class Plan {
        public int format { get; set; }
        public string tag { get; set; }
        public string state { get; set; }
        public string install { get; set; }
        public int helper { get; set; }
    }

    LegacyUpdate(SetupTarget target,SharedUpdateFile snapshot,string tag) {
        this.target = target;
        this.snapshot = snapshot;
        notice = snapshot.Notice(tag,false);
    }

    internal bool Unchanged(LegacyUpdate other) {
        return other != null && snapshot.Same(other.snapshot);
    }

    internal static LegacyUpdate Inspect(SetupTarget target) {
        if (!Path.IsPathRooted(SetupPlaces.Local)) throw new SetupProblem("failInUse");
        string path = Path.Combine(SetupPlaces.Local,"Kelvaroq","updates","update.json");
        try {
            var snapshot = SharedUpdateFile.Read(path);
            var json = new JavaScriptSerializer { MaxJsonLength = 8 * 1024 * 1024 };
            var plan = json.Deserialize<Plan>(snapshot.Text);
            if (plan == null || plan.format != 1 || String.IsNullOrEmpty(plan.install))
                throw new SetupProblem("failInUse");
            if (!SetupTarget.Same(target.Folder,plan.install)) return null;
            if (plan.state == "done" || plan.state == "confirmed" || plan.state == "rolledback") return null;
            if (plan.state != "staged" || String.IsNullOrEmpty(plan.tag)) throw new SetupProblem("failInUse");
            if (plan.helper != 0 || Environment.GetEnvironmentVariable("KELVAROQ_SETUP_LEGACY") == "0")
                throw new SetupProblem("failInUse");
            return new LegacyUpdate(target,snapshot,plan.tag);
        } catch (FileNotFoundException) { return null; }
        catch (DirectoryNotFoundException) { return null; }
        catch (Exception e) {
            if (!(e is IOException || e is UnauthorizedAccessException || e is ArgumentException ||
                e is InvalidOperationException || e is FormatException || e is OverflowException)) throw;
            throw new SetupProblem("failInUse");
        }
    }

    internal void Retire(Installed installed,string version) {
        target.Verify(installed);
        if (String.IsNullOrEmpty(version) || installed.Version != version) throw new SetupProblem("failTarget");
        try { snapshot.Retire(notice); }
        catch (Exception e) {
            if (!(e is IOException || e is UnauthorizedAccessException || e is System.Security.SecurityException)) throw;
            throw new SetupProblem("failInUse");
        }
    }
}
}
