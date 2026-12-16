// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text.RegularExpressions;
using System.Threading;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal static class NvidiaFilesChecks {
    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException("nvidiaFiles: " + what); }

    static string Repository() {
        foreach (string start in new[]{AppDomain.CurrentDomain.BaseDirectory,Environment.CurrentDirectory}) {
            for (var dir = new DirectoryInfo(start); dir != null; dir = dir.Parent)
                if (File.Exists(Path.Combine(dir.FullName,"scripts","package_windows.py")) && File.Exists(Path.Combine(dir.FullName,"src","launcher","NvidiaFiles.cs")))
                    return dir.FullName;
        }
        return null;
    }

    static string Sha(string path) { return Updater.HashFile(path); }

    internal static void Run(string root) {
        string repo = Repository();
        Need(repo != null,"the repository (scripts\\package_windows.py) above " + AppDomain.CurrentDomain.BaseDirectory);
        string script = File.ReadAllText(Path.Combine(repo,"scripts","package_windows.py"));
        var block = Regex.Match(script,@"^STREAMLINE = \{(.*?)^\}",RegexOptions.Multiline | RegexOptions.Singleline);
        Need(block.Success,"STREAMLINE in package_windows.py");
        var shipped = new Dictionary<string,string>(StringComparer.Ordinal);
        foreach (Match m in Regex.Matches(block.Groups[1].Value,"\"([^\"]+)\":\\s*\"([0-9a-f]{64})\"")) shipped[m.Groups[1].Value] = m.Groups[2].Value;
        var libraries = shipped.Where(p => p.Key.EndsWith(".dll",StringComparison.Ordinal)).ToDictionary(p => p.Key,p => p.Value);
        Need(libraries.Count == 9 && libraries.Count == NvidiaFiles.Table.Length,"nine libraries in STREAMLINE and in the table (" + libraries.Count + ", " + NvidiaFiles.Table.Length + ")");
        foreach (var pin in NvidiaFiles.Table) {
            string sha;
            Need(libraries.TryGetValue(pin.Name,out sha) && sha == pin.Sha256,pin.Name + ": STREAMLINE's SHA-256");
            Need(pin.Size > 0 && Regex.IsMatch(pin.Thumbprint,"^[0-9A-F]{40}$") && pin.Subject.StartsWith("CN=NVIDIA Corporation,",StringComparison.Ordinal),pin.Name + ": size, thumbprint, NVIDIA's subject");
        }
        var warp = NvidiaFiles.Of(NvidiaFiles.FrameWarp);
        Need(warp.Size == 931952 && warp.Sha256 == "4cd075c1602458f731480db39c8c84965fb15c36e77c5ecc3304a6c199a893d2" && warp.Thumbprint == NvidiaFiles.NgxThumbprint,
            "Frame Warp's runtime as the release chain admits it");
        foreach (string file in new[]{"NvidiaFiles.cs","ShellNvidiaFiles.cs"})
            Need(File.ReadAllText(Path.Combine(repo,"src","launcher",file)).IndexOf("http",StringComparison.OrdinalIgnoreCase) < 0,file + " names no address");
        Console.WriteLine("nvidiaFiles: the table is STREAMLINE's nine libraries (" + Path.Combine(repo,"scripts","package_windows.py") + "), sizes, thumbprints, no address");

        string dir = Directory.CreateDirectory(Path.Combine(root,"nvidia-files")).FullName;
        string path = Path.Combine(dir,NvidiaFiles.FrameWarp);
        var bytes = new byte[8192];
        new Random(75).NextBytes(bytes);
        File.WriteAllBytes(path,bytes);
        var own = new NvidiaFiles.Pin(NvidiaFiles.FrameWarp,bytes.Length,Sha(path),NvidiaFiles.NgxSubject,NvidiaFiles.NgxThumbprint);
        Func<string,Authenticode.SignedBy> nvidia = f => new Authenticode.SignedBy(NvidiaFiles.NgxSubject,NvidiaFiles.NgxThumbprint);
        Func<string,Authenticode.SignedBy> microsoft = f => new Authenticode.SignedBy("CN=Microsoft Windows, O=Microsoft Corporation, L=Redmond, S=Washington, C=US",
            "71F53A26BB1625E466727183409A30D03D7923DF");
        Func<string,Authenticode.SignedBy> renamed = f => new Authenticode.SignedBy(NvidiaFiles.NgxSubject,"0000000000000000000000000000000000000000");
        Func<string,Authenticode.SignedBy> none = f => null;
        Need(NvidiaFiles.Check(own,Path.Combine(dir,"absent.dll"),nvidia) == NvidiaFiles.State.Missing,"a file not there: missing");
        Need(NvidiaFiles.Check(own,path,nvidia) == NvidiaFiles.State.Verified,"the shipped bytes and the pinned certificate: verified");
        bytes[4000] ^= 0x01;
        File.WriteAllBytes(path,bytes);
        var changed = NvidiaFiles.Check(own,path,nvidia);
        Need(changed == NvidiaFiles.State.Modified,"one byte changed, the signature still read as NVIDIA's: modified (" + changed + ")");
        Need(NvidiaFiles.Check(own,path,none) == NvidiaFiles.State.Modified,"one byte changed, its signature broken: modified");
        Need(NvidiaFiles.Check(own,path,microsoft) == NvidiaFiles.State.SignatureInvalid,"another publisher's file under NVIDIA's name: signature invalid");
        bytes[4000] ^= 0x01;
        File.WriteAllBytes(path,bytes);
        Need(NvidiaFiles.Check(own,path,nvidia) == NvidiaFiles.State.Verified,"the byte back: verified");
        Need(NvidiaFiles.Check(own,path,microsoft) == NvidiaFiles.State.SignatureInvalid,"signed by another publisher, whatever the bytes: signature invalid");
        Need(NvidiaFiles.Check(own,path,none) == NvidiaFiles.State.SignatureInvalid,"the shipped bytes without a valid signature: signature invalid");
        Need(NvidiaFiles.Check(own,path,renamed) == NvidiaFiles.State.SignatureInvalid,"another certificate of NVIDIA's name: signature invalid");
        File.WriteAllBytes(path,bytes.Concat(new byte[]{0}).ToArray());
        Need(NvidiaFiles.Check(own,path,nvidia) == NvidiaFiles.State.Modified,"a byte more: modified");
        File.WriteAllBytes(path,bytes);
        Need(Authenticode.Certificate(path) == null,"Windows reads no signature in a file without one");
        Need(NvidiaFiles.Check(NvidiaFiles.Of(NvidiaFiles.FrameWarp),path,Authenticode.Certificate) == NvidiaFiles.State.Modified,"another file under the runtime's name, read by Windows: modified");
        var signedHere = new[]{
            Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles),"Git","cmd","git.exe"),
            Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFilesX86),"Microsoft","Edge","Application","msedge.exe"),
            Path.Combine(Environment.SystemDirectory,"MRT.exe") };
        string real = signedHere.FirstOrDefault(f => File.Exists(f) && Authenticode.Certificate(f) != null);
        if (real != null) {
            var signer = Authenticode.Certificate(real);
            Need(Regex.IsMatch(signer.Thumbprint,"^[0-9A-F]{40}$") && !String.IsNullOrEmpty(signer.Subject) && signer.Subject != NvidiaFiles.NgxSubject,"the thumbprint Windows gives");
            string copy = Path.Combine(Directory.CreateDirectory(Path.Combine(dir,"signed")).FullName,NvidiaFiles.FrameWarp);
            File.Copy(real,copy,true);
            var pinned = new NvidiaFiles.Pin(NvidiaFiles.FrameWarp,new FileInfo(copy).Length,Sha(copy),signer.Subject,signer.Thumbprint);
            Need(NvidiaFiles.Check(pinned,copy,Authenticode.Certificate) == NvidiaFiles.State.Verified,"a signed file and its own pin, read by Windows: verified");
            Need(NvidiaFiles.Check(NvidiaFiles.Of(NvidiaFiles.FrameWarp),copy,Authenticode.Certificate) == NvidiaFiles.State.SignatureInvalid,
                "another publisher's signed file under NVIDIA's name, read by Windows: signature invalid");
            var data = File.ReadAllBytes(copy);
            data[data.Length / 2] ^= 0x01;
            File.WriteAllBytes(copy,data);
            Need(NvidiaFiles.Check(pinned,copy,Authenticode.Certificate) == NvidiaFiles.State.Modified,"one byte changed in it, read by Windows: modified");
        }
        Console.WriteLine("nvidiaFiles: missing, verified, one byte changed and a byte more modified, another publisher and the shipped bytes unsigned signature invalid"
            + (real != null ? "; Windows' reading of " + Path.GetFileName(real) : "; no signed file on this PC for Windows' reading"));

        NvidiaFiles.Forget();
        string folder = Directory.CreateDirectory(Path.Combine(root,"nvidia-known")).FullName;
        string runtime = Path.Combine(folder,NvidiaFiles.FrameWarp);
        Need(NvidiaFiles.Known(folder,NvidiaFiles.FrameWarp) == NvidiaFiles.State.Missing,"known: missing at once");
        File.WriteAllBytes(runtime,bytes);
        var said = new ManualResetEventSlim();
        Action raised = () => said.Set();
        NvidiaFiles.Changed += raised;
        try {
            Need(NvidiaFiles.Known(folder,NvidiaFiles.FrameWarp) == NvidiaFiles.State.Unknown,"known: not checked yet");
            Need(said.Wait(60000),"known: the check on a worker thread ends and says so");
            Need(NvidiaFiles.Known(folder,NvidiaFiles.FrameWarp) == NvidiaFiles.State.Modified,"known: the answer kept");
            said.Reset();
            File.SetLastWriteTimeUtc(runtime,File.GetLastWriteTimeUtc(runtime).AddMinutes(-5));
            Need(NvidiaFiles.Known(folder,NvidiaFiles.FrameWarp) == NvidiaFiles.State.Unknown && said.Wait(60000)
                && NvidiaFiles.Known(folder,NvidiaFiles.FrameWarp) == NvidiaFiles.State.Modified,"known: checked again once its time of writing changes");
            File.Delete(runtime);
            Need(NvidiaFiles.Known(folder,NvidiaFiles.FrameWarp) == NvidiaFiles.State.Missing,"known: missing again at once");
        } finally { NvidiaFiles.Changed -= raised; }
        try {
            Environment.SetEnvironmentVariable(NvidiaFiles.Switch,"0");
            Need(!NvidiaFiles.Enabled && NvidiaFiles.Known(folder,NvidiaFiles.FrameWarp) == NvidiaFiles.State.Unknown,"KELVAROQ_NVIDIA_FILE_CHECK=0: nothing known");
            NvidiaFiles.Imposed[NvidiaFiles.FrameWarp] = NvidiaFiles.State.Modified;
            Need(NvidiaFiles.Known(folder,NvidiaFiles.FrameWarp) == NvidiaFiles.State.Unknown,"KELVAROQ_NVIDIA_FILE_CHECK=0: an imposed state neither");
        } finally { Environment.SetEnvironmentVariable(NvidiaFiles.Switch,null); NvidiaFiles.Forget(); }
        Console.WriteLine("nvidiaFiles: kept while the size and the time hold, checked again after, missing at once; nothing with the switch at 0");

        var keys = new[]{"nvidiaFileMissing","nvidiaFileChanged","nvidiaFileUnsigned","frameWarpNoDlss","frameWarpRefused","fgWhyNoCameraHook","repair","engineDamagedTitle"};
        Func<string,Dictionary<string,object>> caps = word => Files.Json.Deserialize<Dictionary<string,object>>(
            "{\"frame_warp\":{\"available\":false,\"reason_id\":" + (word == null ? "null" : "\"" + word + "\"") + ",\"version\":null}}");
        Need(ConfigReasons.WarpWordList.SequenceEqual(new[]{"no_ngx","no_camera","no_runtime","unsigned","unknown_build","refused"}),"the engine's six words");
        foreach (string code in InterfaceLanguages.Bundled) {
            var l = new Locale(code);
            Need(l.Code == code,code + ": the launcher in its language");
            foreach (string key in keys) Need(l.Strings.ContainsKey(key) && !String.IsNullOrWhiteSpace(l.Strings[key]),code + ": " + key);
            var texts = new HashSet<string>();
            foreach (string word in ConfigReasons.WarpWordList) {
                bool repair;
                var sentence = ConfigReasons.FrameWarp(caps(word),out repair);
                Need(sentence != null,code + " " + word + ": a sentence");
                string text = sentence.Text(l);
                Need(text.Trim().Length > 0 && !text.Contains("{") && texts.Add(text),code + " " + word + ": its own sentence (" + text + ")");
                Need(repair == ConfigReasons.WarpRepaired.Contains(word) && (!repair || text.Contains(NvidiaFiles.FrameWarp)),code + " " + word + ": Repair for the runtime's file alone");
            }
            foreach (NvidiaFiles.State state in new[]{NvidiaFiles.State.Missing,NvidiaFiles.State.Modified,NvidiaFiles.State.SignatureInvalid})
                Need(l.T(NvidiaFiles.SentenceKey(state),NvidiaFiles.Dlss).Contains(NvidiaFiles.Dlss),code + " " + state + ": the file named");
        }
        bool none2;
        Need(ConfigReasons.FrameWarp(null,out none2) == null && ConfigReasons.FrameWarp(new Dictionary<string,object>(),out none2) == null
            && ConfigReasons.FrameWarp(caps("a_new_word"),out none2) == null && ConfigReasons.FrameWarp(caps(null),out none2) == null
            && ConfigReasons.FrameWarp(Files.Json.Deserialize<Dictionary<string,object>>("{\"frame_warp\":{\"available\":true,\"reason_id\":null,\"version\":\"310.7.0.0\"}}"),out none2) == null
            && !none2,"nothing where it ran, without the block, for a word unknown here");
        Need(NvidiaFiles.SentenceKey(NvidiaFiles.State.Verified) == null && NvidiaFiles.SentenceKey(NvidiaFiles.State.Unknown) == null,"verified or not checked: nothing said");
        Console.WriteLine("nvidiaFiles: capabilities.json's frame_warp, six words in nine languages, Repair for no_runtime, unsigned and unknown_build alone");
    }
}

internal sealed partial class Shell {
    internal static void NvidiaFilesWindowChecks(string root,string home) {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("nvidiaFiles: " + what); };
        UiContext();
        Motion.Still = true;
        NvidiaFiles.Forget();
        try {
            foreach (string code in new[]{"en","fr"}) {
                var p = new Preferences { onboarded = true, language = code };
                var shell = new Shell(home,p,true);
                need(shell.locale.Code == code,code + ": the window in its language");
                Action<GraphicsSettings,Dictionary<string,object>> build = (g,caps) => {
                    shell.hardware = Hardware.Sample(); shell.demoCapabilities = caps;
                    shell.hardware.gpus[0].name = "NVIDIA GeForce RTX 4070"; shell.hardware.gpus[0].vendor = 0x10de; shell.hardware.gpus[0].device = null;
                    shell.demoGraphics = g;
                    shell.current = p.library[0]; shell.page = "details"; shell.detailsTab = "settings"; shell.gamePage = 1;
                    shell.lastPageFailure = null;
                    shell.RenderPage(false);
                    need(shell.lastPageFailure == null,code + ": the page built" + (shell.lastPageFailure == null ? "" : " (" + shell.lastPageFailure.Message + ")"));
                };
                Func<bool,GraphicsSettings> warpOn = on => {
                    var g = GraphicsSettings.Defaults(); g.FrameWarp = on; return g;
                };
                Func<string,Dictionary<string,object>> said = word => Files.Json.Deserialize<Dictionary<string,object>>(
                    "{\"format\":\"kelvaroq-capabilities\",\"version\":1,\"frame_warp\":{\"available\":false,\"reason_id\":\"" + word + "\",\"version\":null}}");
                string warpName = shell.M("menu.frame_warp"), repair = shell.T("repair");
                Func<OptRow> warpRow = () => RowNamed(shell,warpName);
                Func<CheckBox> toggle = () => Logical(warpRow()).OfType<CheckBox>().Single();
                Func<OptRow,bool> repairs = row => Logical(row).OfType<Button>().Any(b => NameOf(b) == repair);
                string changedLine = shell.T("nvidiaFileChanged",NvidiaFiles.FrameWarp), missingLine = shell.T("nvidiaFileMissing",NvidiaFiles.FrameWarp);

                NvidiaFiles.Imposed[NvidiaFiles.FrameWarp] = NvidiaFiles.State.Modified;
                build(warpOn(true),null);
                need(warpRow() != null && !toggle().IsEnabled && toggle().IsChecked == false,code + ": the runtime modified: the switch locked at Off");
                need(RowSays(warpRow(),changedLine) && repairs(warpRow()),code + ": its line and Repair under it");
                NvidiaFiles.Imposed[NvidiaFiles.FrameWarp] = NvidiaFiles.State.Missing;
                build(warpOn(false),null);
                need(!toggle().IsEnabled && RowSays(warpRow(),missingLine) && repairs(warpRow()),code + ": the runtime missing: locked, its line, Repair");
                NvidiaFiles.Imposed.Clear();
                build(warpOn(true),null);
                need(toggle().IsEnabled && toggle().IsChecked == true && !repairs(warpRow()) && !RowSays(warpRow(),changedLine),code + ": verified: free, nothing said");

                NvidiaFiles.Imposed[NvidiaFiles.FrameWarp] = NvidiaFiles.State.Unknown;
                build(warpOn(true),said("no_runtime"));
                need(toggle().IsEnabled && RowSays(warpRow(),missingLine) && repairs(warpRow()),code + ": no_runtime at the last game: its line and Repair, the switch free");
                NvidiaFiles.Imposed.Clear();
                build(warpOn(true),said("no_runtime"));
                need(!RowSays(warpRow(),missingLine) && !repairs(warpRow()),code + ": the runtime verified here since: nothing");
                build(warpOn(true),said("refused"));
                need(RowSays(warpRow(),shell.T("frameWarpRefused")) && !repairs(warpRow()),code + ": refused: its line alone");
                build(warpOn(false),said("refused"));
                need(!RowSays(warpRow(),shell.T("frameWarpRefused")),code + ": the switch off: nothing of the last game");

                var rr = GraphicsSettings.Defaults(); rr.Upscaler = "dlss"; rr.DlssMode = "quality"; rr.RayTracingMode = "dxr"; rr.RayReconstruction = true;
                string rrName = shell.M("menu.dlss_rr");
                NvidiaFiles.Imposed[NvidiaFiles.RayReconstruction] = NvidiaFiles.State.SignatureInvalid;
                build(rr,null);
                need(RowNamed(shell,rrName) != null,code + ": Ray Reconstruction's row");
                need(RowSays(RowNamed(shell,rrName),shell.T("nvidiaFileUnsigned",NvidiaFiles.RayReconstruction)) && repairs(RowNamed(shell,rrName)),code + ": the model's signature invalid: its line and Repair");
                NvidiaFiles.Imposed[NvidiaFiles.RayReconstruction] = NvidiaFiles.State.Missing;
                build(rr,null);
                need(RowSays(RowNamed(shell,rrName),shell.M("menu.dlss_rr.why.model_missing")) && repairs(RowNamed(shell,rrName)),code + ": the model missing: the menu's line and Repair");
                NvidiaFiles.Imposed.Clear();
                build(rr,null);
                need(!repairs(RowNamed(shell,rrName)),code + ": the model verified: no Repair");

                try {
                    Environment.SetEnvironmentVariable(NvidiaFiles.Switch,"0");
                    NvidiaFiles.Imposed[NvidiaFiles.FrameWarp] = NvidiaFiles.State.Modified;
                    NvidiaFiles.Imposed[NvidiaFiles.RayReconstruction] = NvidiaFiles.State.Missing;
                    build(warpOn(true),said("no_runtime"));
                    need(toggle().IsEnabled && toggle().IsChecked == true && !repairs(warpRow()) && !RowSays(warpRow(),changedLine) && !RowSays(warpRow(),missingLine),
                        code + ": KELVAROQ_NVIDIA_FILE_CHECK=0: Frame Warp's row as before");
                    build(rr,null);
                    need(!repairs(RowNamed(shell,rrName)) && !RowSays(RowNamed(shell,rrName),shell.M("menu.dlss_rr.why.model_missing")),code + ": KELVAROQ_NVIDIA_FILE_CHECK=0: Ray Reconstruction's row as before");
                } finally { Environment.SetEnvironmentVariable(NvidiaFiles.Switch,null); NvidiaFiles.Imposed.Clear(); }
            }
        } finally { NvidiaFiles.Forget(); }
        Console.WriteLine("nvidiaFiles: the window, English and French: Frame Warp locked with the runtime's line and Repair, the last game's words, Ray Reconstruction's model, the switch at 0 as before");
    }
}
}
