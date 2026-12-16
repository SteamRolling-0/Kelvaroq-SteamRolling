using System;
using System.Collections.Generic;
using System.IO;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void WineFolder46Checks(string root) {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("wineFolder46: " + what); };
        Func<Action,string> outcome = act => {
            try { act(); }
            catch (Problem e) { return e.Message + (e.FolderReason == null && e.Folder == null ? "" : " with a reason"); }
            return "accepted";
        };

        need(FolderPath.WineMount(0x410,0xa0000003,4390),"a Unix mount point");
        need(FolderPath.WineMount(0x412,0xa0000003,4390),"a hidden Unix mount point");
        need(!FolderPath.WineMount(0x410,0xa0000003,0),"a junction that stores its target");
        need(!FolderPath.WineMount(0x410,0xa0000003,5),"a reparse point that cannot be read");
        need(!FolderPath.WineMount(0x410,0xa000001d,4390),"a Unix symbolic link");
        need(!FolderPath.WineMount(0x410,0xa000000c,4390),"a symbolic link");
        need(!FolderPath.WineMount(0x400,0xa0000003,4390),"a file");
        need(!FolderPath.WineMount(0x10,0,4390),"a plain folder");

        string exe = @"Z:\home\player\Games\Stand In\stand_in_master.exe";
        var byName = new Dictionary<string,FileAttributes>(Files.Names) {
            { @"Z:\", FileAttributes.Directory | FileAttributes.ReparsePoint },
            { @"Z:\home", FileAttributes.Directory | FileAttributes.ReparsePoint },
            { @"Z:\home\player", FileAttributes.Directory },
            { @"Z:\home\player\Games", FileAttributes.Directory },
            { @"Z:\home\player\Games\Stand In", FileAttributes.Directory },
            { exe, FileAttributes.Archive }
        };
        var byHandle = new Dictionary<string,uint[]>(Files.Names) {
            { @"Z:\", new uint[]{0x410,0xa0000003,4390} },
            { @"Z:\home", new uint[]{0x410,0xa0000003,4390} }
        };
        Func<string,FileAttributes> attributes = path => {
            FileAttributes found;
            if (byName.TryGetValue(path,out found)) return found;
            throw new DirectoryNotFoundException(path);
        };
        Func<string,bool> mount = path => {
            uint[] answer;
            return byHandle.TryGetValue(path,out answer) && FolderPath.WineMount(answer[0],answer[1],(int)answer[2]);
        };
        need(outcome(() => FolderPath.WineLinks(exe,attributes,mount)) == "accepted","the copy below Z: and a mount point");
        need(outcome(() => FolderPath.WineLinks(exe,attributes,path => false)) == "unsafePath","the same answers without Wine");
        byName[@"Z:\home\player\Games"] = FileAttributes.Directory | FileAttributes.ReparsePoint;
        byHandle[@"Z:\home\player\Games"] = new uint[]{0x10,0,4390};
        need(outcome(() => FolderPath.WineLinks(exe,attributes,mount)) == "unsafePath","a Unix symbolic link on the way");
        byHandle[@"Z:\home\player\Games"] = new uint[]{0x410,0xa0000003,0};
        need(outcome(() => FolderPath.WineLinks(exe,attributes,mount)) == "unsafePath","a junction made under Wine");

        string top = Directory.CreateDirectory(Path.Combine(root,"wineFolder46")).FullName;
        string plain = Directory.CreateDirectory(Path.Combine(top,"Plain")).FullName, linked = Path.Combine(top,"Linked");
        File.WriteAllText(Path.Combine(plain,GameFolder.Manifest),
            "<Game><ExecutableList><Executable Name='stand_in_master.exe' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
        File.WriteAllBytes(Path.Combine(plain,"stand_in_master.exe"),new byte[0]);
        need(JunctionTo(linked,plain),"junction fixture");
        bool wine = BrandMarks.OnLinux;
        string flag = Environment.GetEnvironmentVariable(FolderPath.Switch);
        try {
            need(!FolderPath.WineMount(plain) && !FolderPath.WineMount(linked),"a Windows folder or junction is no Wine mount point");
            foreach (bool linux in new[]{false,true}) {
                BrandMarks.OnLinux = linux;
                string mode = linux ? "Wine" : "Windows";
                need(outcome(() => Installation.Select(plain)) == "accepted","the plain copy under " + mode);
                need(outcome(() => Installation.Select(linked)) == "unsafePath","the copy through a junction under " + mode);
            }
            BrandMarks.OnLinux = true;
            Environment.SetEnvironmentVariable(FolderPath.Switch,"0");
            need(outcome(() => Installation.Select(linked)) == "unsafePath","the copy through a junction at " + FolderPath.Switch + "=0");
        } finally {
            BrandMarks.OnLinux = wine;
            Environment.SetEnvironmentVariable(FolderPath.Switch,flag);
            Directory.Delete(linked);
        }
        Console.WriteLine("wineFolder46: Wine's Z: root and Unix mount points accepted, links refused, Windows unchanged");
    }
}
}
