// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal sealed class ProfileGraphics {
    readonly List<KeyValuePair<string,string>> before = new List<KeyValuePair<string,string>>();

    internal static string Folder(string home,string id) { return Path.Combine(home,"profiles",id); }
    internal static List<string> Games(string home) {
        string games = Path.Combine(home,"games");
        if (!Directory.Exists(games)) return new List<string>();
        return Directory.GetDirectories(games).Where(d => Key(Path.GetFileName(d)) && File.Exists(GraphicsSettings.PathIn(d)))
            .OrderBy(d => Path.GetFileName(d),StringComparer.Ordinal).ToList();
    }
    static bool Key(string name) { return name != null && name.Length == 16 && name.All(c => (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f')); }

    internal static Presets.Preset Kept(string home,string id,string game) {
        string file = Path.Combine(Folder(home,id),Path.GetFileName(game) + ".json");
        try {
            if (!File.Exists(file)) return null;
            var doc = Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(file));
            object format, settings, of;
            if (doc == null || !doc.TryGetValue("format",out format) || format as string != Presets.Format ||
                !doc.TryGetValue("settings",out settings) || !(settings is Dictionary<string,object>)) return null;
            var p = new Presets.Preset { Name = id, File = file, Settings = (Dictionary<string,object>)settings };
            if (doc.TryGetValue("graphics_version",out of) && of is int) p.Of = (int)of;
            return p;
        } catch (Exception e) { if (e is ArgumentException || e is InvalidOperationException || Diagnostics.Unavailable(e)) return null; throw; }
    }
    static void Keep(string home,string id,string game,Dictionary<string,object> graphics,DateTime now) {
        var doc = new Dictionary<string,object> { {"format",Presets.Format}, {"version",Presets.Version}, {"name",id},
            {"graphics_version",GraphicsSettings.Version}, {"saved_at",now.ToUniversalTime().ToString("yyyy-MM-dd'T'HH:mm:ss'Z'",CultureInfo.InvariantCulture)},
            {"settings",Presets.Kept(graphics)} };
        Files.WriteAtomic(Path.Combine(Folder(home,id),Path.GetFileName(game) + ".json"),Files.Json.Serialize(doc));
    }

    internal static ProfileGraphics Exchange(string home,string leaving,string arriving,string preset,DateTime now) {
        var x = new ProfileGraphics();
        try {
            Presets.Preset start = preset != null ? Presets.Find(Presets.List(home),preset) : null;
            foreach (string game in Games(home)) {
                string file = GraphicsSettings.PathIn(game);
                var current = GraphicsSettings.LoadFile(file);
                if (!current.Exists || current.ReadOnly) continue;
                string text = File.ReadAllText(file);
                var raw = Files.Json.Deserialize<Dictionary<string,object>>(text);
                if (raw == null) continue;
                Keep(home,leaving,game,raw,now);
                var own = Kept(home,arriving,game) ?? start;
                if (own == null) continue;
                x.before.Add(new KeyValuePair<string,string>(file,text));
                Presets.Load(game,own,now);
            }
        } catch {
            x.Undo();
            throw;
        }
        return x;
    }
    internal void Undo() {
        using (SettingsWriteLock.Hold(GraphicsSettings.FileName))
            for (int i = before.Count - 1; i >= 0; i--) {
                try { Files.WriteAtomic(before[i].Key,before[i].Value); }
                catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException || e is System.Security.SecurityException)) throw; }
            }
        before.Clear();
    }
}
}
