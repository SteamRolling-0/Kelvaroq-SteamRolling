// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal static class FgAutoReset {
    internal const string Switch = "KELVAROQ_FG_AUTO_RESET";
    internal static bool Enabled {
        get { return Environment.GetEnvironmentVariable(Switch) != "0" && !EngineSwitches.OffForLauncher(Switch,Engine.Folder); }
    }
    internal enum Result { Unchanged, Reset, Failed }

    internal static List<string> Paths(string home,Preferences p) {
        var all = new List<string> { GraphicsSettings.PathIn(home) };
        foreach (var g in p.library ?? new List<GameEntry>())
            all.Add(Path.Combine(home,"games",Shell.TitleKey(g),GraphicsSettings.FileName));
        return all.Distinct(StringComparer.OrdinalIgnoreCase).ToList();
    }

    internal static int Run(string home,Preferences p,out bool changed) {
        changed = false;
        if (!Enabled) return 0;
        var todo = p.fgAutoReset ? (p.fgAutoPending ?? new List<string>()) : Paths(home,p);
        if (todo.Count == 0) return 0;
        int reset = 0;
        var pending = new List<string>();
        foreach (string file in todo) {
            var r = GraphicsSettings.ResetFgAuto(file);
            if (r == Result.Failed) pending.Add(file);
            else if (r == Result.Reset) reset++;
        }
        var before = p.fgAutoPending ?? new List<string>();
        changed = !p.fgAutoReset || !before.SequenceEqual(pending);
        p.fgAutoReset = true;
        p.fgAutoPending = pending.Count > 0 ? pending : null;
        return reset;
    }
}

internal sealed partial class GraphicsSettings {
    internal static FgAutoReset.Result ResetFgAuto(string file) {
        using (SettingsWriteLock.Hold(FileName)) {
            string text;
            try {
                if (!File.Exists(file)) return FgAutoReset.Result.Unchanged;
                text = ReadShared(file);
            } catch (Exception e) {
                if (!Diagnostics.Unavailable(e)) throw;
                return FgAutoReset.Result.Failed;
            }
            Dictionary<string,object> fields;
            try {
                fields = Files.Json.Deserialize<Dictionary<string,object>>(text);
            } catch (Exception e) {
                if (!(e is ArgumentException || e is InvalidOperationException)) throw;
                return FgAutoReset.Result.Unchanged;
            }
            if (fields == null || fields.Get("format") as string != Format) return FgAutoReset.Result.Unchanged;
            object version = fields.Get("version");
            if ((version is int ? (int)version : Version) > Version) return FgAutoReset.Result.Unchanged;
            bool changed = false;
            if (Equals(fields.Get(FgAuto.Field),true)) { fields[FgAuto.Field] = false; changed = true; }
            var block = fields.Get("recommended") as Dictionary<string,object>;
            if (block != null && block.Remove(FgAuto.Field)) changed = true;
            if (!changed) return FgAutoReset.Result.Unchanged;
            fields["updated_by"] = "launcher"; fields["updated_at"] = DateTime.UtcNow.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'",CultureInfo.InvariantCulture);
            try {
                Files.WriteAtomic(file,Files.Json.Serialize(fields));
            } catch (Exception e) {
                if (!Diagnostics.Unavailable(e)) throw;
                return FgAutoReset.Result.Failed;
            }
            return FgAutoReset.Result.Reset;
        }
    }
}
}
