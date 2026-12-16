// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Threading;
using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;

namespace Kelvaroq {
internal static class SetupApp {
    static readonly string[] Silent = {"/s","/silent","/verysilent"};

    [STAThread] static int Main(string[] args) {
        var words = Split(args);
        Func<string,bool> has = flag => words.Any(a => String.Equals(a,flag,StringComparison.OrdinalIgnoreCase));
        Func<string,string> value = prefix => {
            var a = words.FirstOrDefault(w => w.StartsWith(prefix,StringComparison.OrdinalIgnoreCase));
            return a == null ? null : a.Substring(prefix.Length).Trim('"');
        };
        string language = value("/lang=") ?? SetupText.FromSystem();
        if (String.Equals(language,"zhCN",StringComparison.OrdinalIgnoreCase)) language = "zh-CN";
        try {
            if (words.Count >= 2 && words[0] == "--capture") return Capture(words[1]);
            if (words.Count >= 2 && words[0] == "--frames") return Frames(words[1]);
            if (value("/shortcuts=") != null) {
                var which = value("/shortcuts=").Split(',');
                SetupPlaces.RemoveShortcuts(which.Contains("desktop"),which.Contains("startmenu"),true);
                return 0;
            }
            bool silent = words.Any(w => Silent.Contains(w.ToLowerInvariant()));
            if (has("/uninstall")) return Uninstall(words,language,silent);
#if KELVAROQ_PC_BIND
            if (has("/verifydelivery"))
                return SetupScope.VerifyDelivery(Payload.Find(null)) ? 0 : 1;
            TesterField.Read(Assembly.GetExecutingAssembly().Location);
            if (has(SetupScope.Worker)) {
                if (!silent || !has("/allusers") || has("/currentuser") || !SetupPlaces.Elevated) return 1;
                words.RemoveAll(w => String.Equals(w,SetupScope.Worker,StringComparison.OrdinalIgnoreCase));
                return SilentInstall(Payload.Find(null),words,language,true);
            }
#endif
            var payload = Payload.Find(value("/payload="));
            if (silent) return SilentInstall(payload,words,language);
            var user = Installed.Find(false);
            var machine = Installed.Find(true);
            var target = SetupTarget.Resolve(words,user,machine,() =>
                SetupWindow.ChooseCopy(language,payload,user,machine));
            if (target == null) return 2;
            var window = new SetupWindow(language,payload,target.Existing,false);
            window.Preset(target.Folder,target.AllUsers);
            new Application().Run(window);
            return window.ExitStatus;
        } catch (Exception ex) {
            if (words.Count >= 2 && words[0] == "--capture") { File.WriteAllText(Path.Combine(words[1],"capture-error.txt"),ex.ToString()); return 1; }
            if (SetupPlaces.Diagnostics) {
                var problem = ex as SetupProblem;
                SetupPlaces.Refusal(problem != null ? problem.Message : ex.GetType().Name);
                var messages = new SetupText(language);
#if KELVAROQ_PC_BIND
                string message = problem != null ? messages.T(problem.Message,problem.Args) :
                    messages.T(ex is InvalidDataException ? "failPayload" : "failPersonalization");
#else
                string message = problem != null ? messages.T(problem.Message,problem.Args) :
                    ex is InvalidDataException ? messages.T("failPayload") : messages.T("failError",1);
#endif
                if (words.Any(w => Silent.Contains(w.ToLowerInvariant()))) Console.Error.WriteLine(message);
                else MessageBox.Show(message,"Kelvaroq Setup",MessageBoxButton.OK,MessageBoxImage.Error);
                return 1;
            }
            if (words.Any(w => Silent.Contains(w.ToLowerInvariant()))) { Console.Error.WriteLine(ex.Message); return 1; }
            MessageBox.Show(ex.ToString(),"Kelvaroq Setup",MessageBoxButton.OK,MessageBoxImage.Error);
            return 1;
        }
    }

    static int SilentInstall(Payload payload,List<string> words,string language,bool workerCopy = false) {
        if (payload == null) { Console.Error.WriteLine("Kelvaroq Setup: no installer is embedded in this program."); return 1; }
        string folder = BackendRun.NewFolder();
        SetupProfile profile = null;
        try {
            var pass = words.Where(w => !Silent.Contains(w.ToLowerInvariant()) && !w.StartsWith("/payload=",StringComparison.OrdinalIgnoreCase) &&
                !w.StartsWith("/lang=",StringComparison.OrdinalIgnoreCase)).ToList();
            pass.Add("/LANG=" + new SetupText(SetupText.Codes.Contains(language) ? language : language == "ptBR" ? "pt-BR" : "en").Backend);
            var choice = SetupTarget.Resolve(words,Installed.Find(false),Installed.Find(true),null);
            var expected = pass.Where(w => w.StartsWith("/expected=",StringComparison.OrdinalIgnoreCase)).ToArray();
            if (workerCopy && (expected.Length != 1 || expected[0] != choice.Expected)) throw new SetupProblem("failTarget");
            pass.RemoveAll(w => w.StartsWith("/expected=",StringComparison.OrdinalIgnoreCase));
            choice.Pin(pass);
            var destination = choice.Folder;
            if (workerCopy) {
                Installed.PrepareUpgrade(destination,running => {
                    foreach (var program in running) program.Dispose();
                    return running.Count == 0;
                },true);
            } else profile = SetupProfile.Open(choice);
#if KELVAROQ_PC_BIND
            var elevated = SetupScope.Elevation(choice.AllUsers,SetupPlaces.Elevated,String.Join(" ",pass.Where(w =>
                !String.Equals(w,"/allusers",StringComparison.OrdinalIgnoreCase) &&
                !String.Equals(w,"/relaunch",StringComparison.OrdinalIgnoreCase)).Select(Pass)) + " " + choice.Expected);
            if (elevated != null) {
                choice.Recheck();
                profile.BeforeCopy();
                using (var worker = Process.Start(elevated)) {
                    if (worker == null) return 1;
                    worker.WaitForExit();
                    if (worker.ExitCode != 0) return worker.ExitCode;
                }
                var installed = Installed.Find(true);
                choice.Verify(installed);
                SetupScope.Personalize(installed.Location,true);
                profile.Retire(installed,payload.version);
                if (!workerCopy) LegacyFiles.Remove();
                profile.Dispose();
                if (!SetupPlaces.TestMode && pass.Contains("/relaunch",StringComparer.OrdinalIgnoreCase)) {
                    Installed.RequireIdleProfile();
                    Process.Start(new ProcessStartInfo(Path.Combine(installed.Location,"Kelvaroq.exe")) {
                        UseShellExecute = false, WorkingDirectory = installed.Location
                    });
                }
                return 0;
            }
#endif
            string exe = payload.Extract(folder,v => {});
            bool relaunch = pass.RemoveAll(w => String.Equals(w,"/relaunch",StringComparison.OrdinalIgnoreCase)) != 0;
            string arguments = "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART " + String.Join(" ",pass.Select(Pass));
#if KELVAROQ_PC_BIND
            var start = SetupScope.Staged(exe,arguments,TesterField.Read(Assembly.GetExecutingAssembly().Location));
#else
            var start = new ProcessStartInfo(exe,arguments) { UseShellExecute = false };
#endif
            choice.Recheck();
            if (profile != null) profile.BeforeCopy();
            using (var p = Process.Start(start)) {
                p.WaitForExit();
                if (p.ExitCode == 0) {
                    var target = Installed.Find(choice.AllUsers);
                    choice.Verify(target);
                    try {
#if KELVAROQ_PC_BIND
                        SetupScope.Personalize(target.Location,true);
#endif
                        if (profile != null) profile.Retire(target,payload.version);
                        if (!workerCopy) LegacyFiles.Remove();
                        if (profile != null) profile.Dispose();
                        if (relaunch && !SetupPlaces.TestMode && !SetupPlaces.Elevated) {
                            Installed.RequireIdleProfile();
                            Process.Start(new ProcessStartInfo(Path.Combine(target.Location,"Kelvaroq.exe")) {
                                UseShellExecute = false, WorkingDirectory = target.Location
                            });
                        }
                    }
                    catch (SetupProblem) { throw; }
#if KELVAROQ_PC_BIND
                    catch (IOException) { return SetupScope.PersonalizationFailed; }
                    catch (UnauthorizedAccessException) { return SetupScope.PersonalizationFailed; }
                    catch (InvalidDataException) { return SetupScope.PersonalizationFailed; }
#endif
                }
                return p.ExitCode;
            }
        } finally {
            if (profile != null) profile.Dispose();
            TryRemove(folder);
        }
    }
    static string Pass(string w) {
        int eq = w.IndexOf('=');
        if (eq > 0 && w.IndexOf(' ') > eq && !w.Substring(eq + 1).StartsWith("\"")) return w.Substring(0,eq + 1) + "\"" + w.Substring(eq + 1) + "\"";
        return w;
    }
    static List<string> Split(string[] args) {
        var list = new List<string>();
        foreach (var a in args) {
            if (!a.StartsWith("/") || a.StartsWith("//")) { list.Add(a); continue; }
            int eq = a.IndexOf('=');
            string head = eq < 0 ? a : a.Substring(0,eq), tail = eq < 0 ? "" : a.Substring(eq);
            var parts = head.Substring(1).Split(new[]{'/'},StringSplitOptions.RemoveEmptyEntries);
            for (int i = 0; i < parts.Length; i++) list.Add("/" + parts[i] + (i == parts.Length - 1 ? tail : ""));
        }
        return list;
    }
    static int SilentUninstall(Installed installed,bool removeData) {
        if (removeData && !SetupPlaces.CanRemoveProfile) return 1;
        if (!Installed.Close(installed.Running())) return 1;
        DriverCacheGiveBack.Run(installed,false);
        var run = new BackendRun(BackendRun.NewFolder());
        try {
            run.Start(installed.Uninstaller,run.UninstallArguments(),true);
            while (!run.Finished) { Thread.Sleep(200); run.Poll(); }
            if (run.ExitCode.Value == 0 && removeData) SetupPlaces.RemoveProfile();
            return run.ExitCode.Value;
        } finally { TryRemove(run.Folder); }
    }
    static int Uninstall(List<string> words,string language,bool silent) {
        string self = Assembly.GetExecutingAssembly().Location;
        bool fromCopy = words.Any(w => String.Equals(w,"/fromcopy",StringComparison.OrdinalIgnoreCase));
        Func<string,string> option = prefix => {
            var word = words.SingleOrDefault(w => w.StartsWith(prefix,StringComparison.OrdinalIgnoreCase));
            return word == null ? null : word.Substring(prefix.Length).Trim('"');
        };
        var scope = option("/scope=");
        var installed = Installed.Resolve(scope,option("/target="),fromCopy ? null : Path.GetDirectoryName(self),
            Installed.Find(false),Installed.Find(true));
        bool removeData = words.Contains("/removedata",StringComparer.OrdinalIgnoreCase);
        if (silent && removeData && !SetupPlaces.CanRemoveProfile) return 1;
        if (!fromCopy) {
            if (scope == null) {
                words.Add("/scope=" + (installed.AllUsers ? "machine" : "user"));
                words.Add("/target=" + installed.Location);
            }
            string copy = Path.Combine(Path.GetTempPath(),"KelvaroqSetup-" + Guid.NewGuid().ToString("N").Substring(0,8) + ".exe");
            File.Copy(self,copy);
            string args = String.Join(" ",words.Select(Pass)) + " /fromcopy /parent=" + Process.GetCurrentProcess().Id;
            using (var worker = Process.Start(new ProcessStartInfo(copy,args) { UseShellExecute = false })) {
                if (worker == null) return 1;
                return SetupPlaces.HandoffStatus(silent);
            }
        }
        var parentArg = words.FirstOrDefault(w => w.StartsWith("/parent=",StringComparison.OrdinalIgnoreCase));
        int parent;
        if (parentArg != null && Int32.TryParse(parentArg.Substring(8),out parent)) {
            try { using (var p = Process.GetProcessById(parent)) p.WaitForExit(30000); } catch (ArgumentException) {} catch (InvalidOperationException) {}
        }
        int status;
        if (silent) status = SilentUninstall(installed,removeData);
        else {
            var window = new SetupWindow(language,null,installed,true);
            new Application().Run(window);
            status = window.ExitStatus;
        }
        if (fromCopy) {
            try {
                Process.Start(new ProcessStartInfo("cmd.exe","/c ping 127.0.0.1 -n 3 > nul & del /f /q \"" + self + "\"") { UseShellExecute = false, CreateNoWindow = true, WindowStyle = ProcessWindowStyle.Hidden });
            } catch (Exception) {}
        }
        return status;
    }
    static void TryRemove(string folder) {
        try { if (Directory.Exists(folder)) Directory.Delete(folder,true); } catch (IOException) {} catch (UnauthorizedAccessException) {}
    }

    static int Frames(string directory) {
        Motion.Still = true;
        var app = new Application();
        var payload = new Payload { version = "0.2.2", installed_bytes = 1843L << 20 };
        Directory.CreateDirectory(directory);
        var window = new SetupWindow("fr",payload,null,false,true,true);
        Action<double> at;
        var intro = window.IntroScene(out at);
        intro.Resources.MergedDictionaries.Add(window.Resources);
        at(0); Save(intro,Path.Combine(directory,"intro-000.png"));
        for (int i = 0; i <= 52; i++) { at(i / 20.0); Save(intro,Path.Combine(directory,"intro-" + i.ToString("000") + ".png")); }
        for (int i = 0; i <= 60; i++) {
            var w = new SetupWindow("fr",payload,null,false,true,true);
            w.SamplePose = -30 + i * 6; 
            w.ShowSample("progress",""); w.SampleDone = (long)(1840 * Math.Min(1.0,i / 60.0)); w.ShowSample("progress-frame","fr");
            w.Content = null;
            var root = (System.Windows.Controls.Panel)w.Root; root.Resources.MergedDictionaries.Add(w.Resources);
            Save(root,Path.Combine(directory,"progress-" + i.ToString("000") + ".png"));
        }
        return 0;
    }
    static void Save(FrameworkElement element,string file) {
        var size = new Size(880,600);
        for (int pass = 0; pass < 2; pass++) { element.Measure(size); element.Arrange(new Rect(size)); element.UpdateLayout(); }
        var bmp = new RenderTargetBitmap(880,600,96,96,PixelFormats.Pbgra32);
        bmp.Render(element);
        var png = new PngBitmapEncoder(); png.Frames.Add(BitmapFrame.Create(bmp));
        using (var stream = File.Create(file)) png.Save(stream);
    }
    static int Capture(string directory) {
        RenderOptions.ProcessRenderMode = System.Windows.Interop.RenderMode.SoftwareOnly;
        Motion.Still = true;
        var shots = new[]{"intro","welcome","welcome-license","welcome-update","progress","progress-runtime","progress-cancel","done","failed","cancelled",
                          "uninstall-confirm","uninstall-running","uninstall-progress","uninstalled","uninstalled-locked"};
        string version = Assembly.GetExecutingAssembly().GetCustomAttributes(typeof(AssemblyInformationalVersionAttribute),false)
            .Cast<AssemblyInformationalVersionAttribute>().Single().InformationalVersion;
        if (Environment.GetEnvironmentVariable("KELVAROQ_CAPTURE_INSTALL") == "1")
#if KELVAROQ_PC_BIND
            shots = new[]{"choose","welcome","welcome-user","welcome-all","welcome-standard","welcome-reinstall",
                          "welcome-from39","welcome-from40","progress-cancel-update","cancelled-update","failed-personalization","done"};
#else
            shots = new[]{"choose","welcome","welcome-user","welcome-all","welcome-standard","welcome-reinstall",
                          "welcome-from39","welcome-from40","progress-cancel-update","cancelled-update","done"};
#endif
        var payload = new Payload { version = version, installed_bytes = 1843L << 20, size = 612L << 20 };
        var app = new Application();
        var tags = (Environment.GetEnvironmentVariable("KELVAROQ_CAPTURE_LANGS") ?? "fr,en").Split(',');
        foreach (var lang in tags.Where(tag => SetupText.Codes.Contains(tag))) foreach (var night in new[]{true,false}) {
            string dest = Path.Combine(directory,lang,night ? "dark" : "light");
            Directory.CreateDirectory(dest);
            foreach (var shot in shots) {
                bool unin = shot.StartsWith("uninstall");
                string previous = shot == "welcome-from39" ? "0.3.1-test.39" : (shot == "welcome-from40" || shot == "progress-cancel-update" || shot == "cancelled-update") ? "0.3.1-test.40" :
                    shot == "welcome-reinstall" ? version : shot == "welcome-update" || unin ? "0.2.1" : null;
                var installed = previous == null ? null : new Installed { Location = SetupPlaces.DefaultFolder(false), Version = previous };
                var window = shot == "choose"
                    ? new SetupWindow(lang,payload,null,false,true,night,
                        new Installed { Location = SetupPlaces.DefaultFolder(false) },
                        new Installed { Location = SetupPlaces.DefaultFolder(true), AllUsers = true })
                    : new SetupWindow(lang,payload,installed,unin,true,night);
                window.ShowSample(shot,lang);
                window.Content = null;
                FrameworkElement element = shot == "intro" ? window.IntroStill() : window.Root;
                ((System.Windows.Controls.Panel)element).Resources.MergedDictionaries.Add(window.Resources);
                var size = new Size(880,600);
                for (int pass = 0; pass < 2; pass++) { element.Measure(size); element.Arrange(new Rect(size)); element.UpdateLayout(); }
                var bmp = new RenderTargetBitmap(880,600,96,96,PixelFormats.Pbgra32);
                bmp.Render(element);
                var png = new PngBitmapEncoder(); png.Frames.Add(BitmapFrame.Create(bmp));
                using (var stream = File.Create(Path.Combine(dest,shot + ".png"))) png.Save(stream);
                CopyCount.Write(element,Path.Combine(dest,shot + ".png"),size,3);
            }
        }
        return 0;
    }
}
}
