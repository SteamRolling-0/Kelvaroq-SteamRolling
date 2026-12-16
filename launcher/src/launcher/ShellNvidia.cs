// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Text;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    static string NvTool { get { string p = Path.Combine(Product.Base,"kelvaroq-nvprofile.exe"); return File.Exists(p) ? p : null; } }
    bool NvidiaPc { get { var g = hardware == null ? null : hardware.Preferred; return demo || g != null && g.vendor == 0x10de; } }
    internal sealed class NvRun { internal int Code; internal string Output; }
    internal static string NvFingerprint(IEnumerable<GameEntry> games) {
        var names = games.Select(g => NvProfileTable.AppName(g.path)).Where(n => n != null).Select(n => n.ToLowerInvariant()).Distinct().OrderBy(n => n,StringComparer.Ordinal);
        return String.Join(";",names) + "|" + String.Join(";",NvProfile.Recommended.Select(s => s.Text));
    }
    internal static string NvArguments(string command,IEnumerable<GameEntry> games) { return NvArguments(command,games,false,null); }
    internal static string NvArguments(string command,IEnumerable<GameEntry> games,bool take) { return NvArguments(command,games,take,null); }
    internal static string NvArguments(string command,IEnumerable<GameEntry> games,bool take,string global) {
        var line = new StringBuilder(command);
        if (command == "apply")
            foreach (var name in (games ?? new GameEntry[0]).Select(g => NvProfileTable.AppName(g.path)).Where(n => n != null).Distinct(StringComparer.OrdinalIgnoreCase))
                line.Append(" --exe \"").Append(name).Append('"');
        if (command == "apply" && take) line.Append(" --take");
        if (command == "apply" && NvProfile.Heap != NvProfileTable.HeapOne) line.Append(" --heap 0x").Append(NvProfile.Heap.ToString("X8",System.Globalization.CultureInfo.InvariantCulture));
        if (global != null && (command == "apply" || command == "global")) line.Append(' ').Append(NvGlobalCache.Option).Append(' ').Append(global);
        if (command != "show") line.Append(" --elevate");
        return line.ToString();
    }
    string NvGlobalRaise { get { return NvGlobalRaiseFor(prefs.nvGlobalCache,NvidiaPc); } }
    internal static string NvGlobalRaiseFor(bool on,bool nvidia) { return on && nvidia ? NvGlobalCache.RaiseOrder : null; }
    static NvRun RunNvTool(string arguments) {
        if (Product.TestHeadless) return new NvRun { Code = -1, Output = "" };
        var start = new ProcessStartInfo(NvTool,arguments) { UseShellExecute = false, CreateNoWindow = true,
            RedirectStandardOutput = true, RedirectStandardError = true, StandardOutputEncoding = Encoding.UTF8, StandardErrorEncoding = Encoding.UTF8,
            WorkingDirectory = Product.Base };
        Product.Isolate(start);
        Process p;
        try { p = Process.Start(start); }
        catch (System.ComponentModel.Win32Exception e) { throw new Problem("nvToolFailed",Product.Shown(NvTool),e.Message); }
        using (p) {
            var error = p.StandardError.ReadToEndAsync();
            var output = p.StandardOutput.ReadToEndAsync();
            if (!p.WaitForExit(180000)) {
                try { p.Kill(); } catch (InvalidOperationException) {} catch (System.ComponentModel.Win32Exception) {}
                throw new Problem("nvToolTimeout");
            }
            p.WaitForExit();
            return new NvRun { Code = p.ExitCode, Output = (output.Result + error.Result).Trim() };
        }
    }
    bool NvWatch { get { return !demo && prefs.nvProfile && NvidiaPc && NvTool != null && Product.Enabled("KELVAROQ_LAUNCHER_NVPROFILE"); } }
    internal static string NvPlan(string verdict,string applied,string fingerprint,bool take) { return NvPlan(verdict,applied,fingerprint,take,false); }
    internal static string NvPlan(string verdict,string applied,string fingerprint,bool take,bool globalLow) {
        bool declined = applied == "declined:" + fingerprint;
        switch (verdict) {
            case "ok": case "unread": return (applied != fingerprint || globalLow) && !declined ? "apply" : "none";
            case "elsewhere": return take ? "take" : "elsewhere";
            default: return declined ? "warn" : "apply";
        }
    }
    volatile NvRead nvRead;
    volatile string nvAction;
    volatile bool nvTake;
    bool nvTakeAsked, nvWarned;
    string NvBeforeLaunch() {
        string fingerprint = NvFingerprint(prefs.library);
        string failure;
        NvRun shown = NvTry("show",out failure);
        if (shown != null && shown.Code == 2) { NvLog("NVIDIA profile: no NVIDIA driver answered, nothing checked"); nvAction = "unavailable"; return null; }
        NvRead read = shown != null && shown.Code == 0 ? NvRead.Parse(shown.Output) : null;
        string global = read != null ? NvReport.GlobalOf(shown.Output) : null;
        if (read != null) {
            read.At = DateTime.UtcNow; nvRead = read;
            if (global != null) nvGlobal = global;
        }
        string verdict = read == null ? "unread" : read.Verdict(NvProfile.Recommended);
        string raise = NvGlobalRaise;
        bool globalLow = raise != null && NvGlobalCache.Below(global);
        string plan = NvPlan(verdict,prefs.nvProfileApplied,fingerprint,nvTake,globalLow);
        NvLog("NVIDIA profile checked before the game: " + NvVerdictLine(verdict,read,shown,failure) + (globalLow ? ", the driver's shader cache " + global + " under 10 GB" : "")
            + "; " + (plan == "none" ? "nothing to do"
            : plan == "warn" ? "administrator rights were refused before, not asked again" : plan == "elsewhere" ? "left there, the player did not agree to take it back"
            : plan == "take" ? "applied again, the engine taken back with the player's consent" : "applied again"));
        if (plan == "none") { nvAction = "none"; return null; }
        if (plan == "warn") { nvAction = "declined-before"; NvWarn(T("nvCheckWarn",NvRepairPath)); return null; }
        if (plan == "elsewhere") { nvAction = "left-elsewhere"; if (!nvTakeAsked) NvWarn(T("nvElsewhere",read.Holder)); return null; }
        NvRun run = NvTry(NvArguments("apply",prefs.library,plan == "take",raise),out failure);
        if (run == null) { nvAction = "failed"; NvLog("NVIDIA profile apply not run: " + failure); return null; }
        NvLog("NVIDIA profile apply exit " + run.Code + NvExitWords(run.Code));
        var answered = run;
        Dispatcher.BeginInvoke(new Action(delegate { Guard(delegate { if (NvGlobalNoted(answered)) Persist(); }); }));
        var after = NvRead.Parse(run.Output);
        if (after != null && (run.Code == 0 || run.Code == NvProfile.ElsewhereCode)) { after.At = DateTime.UtcNow; nvRead = after; }
        if (run.Code == 0) { nvAction = plan == "take" ? "taken" : "applied"; nvTake = false; return fingerprint; }
        if (run.Code == 3) {
            nvAction = "declined";
            if (!(verdict == "ok" && prefs.nvProfileApplied == fingerprint && globalLow)) NvWarn(T("nvCheckWarn",NvRepairPath));
            return "declined:" + fingerprint;
        }
        if (run.Code == NvProfile.ElsewhereCode) {
            nvAction = "elsewhere";
            NvWarn(T("nvElsewhere",after != null && after.Holder != null ? after.Holder : "?"));
            return "";
        }
        nvAction = run.Code == 2 ? "unavailable" : "failed";
        return null;
    }
    string NvRepairPath { get { return T("settings") + " › " + T("section_hardware") + " › " + T("nvRepair"); } }
    static NvRun NvTry(string arguments,out string failure) {
        failure = null;
        try { return RunNvTool(arguments); }
        catch (Exception e) {
            if (!(e is Problem || e is IOException || e is InvalidOperationException || e is System.ComponentModel.Win32Exception)) throw;
            failure = e.GetType().Name + ": " + e.Message;
            return null;
        }
    }
    void NvLog(string line) { if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,line); }
    void NvWarn(string line) {
        if (nvWarned) return;
        nvWarned = true;
        Dispatcher.BeginInvoke(new Action(delegate { Guard(delegate { Toast(line,null,"info"); }); }));
    }
    static string NvExitWords(int code) {
        return code == 0 ? "" : code == 2 ? " (no NVIDIA driver)" : code == 3 ? " (administrator rights refused)"
            : code == NvProfile.ElsewhereCode ? " (the engine stays in another profile)" : " (failed)";
    }
    static string NvVerdictLine(string verdict,NvRead read,NvRun shown,string failure) {
        if (read == null) return "not read (" + (shown != null ? "show exit " + shown.Code : failure ?? "no answer") + ")";
        string words = verdict == "ok" ? "in place" : verdict == "missing" ? "no Kelvaroq profile in the driver" : verdict == "engine" ? "the engine is not in the profile"
            : verdict == "elsewhere" ? "the engine is in another profile" : "a recommended setting differs";
        return words + " (" + String.Join(", ",NvProfile.Recommended.Select(s => s.Key + " " + read.Value(s) + (read.Value(s) == NvRead.Hexed(s,s.Value) ? "" : " for " + NvRead.Hexed(s,s.Value)))) + ")";
    }
    bool NvGate(GameEntry g,bool playNow,BenchRun run) {
        var read = nvRead;
        if (demo || nvTakeAsked || CliRun != null || !NvWatch || read == null || read.Verdict(NvProfile.Recommended) != "elsewhere") return false;
        nvTakeAsked = true;
        Ask(T("nvTakeTitle"),T("nvTakeBody",read.Holder),T("nvTake"),delegate {
            nvTake = true; NvLog("NVIDIA profile: the player agreed to take the engine back from another profile");
            Launch(g,playNow,run);
        },false,delegate {
            NvLog("NVIDIA profile: the player left the engine in another profile");
            Launch(g,playNow,run);
        },T("nvLeave"));
        return true;
    }

    volatile string nvGlobal;
    bool nvGlobalAsked;
    void NvReadGlobal() {
        if (demo || nvGlobalAsked || !NvidiaPc || NvTool == null || Product.TestHeadless) return;
        nvGlobalAsked = true;
        Task.Run(() => {
            try {
                var run = RunNvTool("show");
                if (run.Code != 0) return;
                nvGlobal = NvReport.GlobalOf(run.Output);
                var read = NvRead.Parse(run.Output);
                if (read != null && nvRead == null) { read.At = DateTime.UtcNow; nvRead = read; }
                Dispatcher.BeginInvoke(new Action(delegate { Guard(delegate { if (!Locked && (page == "settings" || page == "setup")) RenderPage(false); }); }));
            }
            catch (Exception e) { if (!(e is Problem || e is IOException || e is InvalidOperationException || e is System.ComponentModel.Win32Exception)) throw; }
        });
    }
    void NvRecord(NvRun run,string fingerprint) {
        if (run == null) return;
        if (run.Code == 0) prefs.nvProfileApplied = fingerprint;
        else if (run.Code == 3) prefs.nvProfileApplied = "declined:" + fingerprint;
        else if (run.Code == NvProfile.ElsewhereCode) prefs.nvProfileApplied = null;
        var read = NvRead.Parse(run.Output);
        if (read != null && (run.Code == 0 || run.Code == NvProfile.ElsewhereCode)) { read.At = DateTime.UtcNow; nvRead = read; }
        NvGlobalNoted(run);
    }

    internal static string NvGlobalKept(string kept,int code,string output) {
        if (code != 0 && code != NvProfile.ElsewhereCode) return kept;
        string action = NvReport.LineOf(output,NvReport.GlobalActionWord), previous = NvReport.LineOf(output,NvReport.GlobalPreviousWord);
        if (action == "raised" && NvGlobalCache.Valid(previous)) return previous;
        if (action == "restored" || action == "kept") return null;
        return kept;
    }
    bool NvGlobalNoted(NvRun run) {
        if (run == null || (run.Code != 0 && run.Code != NvProfile.ElsewhereCode)) return false;
        string after = NvReport.GlobalOf(run.Output), action = NvReport.LineOf(run.Output,NvReport.GlobalActionWord);
        if (after != null) nvGlobal = after;
        if (action != null) NvLog("Driver shader cache for every program: " + action + (after != null ? ", now " + after : "")
            + (action == "raised" ? ", before " + NvReport.LineOf(run.Output,NvReport.GlobalPreviousWord) : ""));
        string kept = NvGlobalKept(prefs.nvGlobalCachePrevious,run.Code,run.Output);
        if (kept == prefs.nvGlobalCachePrevious) return false;
        prefs.nvGlobalCachePrevious = kept;
        return true;
    }
    string NvGlobalShown(string text) {
        ulong? value;
        if (!NvGlobalCache.TryValue(text,out value)) return T("unknown");
        return !value.HasValue ? T("nvGlobalDefault") : value.Value == NvGlobalCache.Unlimited ? T("nvGlobalUnlimited") : Size((long)value.Value << 20);
    }
    string NvGlobalSwitchPath { get { return T("settings") + " › " + T("section_hardware") + " › " + T("nvGlobalCache"); } }
    string nvGlobalStatus;
    void NvGlobalSwitch(bool on) {
        prefs.nvGlobalCache = on; Persist();
        if (demo || NvTool == null) return;
        string previous = prefs.nvGlobalCachePrevious;
        if (!on && previous == null) { NvLog("Driver shader cache switch off: nothing raised by Kelvaroq, nothing given back"); return; }
        string order = on ? NvGlobalCache.RaiseOrder : NvGlobalCache.RestoreOrder(previous);
        NvRun run = null;
        bool done = false;
        Work(() => Task.Run(delegate { run = RunNvTool(NvArguments("global",null,false,order)); }),null,delegate {
            if (run == null) return;
            NvLog("Driver shader cache switch " + (on ? "on" : "off") + ": global exit " + run.Code + NvExitWords(run.Code));
            NvGlobalNoted(run);
            Persist();
            done = run.Code == 0 && NvReport.LineOf(run.Output,NvReport.GlobalActionWord) != "failed";
            nvGlobalStatus = done ? T("nvGlobalNow",NvGlobalShown(nvGlobal)) : run.Code == 3 ? T("nvGlobalDeclined") : run.Code == 2 ? T("nvUnavailable")
                : T("nvGlobalFailed",run.Output);
        },delegate {
            if (run != null) Toast(T("nvGlobalCache"),nvGlobalStatus,done ? "success" : "error");
        });
    }

    string nvStatus;
    void NvHeapSettle() {
        var gpu = hardware == null ? null : hardware.Preferred;
        NvProfile.Heap = NvHeap.Value(prefs.nvHeap,gpu != null && gpu.vendor == 0x10de && gpu.vram > 0 ? gpu.vram : (long?)null);
    }
    void NvCard(Panel panel) {
        if (!NvidiaPc || (NvTool == null && !demo)) return;
        var names = String.Join(", ",NvProfile.Recommended.Select(s => T("nvset_" + s.Key.Replace('-','_'),(s.Key == "shader-heap" ? s.Value >> 30 : s.Value / 1024).ToString())));
        var card = Card(panel,T("nvProfile"),T("nvProfileHint",names));
        string fingerprint = NvFingerprint(prefs.library);
        var read = demo ? null : nvRead;
        string verdict = read == null || !prefs.nvProfile ? null : read.Verdict(NvProfile.Recommended);
        string state = nvStatus ?? (verdict == "elsewhere" ? T("nvElsewhere",read.Holder) : verdict != null && verdict != "ok" ? T("nvMissing")
            : T(prefs.nvProfileApplied == fingerprint ? "nvApplied" : prefs.nvProfileApplied == "declined:" + fingerprint ? "nvDeclined" : prefs.nvProfile ? "nvPending" : "nvOff"));
        Row(card,T("nvHeap"),T("nvHeapHint"),Segmented(T("nvHeap"),new[]{T("automatic"),T("nvHeapGiB","1"),T("nvHeapGiB","2")},Array.IndexOf(NvHeap.Choices,NvHeap.Valid(prefs.nvHeap)),i => {
            prefs.nvHeap = NvHeap.Choices[i]; NvHeapSettle(); Persist();
        }));
        Row(card,T("nvProfileKeep"),state,Switch(T("nvProfileKeep"),prefs.nvProfile,!working,on => {
            prefs.nvProfile = on; Persist();
            NvChange(on ? "apply" : "remove");
        }));
        string global = demo ? NvGlobalCache.Text(NvGlobalCache.Wanted) : nvGlobal;
        Row(card,T("nvGlobalCache"),global == null ? null : T("nvGlobalNow",NvGlobalShown(global)),Switch(T("nvGlobalCache"),prefs.nvGlobalCache,!working,NvGlobalSwitch));
        var actions = Actions(card,6);
        Add(actions,Btn(T("nvApplyNow"),delegate { NvChange("apply"); },"Button","")).IsEnabled = !demo;
        Add(actions,Btn(T("nvRemove"),delegate { NvChange("remove"); },"Ghost","")).IsEnabled = !demo;
        var repair = Add(actions,Btn(T("nvRepair"),delegate { Repair(); },"Button",GlyphOf(0xE90F)));
        repair.ToolTip = T("nvRepairHint");
        WhilePlaying(repair);
        nvRepairButton = repair;
        var guide = DocsButton("nvidia-profile");
        if (guide != null) Add(actions,guide);
    }
    FrameworkElement nvRepairButton;
    void NvChange(string command) {
        if (demo || NvTool == null) return;
        string fingerprint = NvFingerprint(prefs.library);
        NvRun run = null;
        string arguments = NvArguments(command,prefs.library,false,command == "apply" ? NvGlobalRaise : null);
        Work(() => Task.Run(delegate { run = RunNvTool(arguments); }),null,delegate {
            if (run == null) return;
            if (command == "apply") NvRecord(run,fingerprint);
            else if (run.Code == 0) { prefs.nvProfileApplied = null; nvRead = null; }
            Persist();
            var read = NvRead.Parse(run.Output);
            nvStatus = run.Code == 0 ? T(command == "apply" ? "nvApplied" : "nvRemoved") : run.Code == 3 ? T("nvDeclined") : run.Code == 2 ? T("nvUnavailable")
                : run.Code == NvProfile.ElsewhereCode && command == "apply" ? T("nvElsewhere",read != null && read.Holder != null ? read.Holder : "?") : T("nvFailed",run.Output);
        },delegate {
            if (run != null && run.Code != 0) Toast(T("nvProfile"),nvStatus,"error");
            else if (run != null) Toast(T("done"),nvStatus,"success");
        });
    }
}
}
