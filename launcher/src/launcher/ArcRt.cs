// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal static class ArcRt {
    internal enum Result { Unchanged, Off, Failed }

    internal static bool OffByDefault(Gpu g) { return g != null && g.vendor == 0x8086; }

    internal static List<string> Paths(string home,Preferences p,IEnumerable<string> homes) {
        var all = FgAutoReset.Paths(home,p);
        foreach (string where in homes ?? new string[0]) all.Add(GraphicsSettings.PathIn(where));
        return all.Distinct(StringComparer.OrdinalIgnoreCase).ToList();
    }
    internal static int Run(string home,Preferences p,Gpu gpu,IEnumerable<string> homes,out bool changed) {
        changed = false;
        if (!OffByDefault(gpu) || p.arcRtReset) return 0;
        int off = 0;
        bool failed = false;
        foreach (string file in Paths(home,p,homes)) {
            var r = GraphicsSettings.ArcRtOff(file);
            if (r == Result.Failed) failed = true;
            else if (r == Result.Off) off++;
        }
        if (!failed) { p.arcRtReset = true; changed = true; }
        return off;
    }
}

internal sealed partial class GraphicsSettings {
    internal static ArcRt.Result ArcRtOff(string file) {
        const string key = "ray_tracing_mode";
        using (SettingsWriteLock.Hold(FileName)) {
            string text;
            try {
                if (!File.Exists(file)) return ArcRt.Result.Unchanged;
                text = ReadShared(file);
            } catch (Exception e) {
                if (!Diagnostics.Unavailable(e)) throw;
                return ArcRt.Result.Failed;
            }
            Dictionary<string,object> fields;
            try {
                fields = Files.Json.Deserialize<Dictionary<string,object>>(text);
            } catch (Exception e) {
                if (!(e is ArgumentException || e is InvalidOperationException)) throw;
                return ArcRt.Result.Unchanged;
            }
            if (fields == null || fields.Get("format") as string != Format) return ArcRt.Result.Unchanged;
            object version = fields.Get("version");
            if ((version is int ? (int)version : Version) > Version) return ArcRt.Result.Unchanged;
            object mode = fields.Get(key);
            var block = fields.Get("recommended") as Dictionary<string,object>;
            bool fromDefault = mode == null || "dxr".Equals(mode) && block != null && "dxr".Equals(block.Get(key));
            if (!fromDefault) return ArcRt.Result.Unchanged;
            fields[key] = "off";
            if (block != null && block.ContainsKey(key)) block[key] = "off";
            fields["updated_by"] = "launcher"; fields["updated_at"] = DateTime.UtcNow.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'",CultureInfo.InvariantCulture);
            try {
                Files.WriteAtomic(file,Files.Json.Serialize(fields));
            } catch (Exception e) {
                if (!Diagnostics.Unavailable(e)) throw;
                return ArcRt.Result.Failed;
            }
            return ArcRt.Result.Off;
        }
    }
}
}
