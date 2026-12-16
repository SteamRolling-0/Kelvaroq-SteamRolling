// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Threading;

namespace Kelvaroq {
internal sealed partial class Shell {
    void JobBegin() {
        jobStarted = JobNow;
        Product.CleanEngineEnvironment = true;
        Cli.JobHome = home; Cli.JobId = AgentGate.Job;
        var g = CliGame(CliRun.Game);
        int steps = AgentGate.Planned != null ? AgentGate.Planned.Games.Count : 1;
        try {
            AgentStore.WriteCurrent(home,JobCurrent("running",g,0,steps));
            AgentStore.JobState(home,AgentGate.Job,new Dictionary<string,object> { {"job_id",AgentGate.Job}, {"state","running"}, {"command",CliRun.Command},
                {"game",g != null ? g.Title : null}, {"steps",steps}, {"started_utc",jobStarted.ToString("o",CultureInfo.InvariantCulture)}, {"code",null}, {"reason",null} });
        } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"AI agent: job " + AgentGate.Job + " (" + CliRun.Command + ", " + steps + " games)");
    }
    void JobEnd(int code) {
        string job = AgentGate.Job;
        string state = code == Cli.Ok ? "done" : code == Cli.Interrupted ? "interrupted" : "failed";
        try {
            AgentStore.JobState(home,job,new Dictionary<string,object> { {"job_id",job}, {"state",state}, {"command",CliRun.Command}, {"code",code}, {"reason",agentStopReason},
                {"started_utc",jobStarted.ToString("o",CultureInfo.InvariantCulture)}, {"ended_utc",JobNow.ToString("o",CultureInfo.InvariantCulture)} });
            AgentStore.ClearCurrent(home,job);
        } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
        AgentStore.Audit(home,"agent","job end",CliRun.Command,null,code,(JobNow - jobStarted).TotalSeconds,job);
        if (agentBanner != null) { agentBanner.Close(); agentBanner = null; }
        Cli.JobId = null;
        Product.CleanEngineEnvironment = false;
        string where = AgentGate.WindowPage ?? (agentReopen ? "library" : null);
        if (where != null && CliBenchProbe == null && !Product.TestHeadless) {
            try {
                string exe = System.Diagnostics.Process.GetCurrentProcess().MainModule.FileName;
                int pid = System.Diagnostics.Process.GetCurrentProcess().Id;
                using (System.Diagnostics.Process.Start(new System.Diagnostics.ProcessStartInfo(exe,"--after-agent " + where + " " + pid) { UseShellExecute = false, WorkingDirectory = Path.GetDirectoryName(exe) })) {}
            } catch (Exception e) { if (!(e is System.ComponentModel.Win32Exception || e is InvalidOperationException)) throw; }
        }
    }

    int CliApply(Cli.Request r) {
        string approved = r.ApprovedSettings;
        r.ApprovedSettings = null;
        if (approved == null) return Cli.Fail(Cli.Consent,"consent_refused","settings require approval for this request");
        var g = CliGame(r.Game);
        if (g == null) return Cli.Fail(Cli.NoGame,"not_found","no such game in the library: " + r.Game + " (see \"list\")");
        if (CliBusy()) return Cli.Fail(Cli.Busy,"engine_running","an engine runs: the game's settings change only while it is closed");
        string titleHome = TitleFolder(g);
        string file = GraphicsSettings.PathIn(titleHome);
        string backups = Path.Combine(AgentStore.Sub(home,AgentStore.Backups),TitleKey(g));
        string reason;
        if (Confined.Check(home,backups,out reason) == null) return Cli.Fail(Cli.Refused,reason,"agent\\backups is outside the Kelvaroq folder");
        var now = DateTime.UtcNow;
        string id = now.ToString("yyyyMMdd-HHmmss",CultureInfo.InvariantCulture);
        for (int n = 2; Confined.FileExists(home,Path.Combine(backups,id + ".json")); n++) id = now.ToString("yyyyMMdd-HHmmss",CultureInfo.InvariantCulture) + "-" + n.ToString(CultureInfo.InvariantCulture);
        using (var scratch = new Confined.Scratch(home)) {
            string work = scratch.Path;
            if (r.Sub == "apply") {
                int code;
                var p = CliProfile(r.Profile,out code);
                if (p == null) return code;
                if (approved != AgentGate.Seal(p)) return Cli.Fail(Cli.Consent,"consent_refused","the profile changed after the player allowed it");
                using (SettingsWriteLock.Hold(GraphicsSettings.FileName)) {
                    Dictionary<string,object> planned;
                    try {
                        string copy = Confined.Snapshot(home,file,work) ?? GraphicsSettings.PathIn(work);
                        var read = GraphicsSettings.LoadFile(copy);
                        if (!read.ReadOnly && (!read.Exists || !read.HasLanguage)) {
                            if (!read.Exists) read = GraphicsSettings.Defaults();
                            read.Language = Locale.Clean(prefs.language);
                            read.Save(work,"launcher");
                        }
                        var shown = p.Merge ? p : new Presets.Preset { Name = p.Name, File = p.File, Saved = p.Saved, Of = p.Of, Settings = p.Settings, Merge = true };
                        planned = Presets.Planned(GraphicsSettings.PathIn(work),shown,now);
                    } catch (Problem e) { return Cli.Fail(Cli.Refused,null,locale.Error(e)); }
                    catch (IOException e) { return SettingsUnreadable(e); }
                    if (!KeepSettings(file,backups,id)) return SettingsUnreadable(null);
                    try { Confined.WriteText(home,file,Files.Json.Serialize(planned)); } catch (IOException e) { return SettingsUnreadable(e); }
                }
                if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Command line: settings apply " + p.Name + " to " + g.Title + " (backup " + id + ")");
                Cli.Say("result",new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","settings"}, {"mode","apply"}, {"game",g.Title}, {"profile",p.Name}, {"backup",id} },
                    "Applied " + p.Name + " to " + g.Title + "; backup " + id + " (settings restore " + (prefs.library.IndexOf(g) + 1) + " --backup " + id + ")");
                return Cli.Ok;
            }
            var all = Confined.Entries(home,backups,"*.json",false).Select(Path.GetFileNameWithoutExtension).Where(AgentStore.IsBackup).OrderByDescending(x => x,StringComparer.Ordinal).ToList();
            string pick = r.Backup ?? all.FirstOrDefault();
            if (pick == null) return Cli.Fail(Cli.NoGame,"not_found","no backup of " + g.Title + "'s settings");
            if (!AgentStore.IsBackup(pick) || !all.Contains(pick)) return Cli.Fail(r.Backup != null && !AgentStore.IsBackup(r.Backup) ? Cli.Usage : Cli.NoGame,AgentStore.IsBackup(pick) ? "not_found" : "bad_id","no such backup: " + pick);
            string source = Path.Combine(backups,pick + ".json"), saved;
            try { saved = Confined.ReadText(home,source,Confined.MostSettings); } catch (Exception e) { if (!(e is InvalidDataException || Diagnostics.Unavailable(e))) throw; saved = null; }
            bool absent = saved != null && saved.Trim() == Absent;
            if (!absent && saved != null) {
                Confined.WriteText(home,GraphicsSettings.PathIn(work),saved);
                var read = GraphicsSettings.LoadFile(GraphicsSettings.PathIn(work));
                if (!read.Exists || read.ReadOnly) saved = null;
            }
            if (saved == null) return Cli.Fail(Cli.Refused,null,"the backup " + pick + " cannot be read back");
            if (approved != AgentGate.Seal(pick,saved)) return Cli.Fail(Cli.Consent,"consent_refused","the backup changed after the player allowed it");
            using (SettingsWriteLock.Hold(GraphicsSettings.FileName)) {
                if (!KeepSettings(file,backups,id)) return SettingsUnreadable(null);
                try { if (absent) Confined.Delete(home,file); else Confined.WriteText(home,file,saved); }
                catch (IOException e) { return SettingsUnreadable(e); }
            }
            Cli.Say("result",new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","settings"}, {"mode","restore"}, {"game",g.Title}, {"restored",pick}, {"backup",id} },
                "Restored " + g.Title + "'s settings from " + pick + "; the ones replaced kept as " + id);
            return Cli.Ok;
        }
    }
    const string Absent = "{\"format\":\"kelvaroq-settings-absent\"}";
    int SettingsUnreadable(Exception e) {
        return Cli.Fail(Cli.Refused,e != null && e.Message.StartsWith("too_large",StringComparison.Ordinal) ? "too_large" : "outside_root","the game's settings are not a plain file of the Kelvaroq folder");
    }
    bool KeepSettings(string file,string backups,string id) {
        string reason;
        using (var s = Confined.OpenRead(home,file,out reason)) {
            if (s == null && reason != "not_found") return false;
            string to = Path.Combine(backups,id + ".json");
            try {
                if (s == null) { Confined.WriteText(home,to,Absent); return true; }
                if (s.Length > Confined.MostSettings) return false;
                var bytes = new MemoryStream();
                s.CopyTo(bytes);
                Confined.WriteBytes(home,to,bytes.ToArray());
            } catch (IOException) { return false; }
        }
        return true;
    }
}
}
