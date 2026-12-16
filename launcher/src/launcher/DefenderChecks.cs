// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.IO;
using System.Linq;
using System.Windows.Controls;

namespace Kelvaroq {
internal static class DefenderChecks {
    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException("defenderExcl: " + what); }

    internal static void Run(string root) {
        string cache = Path.Combine(root,"defender-cache"), elsewhere = Path.Combine(root,"defender-elsewhere");
        foreach (string name in new[]{ "series-x", "series-s", "shared", "other" }) Directory.CreateDirectory(Path.Combine(cache,name));
        Directory.CreateDirectory(Path.Combine(cache,"series-x","sub")); Directory.CreateDirectory(elsewhere);
        File.WriteAllBytes(Path.Combine(cache,"series-x","tool.exe"),new byte[4]);
        File.WriteAllBytes(Path.Combine(elsewhere,"tool.exe"),new byte[4]);
        string x = Path.Combine(cache,"series-x"), s = Path.Combine(cache,"series-s"), shared = Path.Combine(cache,"shared");

        foreach (string good in new[]{ x, s, shared, x + "\\", x.ToUpperInvariant(), Path.Combine(cache,"..","defender-cache","series-x") })
            Need(DefenderExclusion.Refusal(cache,good) == null,"a cache folder refused: " + good);
        var bad = new Dictionary<string,string> {
            {cache,"outside"}, {Path.Combine(cache,"other"),"outside"}, {Path.Combine(x,"sub"),"outside"}, {elsewhere,"outside"},
            {Path.Combine(x,"..","other"),"outside"}, {Environment.GetEnvironmentVariable("SystemRoot"),"outside"}, {Path.GetDirectoryName(root),"outside"},
            {Path.Combine(x,"tool.exe"),"executable"}, {Path.Combine(elsewhere,"tool.exe"),"executable"}, {x + ".exe","executable"},
            {Path.Combine(x,"..","..","defender-elsewhere","tool.exe"),"executable"}, {@"C:\Program Files\Kelvaroq\native\kelvaroq-engine.exe","executable"},
            {x + "\"; calc; \"","characters"}, {x + "'; calc; '","characters"}, {Path.Combine(cache,"$(calc)"),"characters"}, {x + "`n","characters"},
            {x + "\u2019","characters"}, {x + "\u201C","characters"}, {x + "&calc","characters"}, {x + "|calc","characters"}, {x + "%TEMP%","characters"},
            {x + "\n","characters"}, {Path.Combine(cache,"*"),"characters"},
            {Path.Combine(cache,"shaders"),"missing"}, {"","empty"}, {"   ","empty"} };
        foreach (var pair in bad)
            Need(DefenderExclusion.Refusal(cache,pair.Key) == pair.Value,"a path taken or refused for another reason: " + pair.Key + " (" + DefenderExclusion.Refusal(cache,pair.Key) + ")");
        Need(DefenderExclusion.Refusal(cache,null) == "empty","no path given");
        Need(DefenderExclusion.Shape(@"\\server\share\cache",@"\\server\share\cache\series-x") == "network","a network path");
        Need(DefenderExclusion.Shape(@"C:\a\cache",@"D:\b\series-x") == "outside","another drive's folder of the same name");
        Need(DefenderExclusion.Refusal(null,x) == "empty" && DefenderExclusion.Refusal("",x) == "empty","no cache folder given");
        Need(DefenderExclusion.Shape(cache,Path.Combine(cache,"shaders")) == null,"the folder of a cache emptied since is still the cache's by its text");
        string junction = Path.Combine(cache,"shaders");
        var link = new System.Diagnostics.ProcessStartInfo("cmd.exe","/c mklink /J \"" + junction + "\" \"" + elsewhere + "\"") { UseShellExecute = false, CreateNoWindow = true,
            RedirectStandardOutput = true, RedirectStandardError = true };
        using (var made = System.Diagnostics.Process.Start(link)) { made.StandardOutput.ReadToEnd(); made.StandardError.ReadToEnd(); made.WaitForExit(); }
        if (Directory.Exists(junction)) {
            Need(DefenderExclusion.Refusal(cache,junction) == "link","a junction out of the cache taken");
            Need(!DefenderExclusion.Folders(cache,false).Any(f => f.EndsWith("shaders",StringComparison.OrdinalIgnoreCase)),"a junction listed among the folders");
            Directory.Delete(junction);
        }

        var folders = DefenderExclusion.Folders(cache,false);
        Need(folders.SequenceEqual(new[]{ x, s, shared }),"the folders: " + String.Join(", ",folders));
        string fresh = Path.Combine(root,"defender-fresh"); Directory.CreateDirectory(fresh);
        var made2 = DefenderExclusion.Folders(fresh,true);
        Need(made2.Count == 2 && Directory.Exists(Path.Combine(fresh,"series-x")) && Directory.Exists(Path.Combine(fresh,"series-s")) && !Directory.Exists(Path.Combine(fresh,"shared")),"the two consoles' folders made in a cache that has none");
        Need(DefenderExclusion.Folders(Path.Combine(root,"defender-absent"),true).Count == 0 && !Directory.Exists(Path.Combine(root,"defender-absent")),"no cache folder, none made");
        Need(DefenderExclusion.Folders(null,true).Count == 0,"no cache given");
        Need(DefenderExclusion.Recorded(cache,new List<string>{ x, elsewhere, Path.Combine(x,"tool.exe") }).SequenceEqual(new[]{ x }),"the recorded folders kept by their text");
        Need(DefenderExclusion.Recorded(cache,new List<string>{ elsewhere }) == null && DefenderExclusion.Recorded(cache,null) == null && DefenderExclusion.Recorded(null,new List<string>{ x }) == null,"nothing kept when none is the cache's");

        string add = DefenderExclusion.Script(true,folders);
        Need(add == "$ErrorActionPreference='Stop';try{Add-MpPreference -ExclusionPath '" + x + "';Add-MpPreference -ExclusionPath '" + s + "';Add-MpPreference -ExclusionPath '" + shared
            + "';}catch{exit 1};exit 0","the add command: " + add);
        string remove = DefenderExclusion.Script(false,new[]{ x });
        Need(remove == "$ErrorActionPreference='Stop';try{Remove-MpPreference -ExclusionPath '" + x + "';}catch{exit 1};exit 0","the remove command: " + remove);
        foreach (string path in new[]{ x + "'", x + "\"", x + "$a", x + ";calc", x + "`", x + "\u2018" })
            Need(Throws<ArgumentException>(() => DefenderExclusion.Script(true,new[]{ path })),"a command built with a dangerous path: " + path);
        Need(Throws<ArgumentException>(() => DefenderExclusion.Script(true,new string[0])),"a command built with no folder");
        string args = WindowsPowerShell.Arguments(add);
        Need(args.StartsWith("-NoProfile -NonInteractive -WindowStyle Hidden -EncodedCommand ",StringComparison.Ordinal) && WindowsPowerShell.Decoded(args) == add,"the arguments encode the command");
        Need(!args.Contains(cache) && !args.Contains("MpPreference") && !args.Contains("'") && !args.Contains("\""),"the path and the command are not in the clear in the command line");
        string program = WindowsPowerShell.Executable;
        Need(Path.IsPathRooted(program) && program.EndsWith(@"WindowsPowerShell\v1.0\powershell.exe",StringComparison.OrdinalIgnoreCase),"the system's PowerShell by its full path: " + program);

        var calls = new List<string[]>();
        Func<int,Func<string,string,int>> returning = code => (file,arguments) => { calls.Add(new[]{ file, arguments }); return code; };
        Func<int,Func<string,string,int>> throwing = native => (file,arguments) => { calls.Add(new[]{ file, arguments }); throw new Win32Exception(native); };
        List<string> done;
        Need(DefenderExclusion.Change(true,cache,folders,returning(0),out done) == DefenderOutcome.Done && done.SequenceEqual(folders),"the exclusion done");
        Need(calls.Count == 1 && calls[0][0] == program && WindowsPowerShell.Decoded(calls[0][1]) == add,"asked once, through the system's PowerShell, with the command");
        calls.Clear();
        Need(DefenderExclusion.Change(true,cache,new[]{ x, "x" },returning(0),out done) == DefenderOutcome.Invalid && done == null,"a relative path refused");
        Action<string[]> refusedAll = paths => {
            Need(DefenderExclusion.Change(true,cache,paths,returning(0),out done) == DefenderOutcome.Invalid && done == null && calls.Count == 0,"asked of Windows, or not refused: " + String.Join(", ",paths));
        };
        refusedAll(new[]{ elsewhere });
        refusedAll(new[]{ x, elsewhere });
        refusedAll(new[]{ cache });
        refusedAll(new[]{ Path.Combine(x,"tool.exe") });
        refusedAll(new[]{ Path.Combine(elsewhere,"tool.exe"),x });
        refusedAll(new[]{ Path.Combine(x,"sub") });
        refusedAll(new[]{ x + "'; calc; '" });
        refusedAll(new[]{ Path.Combine(cache,"shaders") });
        refusedAll(new string[0]);
        Need(DefenderExclusion.Change(true,null,new[]{ x },returning(0),out done) == DefenderOutcome.Invalid && calls.Count == 0,"no cache folder: nothing asked");
        Need(DefenderExclusion.Change(false,cache,new[]{ x, Path.Combine(cache,"shaders") },returning(0),out done) == DefenderOutcome.Done && calls.Count == 1
            && WindowsPowerShell.Decoded(calls[0][1]) == DefenderExclusion.Script(false,new[]{ x, Path.Combine(cache,"shaders") }),"the removal of a folder gone");
        calls.Clear();
        Need(DefenderExclusion.Change(false,cache,new[]{ elsewhere },returning(0),out done) == DefenderOutcome.Invalid && calls.Count == 0,"a removal of another folder refused");
        Need(DefenderExclusion.Change(false,cache,new[]{ Path.Combine(x,"tool.exe") },returning(0),out done) == DefenderOutcome.Invalid && calls.Count == 0,"a removal of an executable refused");
        Need(DefenderExclusion.Change(true,cache,folders,throwing(1223),out done) == DefenderOutcome.Refused && done == null && calls.Count == 1,"the permission refused");
        Need(DefenderExclusion.Change(true,cache,folders,throwing(5),out done) == DefenderOutcome.Failed && done == null,"another system error is a failure");
        Need(DefenderExclusion.Change(true,cache,folders,returning(1),out done) == DefenderOutcome.Failed && done == null,"the command failing");
        Need(DefenderExclusion.Change(false,cache,new[]{ x },throwing(1223),out done) == DefenderOutcome.Refused && done == null,"the permission refused for a removal");

        Need(DefenderExclusion.Parse("{\"AMServiceEnabled\":true,\"RealTimeProtectionEnabled\":true}") == DefenderState.Active,"both on: active");
        Need(DefenderExclusion.Parse("{\"AMServiceEnabled\":true,\"RealTimeProtectionEnabled\":false}") == DefenderState.Inactive,"real-time off: inactive");
        Need(DefenderExclusion.Parse("{\"AMServiceEnabled\":false,\"RealTimeProtectionEnabled\":true}") == DefenderState.Inactive,"service off: inactive");
        Need(DefenderExclusion.Parse("{\"AMServiceEnabled\":false,\"RealTimeProtectionEnabled\":false}") == DefenderState.Inactive,"both off: inactive");
        foreach (string unreadable in new[]{ null, "", "  ", "Get-MpComputerStatus : the service has not been started", "{\"AMServiceEnabled\":true}", "{\"AMServiceEnabled\":null,\"RealTimeProtectionEnabled\":true}", "{}" })
            Need(DefenderExclusion.Parse(unreadable) == DefenderState.Unknown,"an answer not understood is unknown: " + (unreadable ?? "null"));
    }
    static bool Throws<T>(Action act) where T : Exception {
        try { act(); } catch (T) { return true; }
        return false;
    }
}

internal sealed partial class Shell {
    internal static void DefenderWindowChecks(string root,string home) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("defenderExcl: " + what); };
        string cache = Path.Combine(root,"defender-window-cache"), data = Path.Combine(root,"defender-window-data");
        foreach (string name in new[]{ "series-x", "series-s" }) Directory.CreateDirectory(Path.Combine(cache,name));
        string x = Path.Combine(cache,"series-x"), s = Path.Combine(cache,"series-s");
        string settings = Path.Combine(home,"settings");
        var calls = new List<string>();
        Func<int,Func<string,string,int>> returning = code => (file,arguments) => { calls.Add(WindowsPowerShell.Decoded(arguments)); return code; };
        Func<int,Func<string,string,int>> throwing = native => (file,arguments) => { calls.Add(WindowsPowerShell.Decoded(arguments)); throw new Win32Exception(native); };
        try {
            foreach (string code in new[]{ "fr","en","ru" }) {
                var p = new Preferences { onboarded = true, language = code, cache = cache, data = data };
                var shell = ShellIn(home,p);
                shell.defenderReading = true;
                Action<DefenderState?> render = state => {
                    shell.defenderState = state; shell.defenderReadAt = DateTime.UtcNow;
                    shell.page = "settings"; shell.section = "storage"; shell.current = null; shell.lastPageFailure = null;
                    shell.RenderPage(false);
                    need(shell.lastPageFailure == null,code + ": the page built" + (shell.lastPageFailure == null ? "" : " (" + shell.lastPageFailure.Message + ")"));
                };
                Func<string,Button> button = key => Logical(shell.stage).OfType<Button>().FirstOrDefault(b => (b.Content as string) == shell.T(key));
                Func<List<string>> texts = () => Logical(shell.stage).OfType<TextBlock>().Select(t => t.Text ?? "").ToList();
                Func<string> buttons = () => (button("defenderApply") != null ? "apply " : "") + (button("defenderRemove") != null ? "remove" : "");
                string caption = shell.T("defenderExcl");

                render(DefenderState.Active);
                need(texts().Contains(caption) && texts().Contains(shell.T("defenderHint")) && buttons().Trim() == "apply",code + ": the row with Apply (" + buttons() + ")");
                if (code == "fr")
                    need(caption == "Exclure le cache de l\u2019antivirus" && shell.T("defenderApply") == "Appliquer" && shell.T("defenderRemove") == "Retirer" && shell.T("defenderOn") == "Exclusion active"
                        && shell.T("defenderHint") == "Compilation plus rapide. Windows demandera l\u2019autorisation administrateur." && shell.T("defenderOff") == "Windows Defender n\u2019est pas l\u2019antivirus actif","the French words");
                need(!shell.T("defenderHint").Contains(caption) && !shell.T("defenderOn").Contains(caption),code + ": the line does not say the title again");
                render(DefenderState.Inactive);
                need(texts().Contains(caption) && texts().Contains(shell.T("defenderOff")) && buttons() == "" && !texts().Contains(shell.T("defenderHint")),code + ": Defender not active: no button (" + buttons() + ")");
                render(DefenderState.Unknown);
                need(texts().Contains(shell.T("defenderUnknown")) && buttons() == "",code + ": the state unknown: no button");
                render(null);
                need(texts().Contains(caption) && buttons() == "",code + ": not read yet: no button");

                string before = File.Exists(settings) ? File.ReadAllText(settings) : "";
                List<string> done;
                DefenderElevateProbe = throwing(1223);
                string root0 = p.ActiveCache;
                var outcome = shell.DefenderRun(true,root0,null,out done);
                shell.DefenderRemember(true,root0,outcome,done);
                need(outcome == DefenderOutcome.Refused && calls.Count == 1 && p.defenderFolders == null && p.defenderRoot == null && (File.Exists(settings) ? File.ReadAllText(settings) : "") == before,code + ": a refused permission keeps nothing");
                DefenderElevateProbe = returning(1);
                outcome = shell.DefenderRun(true,root0,null,out done);
                shell.DefenderRemember(true,root0,outcome,done);
                need(outcome == DefenderOutcome.Failed && p.defenderFolders == null && (File.Exists(settings) ? File.ReadAllText(settings) : "") == before,code + ": a failure keeps nothing");
                render(DefenderState.Active);
                need(buttons().Trim() == "apply",code + ": still Apply after a refusal");

                calls.Clear();
                DefenderElevateProbe = returning(0);
                outcome = shell.DefenderRun(true,root0,null,out done);
                shell.DefenderRemember(true,root0,outcome,done);
                need(outcome == DefenderOutcome.Done && calls.Count == 1 && calls[0] == DefenderExclusion.Script(true,new[]{ x, s }),code + ": the command of the two folders: " + (calls.Count > 0 ? calls[0] : "none"));
                need(p.defenderFolders != null && p.defenderFolders.SequenceEqual(new[]{ x, s }) && p.defenderRoot == cache,code + ": the folders kept");
                shell.SettingsSaved.GetAwaiter().GetResult();
                var reread = Preferences.Load(home);
                need(reread.defenderFolders != null && reread.defenderFolders.SequenceEqual(new[]{ x, s }) && reread.defenderRoot == cache,code + ": the folders read back from the settings");
                render(DefenderState.Active);
                need(texts().Contains(shell.T("defenderOn")) && buttons() == "remove",code + ": Exclusion active, with Remove (" + buttons() + ")");
                render(DefenderState.Inactive);
                need(buttons() == "" && texts().Contains(shell.T("defenderOff")),code + ": Defender no longer active: no button");

                calls.Clear();
                DefenderElevateProbe = throwing(1223);
                outcome = shell.DefenderRun(false,p.defenderRoot,p.defenderFolders,out done);
                shell.DefenderRemember(false,p.defenderRoot,outcome,done);
                need(outcome == DefenderOutcome.Refused && p.defenderFolders != null && p.defenderFolders.Count == 2,code + ": a refused removal keeps them");
                calls.Clear();
                DefenderElevateProbe = returning(0);
                string recordedRoot = p.defenderRoot;
                outcome = shell.DefenderRun(false,recordedRoot,p.defenderFolders,out done);
                shell.DefenderRemember(false,recordedRoot,outcome,done);
                need(outcome == DefenderOutcome.Done && calls.Count == 1 && calls[0] == DefenderExclusion.Script(false,new[]{ x, s }) && p.defenderFolders == null && p.defenderRoot == null,code + ": the removal");
                shell.SettingsSaved.GetAwaiter().GetResult();
                need(Preferences.Load(home).defenderFolders == null,code + ": the removal kept in the settings");
                render(DefenderState.Active);
                need(buttons().Trim() == "apply",code + ": Apply again after Remove");

                calls.Clear();
                var forged = new Preferences { onboarded = true, language = code, cache = cache, data = data, defenderRoot = cache,
                    defenderFolders = new List<string>{ Environment.GetEnvironmentVariable("SystemRoot"), x, Path.Combine(x,"tool.exe") } };
                shell.SettingsSaved.GetAwaiter().GetResult();
                forged.Write(home);
                var loaded = Preferences.Load(home);
                need(loaded.defenderFolders != null && loaded.defenderFolders.SequenceEqual(new[]{ x }),code + ": a folder outside the cache kept from the settings");
                need(shell.DefenderRun(false,cache,new List<string>{ Environment.GetEnvironmentVariable("SystemRoot") },out done) == DefenderOutcome.Invalid && calls.Count == 0,code + ": a removal outside the cache not asked");
                p.Write(home);
            }
            var demoPrefs = new Preferences { onboarded = true, language = "fr" };
            var demo = new Shell(home,demoPrefs,true);
            demo.page = "settings"; demo.section = "storage"; demo.RenderPage(false);
            need(Logical(demo.stage).OfType<Button>().Any(b => (b.Content as string) == demo.T("defenderApply")),"the demo's row has Apply");
        } finally { DefenderElevateProbe = null; DefenderStateProbe = null; }
    }
}
}
