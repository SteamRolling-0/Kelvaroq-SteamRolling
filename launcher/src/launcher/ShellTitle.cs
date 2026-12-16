// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Security.Cryptography;
using System.Text;

namespace Kelvaroq {
internal sealed partial class Shell {
    string detailsTab = "overview";

    internal static string TitleKey(GameEntry g) {
        string name = Path.GetFileName(g.path ?? "").ToLowerInvariant();
        using (var sha = SHA256.Create())
            return BitConverter.ToString(sha.ComputeHash(Encoding.UTF8.GetBytes(name))).Replace("-","").Substring(0,16).ToLowerInvariant();
    }
    string TitleFolder(GameEntry g) { return Path.Combine(home,"games",TitleKey(g)); }
    string TitleHome(GameEntry g) {
        string dir = TitleFolder(g);
        if (demo) return dir;
        bool fresh = false;
        try {
            Directory.CreateDirectory(dir);
            foreach (string name in new[]{ GraphicsSettings.FileName, OverlayKey.FileName }) {
                string own = Path.Combine(dir,name), shared = Path.Combine(home,name);
                if (File.Exists(own)) continue;
                if (name == GraphicsSettings.FileName) fresh = true;
                if (File.Exists(shared)) File.Copy(shared,own);
            }
            if (fresh) RecommendFresh(dir,g);
        } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
        return dir;
    }
    void RecommendFresh(string dir,GameEntry game) {
        var tuned = Tuned;
        if (tuned == null) return;
        string goal = GoalOf(game);
        var t = GraphicsGoal.For(tuned,goal);
        var g = GraphicsSettings.Ensure(dir,prefs.language,t);
        if (g.ReadOnly) return;
        g.RecommendPicture(t); g.SetRecommended(t);
        if (goal == GraphicsGoal.Performance) GraphicsGoal.ApplyFile(goal,g);
        try { g.Save(dir,"launcher"); } finally { SharedWritten(); }
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"New game settings in " + Path.GetFileName(dir) + ": this PC's recommended image (" + t.Upscaler + " " + t.DlssMode + ", ray tracing " + GraphicsSettings.RayTracingFor(t) + ")");
    }
    string SettingsHome { get { return current != null && !demo ? TitleHome(current) : home; } }
    string LatestHome {
        get {
            var last = prefs.library.Where(x => x.lastPlayed > 0).OrderByDescending(x => x.lastPlayed).FirstOrDefault();
            return last != null && !demo ? TitleFolder(last) : home;
        }
    }
    IEnumerable<string> AllSettingsHomes() {
        yield return home;
        string games = Path.Combine(home,"games");
        string[] dirs;
        try { dirs = Directory.Exists(games) ? Directory.GetDirectories(games) : new string[0]; }
        catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; dirs = new string[0]; }
        foreach (var dir in dirs) if (File.Exists(Path.Combine(dir,GraphicsSettings.FileName))) yield return dir;
    }
}
}
