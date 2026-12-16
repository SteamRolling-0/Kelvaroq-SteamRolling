// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    readonly Dictionary<string,Exception> copyIssues = new Dictionary<string,Exception>(Files.Names);
    int gamesTaken;
    bool libraryTidied;

    internal Exception CopyIssue(GameEntry g) {
        Exception issue;
        return GameFolder.Enabled && !demo && g != null && !String.IsNullOrEmpty(g.path) && copyIssues.TryGetValue(g.path,out issue) ? issue : null;
    }
    internal Exception CheckCopy(GameEntry g) {
        if (!GameFolder.Enabled || demo || g == null || String.IsNullOrEmpty(g.path)) return null;
        Exception issue = null;
        try { Installation.Select(g.path); }
        catch (Exception e) { if (!GameFolder.Expected(e)) throw; issue = e; }
        if (issue == null) copyIssues.Remove(g.path); else copyIssues[g.path] = issue;
        return issue;
    }
    void CopyChecked(string path,Exception issue) {
        if (!GameFolder.Enabled || demo) return;
        bool had = copyIssues.ContainsKey(path);
        if (issue == null) copyIssues.Remove(path); else copyIssues[path] = issue;
        if (had != (issue != null) && !working && stage != null && (page == "library" || page == "warmup" || page == "details")) RenderPage(false);
    }
    bool CopyRefused(GameEntry g) {
        var issue = CheckCopy(g);
        if (issue == null) return false;
        warmQueue.Remove(g);
        Toast(T("copyUnrecognized"),g.Title + "\n" + locale.Error(issue),"error",Btn(T("chooseFolder"),AddGamesDialog,"Button",""));
        if (stage != null && (page == "warmup" || page == "library" || page == "details")) RenderPage(false);
        return true;
    }
    Button CopyChoice(GameEntry g) {
        var choose = Btn(T("chooseFolder"),AddGamesDialog,"Button","");
        choose.Padding = new Thickness(16,0,16,0);
        choose.IsEnabled = !working;
        AutomationProperties.SetName(choose,T("chooseFolder") + " " + g.Title);
        return choose;
    }
    GameEntry TakeStale(Installation game,GameEntry existing) {
        var stale = GameFolder.Stale(prefs,game.Image,existing);
        if (existing == null && stale.Count == 1 && stale[0] != warmGame) {
            existing = stale[0];
            string was = existing.path;
            art.Remove(was); copyIssues.Remove(was);
            existing.path = game.Image;
            try { existing.title = GamePackage.Read(game.Root).Title; } catch (Problem) {}
            if (Files.Names.Equals(prefs.executable,was)) prefs.executable = existing.path;
            gamesTaken++; libraryTidied = true;
        }
        foreach (var g in stale.Where(x => x != existing && x != warmGame && GameFolder.Unused(x))) {
            prefs.library.Remove(g); warmQueue.Remove(g);
            art.Remove(g.path); copyIssues.Remove(g.path);
            if (Files.Names.Equals(prefs.executable,g.path)) prefs.executable = existing != null ? existing.path : null;
            libraryTidied = true;
        }
        return existing;
    }
}
}
