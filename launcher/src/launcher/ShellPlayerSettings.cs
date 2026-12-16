// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal Dictionary<string,object> PlayerSettingsFor(GameEntry g) {
        if (demo) return null;
        string titleHome = g != null ? TitleHome(g) : home;
        var i = new PlayerSettings.Inputs { Prefs = prefs, Game = g, EngineFolder = Engine.Folder, CacheKey = CacheKey, NvGlobal = nvGlobal, NvRead = nvRead, NvAction = nvAction,
            Ram = hardware != null ? hardware.ram : (long?)null, Channel = Changelog.Fixed ?? (Preview ? "beta" : "stable"),
            NvState = prefs.nvProfileApplied == NvFingerprint(prefs.library) ? "applied" : prefs.nvProfileApplied == "declined:" + NvFingerprint(prefs.library) ? "declined"
                : prefs.nvProfile ? "pending" : "off",
            GraphicsFile = GraphicsSettings.PathIn(titleHome), OverlayFile = Path.Combine(titleHome,OverlayKey.FileName) };
        if (!File.Exists(i.OverlayFile)) i.OverlayFile = Path.Combine(home,OverlayKey.FileName);
        if (build != null) { i.EngineRevision = build.revision; i.EngineTree = build.patched_tree; }
        var env = new Dictionary<string,string>(StringComparer.OrdinalIgnoreCase);
        foreach (DictionaryEntry e in Environment.GetEnvironmentVariables()) env[(string)e.Key] = e.Value as string;
        if (g != null)
            try {
                var game = Installation.Select(g.path);
                i.GameRoot = game.Root;
                var start = new ProcessStartInfo();
                Product.Configure(start,game,prefs.For(g),locale,dark,CurrentHardware(),g.console);
                GraphicsSettings.Load(titleHome).Apply(start,GraphicsSettings.PathIn(titleHome));
                foreach (DictionaryEntry e in start.EnvironmentVariables) env[(string)e.Key] = e.Value as string;
            } catch (Exception e) { if (!(Diagnostics.Unavailable(e) || e is Problem || e is ArgumentException)) throw; }
        i.Environment = env;
        try { return PlayerSettings.Build(i); }
        catch (Exception e) { if (Diagnostics.Unavailable(e) || e is Problem) return null; throw; }
    }
    GameEntry ReportGame(object key) {
        var crash = key as Crash;
        if (crash != null && crash.Game != null) return crash.Game;
        return prefs.library.OrderByDescending(x => x.lastPlayed).FirstOrDefault();
    }
}
}
