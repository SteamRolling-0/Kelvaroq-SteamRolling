using System;
using System.Collections.Generic;
using System.IO;
using System.Diagnostics;
using System.Reflection;
using System.Linq;

namespace Kelvaroq {
internal sealed class SetupTarget {
    internal Installed Existing;
    internal bool AllUsers;
    internal string Folder;

    static string DirectoryName(string value) {
        if (String.IsNullOrWhiteSpace(value) || !Path.IsPathRooted(value) ||
            Path.GetPathRoot(value).Length < 3) throw new SetupProblem("failTarget");
        string path = Path.GetFullPath(value);
        if (path == Path.GetPathRoot(path)) throw new SetupProblem("failTarget");
        return path.TrimEnd('\\');
    }

    internal static bool Same(string left,string right) {
        return String.Equals(DirectoryName(left),DirectoryName(right),StringComparison.OrdinalIgnoreCase);
    }

    static bool Overlap(string left,string right) {
        left = DirectoryName(left) + "\\";
        right = DirectoryName(right) + "\\";
        return left.StartsWith(right,StringComparison.OrdinalIgnoreCase) ||
            right.StartsWith(left,StringComparison.OrdinalIgnoreCase);
    }

    internal static SetupTarget Resolve(List<string> words,Installed user,Installed machine,Func<bool?> choose) {
        bool shared = words.Contains("/allusers",StringComparer.OrdinalIgnoreCase);
        bool personal = words.Contains("/currentuser",StringComparer.OrdinalIgnoreCase);
        var paths = words.Where(w => w.StartsWith("/dir=",StringComparison.OrdinalIgnoreCase)).ToArray();
        if ((shared && personal) || paths.Length > 1 || (user != null && machine != null && Overlap(user.Location,machine.Location)))
            throw new SetupProblem("failTarget");
        string path = paths.Length == 0 ? null : DirectoryName(paths[0].Substring(5).Trim('"'));
        bool? scope = shared ? true : personal ? false : (bool?)null;
        if (path != null && !scope.HasValue) {
            if (user != null && Same(path,user.Location)) scope = false;
            else if (machine != null && Same(path,machine.Location)) scope = true;
        }
        if (Environment.GetEnvironmentVariable("KELVAROQ_SETUP_TARGET") == "0" &&
            ((user != null && machine != null) || (scope == true && user != null) || (scope == false && machine != null)))
            throw new SetupProblem("failTarget");
        if (!scope.HasValue && user != null && machine != null) {
            if (choose == null || path != null)
                throw new SetupProblem("failTarget");
            scope = choose();
            if (!scope.HasValue) return null;
        }
        bool all = scope ?? (machine != null && path == null);
        var existing = all ? machine : user;
        var other = all ? user : machine;
        string folder = path ?? (existing == null ? SetupPlaces.DefaultFolder(all) : existing.Location);
        if ((existing != null && !Same(folder,existing.Location)) || (other != null && Overlap(folder,other.Location)))
            throw new SetupProblem("failTarget");
        return new SetupTarget { AllUsers = all, Folder = folder, Existing = existing };
    }

    internal static SetupTarget Select(bool all,string folder,Installed user,Installed machine) {
        var flags = new List<string> { all ? "/ALLUSERS" : "/CURRENTUSER" };
        if (folder != null) flags.Add("/DIR=" + folder);
        return Resolve(flags,user,machine,null);
    }

    internal bool SameOperation(SetupTarget other) {
        return (Existing == null) == (other.Existing == null) &&
            (Existing == null || Existing.Version == other.Existing.Version);
    }

    internal void CheckSelection(SetupTarget actual) {
        if (actual.AllUsers != AllUsers || !Same(Folder,actual.Folder) || !SameOperation(actual))
            throw new SetupProblem("failTarget");
    }

    internal void ClosePrograms() {
        Installed.PrepareUpgrade(Folder,Installed.Close);
    }

    internal string DirectoryArgument { get { return "/DIR=" + BackendRun.Quote(Folder); } }

#if KELVAROQ_PC_BIND
    internal ProcessStartInfo Elevation(bool elevated,string options) {
        return SetupScope.Elevation(AllUsers,elevated,options + " " + Expected);
    }
#endif

    internal ProcessStartInfo ShortcutWorker(bool desktop,bool startMenu) {
        if (!AllUsers) return null;
        string which = String.Join(",",new[]{ desktop ? "desktop" : null, startMenu ? "startmenu" : null }.Where(w => w != null));
        return new ProcessStartInfo(Assembly.GetExecutingAssembly().Location,"/shortcuts=" + which + " /allusers") {
            UseShellExecute = true, Verb = "runas"
        };
    }

    internal void Recheck() {
        CheckSelection(Select(AllUsers,Folder,Installed.Find(false),Installed.Find(true)));
    }

    internal string Expected {
        get {
            string version = Existing == null ? "new" : "update:" + Existing.Version;
            return "/expected=" + Convert.ToBase64String(System.Text.Encoding.UTF8.GetBytes(version));
        }
    }

    internal void Pin(List<string> pass) {
        pass.RemoveAll(w => w.StartsWith("/dir=",StringComparison.OrdinalIgnoreCase) ||
            String.Equals(w,"/allusers",StringComparison.OrdinalIgnoreCase) ||
            String.Equals(w,"/currentuser",StringComparison.OrdinalIgnoreCase));
        pass.Add(AllUsers ? "/ALLUSERS" : "/CURRENTUSER");
        pass.Add("/DIR=" + Folder);
    }

    internal void Verify(Installed actual) {
        if (actual == null || actual.AllUsers != AllUsers || !Same(Folder,actual.Location))
            throw new SetupProblem("failTarget");
    }
}
}
