using System;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)]
    static extern uint GetShortPathNameW(string path,StringBuilder shortName,uint size);

    static void FolderCheck(bool ok,string detail) {
        if (!ok) throw new InvalidOperationException("folderRefusal: " + detail);
    }
    static bool JunctionTo(string link,string target) {
        var start = new System.Diagnostics.ProcessStartInfo("cmd.exe","/c mklink /J \"" + link + "\" \"" + target + "\"") {
            CreateNoWindow = true, UseShellExecute = false, RedirectStandardOutput = true };
        using (var made = System.Diagnostics.Process.Start(start)) { made.StandardOutput.ReadToEnd(); made.WaitForExit(10000); }
        return Directory.Exists(link) && (File.GetAttributes(link) & FileAttributes.ReparsePoint) != 0;
    }
    static void RefusesFolder(Action act,string reason,string path = null) {
        try { act(); }
        catch (Problem e) {
            var issue = e.Folder;
            FolderCheck((issue != null ? issue.Reason : e.FolderReason) == reason,reason + " reason");
            if (path != null) {
                FolderCheck(issue != null && issue.PathName == path,reason + " path");
                foreach (string code in Locale.Codes) {
                    var words = new Locale(code);
                    string message = words.Error(e);
                    FolderCheck(message.StartsWith(words.T(issue.Role),StringComparison.Ordinal) &&
                        message.Contains(Product.Shown(path)) && message.Contains(words.T(reason)),code + " " + reason);
                }
            }
            return;
        }
        throw new InvalidOperationException("folderRefusal: accepted " + reason);
    }

    internal static void FolderRefusalChecks(string suite,string root,string home,Preferences p) {
        UiContext();
        FolderCheck(FolderPath.Enabled,"default");
        if (suite == "folderSecondary") { SecondaryFolders(root,home,p); return; }

        FolderCheck(FolderPath.CloudDirectory(0x410,0x9000001a),"cloud directory");
        for (uint variant = 0; variant < 16; variant++)
            FolderCheck(FolderPath.CloudDirectory(0x101410,0x9000001a | variant << 12),"cloud variant");
        foreach (uint tag in new uint[]{0,0x9000001b,0xa0000003,0xa000000c,0xb000001a})
            FolderCheck(!FolderPath.CloudDirectory(0x101410,tag),"unknown tag or redirect");
        FolderCheck(!FolderPath.CloudDirectory(0x400,0x9000001a) && !FolderPath.CloudDirectory(0x10,0x9000001a),"cloud file or absent tag");
        Func<string,string> device = d => d == "Q:" ? @"\??\C:\Storage" : @"\Device\HarddiskVolume1";
        FolderCheck(FolderPath.Local(@"Q:\cache",device,d => 3) == @"C:\Storage\cache","local substitution");
        RefusesFolder(() => FolderPath.Local(@"Q:\cache",device,d => 4),"folderLocal");
        RefusesFolder(() => FolderPath.Local(@"Q:\cache",d => @"\??\Q:\loop",d => 3),"folderLocal");
        RefusesFolder(() => FolderPath.ProfileTarget(@"C:\Profile",@"D:\Profile"),"folderVolume");
        RefusesFolder(() => FolderPath.ProfileTarget(@"C:\Profile",@"\\host\share"),"folderVolume");

        string longName = Directory.CreateDirectory(Path.Combine(root,"Local storage example")).FullName;
        var shortName = new StringBuilder(512);
        uint count = GetShortPathNameW(longName,shortName,(uint)shortName.Capacity);
        FolderCheck(count > 0 && count < shortName.Capacity,"short name query");
        string alias = shortName.ToString();
        Console.WriteLine(alias == longName ? "8.3 disabled on test volume" : "8.3 alias resolved");
        p.cache = Path.Combine(alias,"cache");
        p.data = Path.Combine(root,"Données privées 世界");
        p.Write(home);
        var loaded = Preferences.Load(home);
        FolderCheck(loaded.cache == Path.Combine(longName,"cache") && loaded.data == p.data,"local alias and unicode");
        p.data = Path.Combine(alias,"cache","sub");
        RefusesFolder(() => p.Validate(home),"overlap",p.data);
        p.data = loaded.data;
        FolderCheck(FolderPath.Root(Path.Combine(root,"DOSNAM~1")) == Path.Combine(root,"DOSNAM~1"),"literal tilde");
        foreach (string name in new[]{"CON","nul.txt","aux .dat","COM1","LPT².log","conout$"}) {
            string path = Path.Combine(root,name);
            p.cache = path;
            RefusesFolder(() => p.Validate(home),"folderReserved",path);
        }
        string file = Path.Combine(root,"block");
        File.WriteAllText(file,"keep");
        foreach (var item in new[]{
            new[]{file,"folderFile"},new[]{Path.Combine(root,"end. "),"folderEnding"},
            new[]{Path.Combine(root,"end.","cache"),"folderEnding"},new[]{@"\\host\share\cache","folderLocal"},
            new[]{@"\\?\C:\cache","folderLocal"},new[]{@"C:\x:stream","folderSyntax"},new[]{"relative","folderSyntax"},
            new[]{Path.GetPathRoot(root),"folderRoot"},new[]{new string('x',260),"folderLength"},
            new[]{Environment.GetFolderPath(Environment.SpecialFolder.Windows),"storageProgram"}}) {
            p.cache = item[0];
            RefusesFolder(() => p.Validate(home),item[1],item[0]);
        }
        foreach (string entry in new[]{"../bad",@"dir\item","dir/CON.txt","dir//bad","dir/end "})
            RefusesFolder(() => Archives.ValidateName(entry),"folderEntry",entry);
        Archives.ValidateName("ok/世界 1");
        string junction = Path.Combine(root,"link"), target = Directory.CreateDirectory(Path.Combine(root,"target")).FullName;
        FolderCheck(JunctionTo(junction,target),"junction fixture");
        try {
            string sub = Path.Combine(junction,"cache");
            FolderCheck(FolderPath.Resolve(sub,junction) == Path.Combine(target,"cache"),"profile alias");
            RefusesFolder(() => FolderPath.Root(sub),"folderLink");
            RefusesFolder(() => StorageChoice.Select(loaded,home,junction,true),"folderLink",Path.Combine(junction,"Kelvaroq-cache"));
            FolderCheck(!Directory.EnumerateFileSystemEntries(target).Any(),"refusal wrote through link");
            p.cache = sub;
            string previousProfile = Environment.GetEnvironmentVariable("KELVAROQ_PROFILE_DIR");
            try {
                Environment.SetEnvironmentVariable("KELVAROQ_PROFILE_DIR",Path.Combine(root,"isolated"));
                LocalChoice(home,p);
            } finally { Environment.SetEnvironmentVariable("KELVAROQ_PROFILE_DIR",previousProfile); }
            string flag = Environment.GetEnvironmentVariable(FolderPath.Switch);
            try {
                Environment.SetEnvironmentVariable(FolderPath.Switch,"0");
                try { p.Validate(home); throw new InvalidOperationException("folderRefusal: rollback accepted link"); }
                catch (Problem e) { FolderCheck(e.Message == "unsafePath" && e.Folder == null,"legacy message"); }
            } finally { Environment.SetEnvironmentVariable(FolderPath.Switch,flag); }
        } finally { Directory.Delete(junction); }
        Console.WriteLine("folderRefusal: paths, tags, dialog, confirmation and rollback OK");
    }

    static void LocalChoice(string home,Preferences p) {
        string settings = Path.Combine(home,"settings"), raw = p.Snapshot();
        File.WriteAllText(settings,raw);
        string aside, suggestion = null;
        Func<Func<FolderIssue,string,bool>,Preferences> load = accept =>
            FolderConflict.Load(home,false,false,issue => null,path => false,out aside,accept);
        FolderCheck(load((issue,language) => {
            suggestion = issue.Suggestion;
            FolderCheck(suggestion != null && Files.Within(suggestion,Product.Local),"isolated choice");
            FolderCheck(issue.Role == "cache" && issue.PathName == p.cache && issue.Reason == "folderLink","cache issue");
            foreach (string code in Locale.Codes) {
                var words = new Locale(code);
                var panel = RefusalPanel(issue,words,true,delegate {});
                FolderCheck(LogicalTexts(panel).Contains(issue.Text(words)) && LogicalTexts(panel).Contains(words.T("folderConfirm")) &&
                    LogicalAll<Button>(panel).Any(b => (string)b.Content == words.T("folderApply")),code + " dialog");
            }
            return false;
        }) == null && suggestion != null && !Directory.Exists(suggestion) && File.ReadAllText(settings) == raw,"declined");
        string edited = raw + " ";
        try {
            load((issue,language) => { File.WriteAllText(settings,edited); return true; });
            throw new InvalidOperationException("folderRefusal: stale confirmation");
        } catch (Problem e) { FolderCheck(e.Message == "folderConflictWrite" && File.ReadAllText(settings) == edited,"newer settings"); }
        File.WriteAllText(settings,raw);
        try {
            load((issue,language) => { Directory.CreateDirectory(suggestion); return true; });
            throw new InvalidOperationException("folderRefusal: occupied suggestion");
        } catch (Problem e) { FolderCheck(e.Folder != null && File.ReadAllText(settings) == raw,"folder changed"); }
        finally { if (Directory.Exists(suggestion)) Directory.Delete(suggestion); }
        var accepted = load((issue,language) => issue.Suggestion == suggestion);
        FolderCheck(accepted != null && accepted.cache == suggestion && accepted.data == p.data &&
            Preferences.Load(home).cache == suggestion && !Directory.Exists(suggestion),"local choice");
    }

    static void SecondaryFolders(string root,string home,Preferences p) {
        string profiles = Directory.CreateDirectory(PlayerProfiles.Root(p)).FullName;
        string occupied = Directory.CreateDirectory(Path.Combine(profiles,"111111111111")).FullName;
        string keep = Path.Combine(occupied,"save");
        File.WriteAllText(keep,"keep");
        int tries = 0;
        string claimed = PlayerProfiles.Claim(p,home,() => ++tries == 1 ? "111111111111" : "222222222222");
        FolderCheck(tries == 2 && Path.GetFileName(claimed) == "222222222222" && File.ReadAllText(keep) == "keep","occupied id");
        RefusesFolder(() => PlayerProfiles.Claim(p,home,() => "111111111111"),"destinationExists",occupied);
        var first = PlayerProfiles.Create(p,home,"First",PlayerProfiles.Player,null,null,DateTime.UtcNow);
        var other = PlayerProfiles.Create(p,home,"Second",PlayerProfiles.Player,null,null,DateTime.UtcNow);
        p.profile = first.id;
        p.Write(home);
        string history = PlayerProfiles.HistoryIn(first);
        FolderCheck(JunctionTo(history,occupied),"history junction");
        try {
            string aside;
            var opened = Preferences.LoadOrRecover(home,out aside);
            FolderCheck(aside == null && opened.profiles.Single().id == other.id && opened.ActiveData == p.data &&
                opened.ProfileIssue != null && opened.ProfileIssue.PathName == history && opened.ProfileIssue.Reason == "folderLink","secondary profile");
            PlayerProfiles.Recover(opened,home);
            opened.Write(home);
        } finally { Directory.Delete(history); }
        var restored = Preferences.Load(home);
        FolderCheck(restored.profiles.Count == 2 && restored.profile == null,"profile preserved");
        restored.profile = first.id;
        Directory.CreateDirectory(history);
        string marker = Path.Combine(history,"replacement.json");
        File.WriteAllText(marker,"null");
        PlayerProfiles.Recover(restored,home);
        FolderCheck(restored.ActiveData == p.data && restored.ProfileIssue.Reason == "folderRecovery" &&
            File.ReadAllText(marker) == "null","pending profile recovery");
        var shell = ShellIn(home,restored);
        shell.FolderWarnings();
        FolderCheck(LogicalTexts(shell.toastHost).Any(text => text != null && text.Contains(shell.T("folderProfileOff"))),"window warnings");
        shell.SettingsSaved.GetAwaiter().GetResult();
        Console.WriteLine("folderSecondary: profile collision, recovery, consent and window OK");
    }
}
}
