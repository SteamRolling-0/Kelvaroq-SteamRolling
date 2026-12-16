// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Xml.Linq;

namespace Kelvaroq {
internal static class GameFolder {
    internal const string Switch = "KELVAROQ_GAME_FOLDER_CHECK";
    internal static bool Enabled { get { return Product.Enabled(Switch); } }
    internal const string Manifest = "MicrosoftGame.Config";
    internal const int Depth = 3, MostFolders = 400;

    internal static List<string> Below(string folder) {
        var level = new List<string> { folder };
        int opened = 0;
        for (int depth = 1; depth <= Depth && level.Count > 0; depth++) {
            var next = new List<string>();
            var found = new List<string>();
            foreach (string parent in level) {
                string[] children;
                try { children = Directory.GetDirectories(parent); }
                catch (Exception e) { if (Expected(e)) continue; throw; }
                children = children.OrderBy(c => c,Files.Names).ToArray();
                foreach (string child in children) {
                    if (++opened > MostFolders) return found;
                    try {
                        if (Installation.Protected(child) || (File.GetAttributes(child) & FileAttributes.ReparsePoint) != 0) continue;
                        if (File.Exists(Path.Combine(child,Manifest))) found.Add(child);
                        else next.Add(child);
                    } catch (Exception e) { if (!Expected(e)) throw; }
                }
            }
            if (found.Count > 0) return found;
            level = next;
        }
        return new List<string>();
    }

    internal static bool Expected(Exception e) {
        return Diagnostics.Unavailable(e) || e is ArgumentException || e is NotSupportedException || e is System.Xml.XmlException;
    }

    internal static string FileName(string path) {
        if (String.IsNullOrEmpty(path)) return "";
        int cut = path.LastIndexOfAny(new[]{'\\','/'});
        return cut < 0 ? path : path.Substring(cut + 1);
    }
    static string Stem(string path) {
        string name = FileName(path).Trim();
        return name.EndsWith(".exe",StringComparison.OrdinalIgnoreCase) ? name.Substring(0,name.Length - 4) : name;
    }
    internal static bool SameExecutable(string a,string b) {
        return !String.IsNullOrEmpty(a) && !String.IsNullOrEmpty(b) && Files.Names.Equals(FileName(a),FileName(b));
    }

    internal static bool ExecutableName(XDocument doc,string name) {
        if (doc == null || doc.Root == null || String.IsNullOrWhiteSpace(name)) return false;
        foreach (var list in doc.Root.Elements().Where(e => e.Name.LocalName == "ExecutableList"))
            foreach (var entry in list.Elements().Where(e => e.Name.LocalName == "Executable")) {
                string file = (string)entry.Attribute("Name");
                if (!String.IsNullOrWhiteSpace(file) && Files.Names.Equals(Stem(file),name.Trim())) return true;
            }
        return false;
    }

    internal static string FallbackTitle(string path) {
        if (String.IsNullOrWhiteSpace(path)) return "";
        try {
            string folder = Path.GetDirectoryName(path);
            return (String.IsNullOrEmpty(folder) ? null : GamePackage.FolderTitle(folder)) ?? RootTitle(path);
        } catch (Exception e) {
            if (e is ArgumentException || e is NotSupportedException || e is PathTooLongException || e is System.Security.SecurityException) return "";
            throw;
        }
    }
    internal static string RootTitle(string path) {
        string root;
        try { root = Path.GetPathRoot(path); }
        catch (ArgumentException) { return ""; }
        return String.IsNullOrEmpty(root) ? "" : root.TrimEnd('\\','/');
    }

    internal static bool Recognized(string path) {
        if (String.IsNullOrEmpty(path)) return false;
        try { Installation.Select(path); return true; }
        catch (Exception e) { if (Expected(e)) return false; throw; }
    }
    internal static bool Unused(GameEntry g) {
        return g.lastPlayed == 0 && g.playSeconds == 0 && g.benchAt == 0 && g.prepared == 0 && g.pipelines == 0 && g.shaders == "never";
    }
    internal static List<GameEntry> Stale(Preferences p,string image,GameEntry existing) {
        return p.library.Where(g => g != null && g != existing && !Files.Names.Equals(g.path,image) && SameExecutable(g.path,image)
            && !Recognized(g.path)).ToList();
    }

    internal static bool Migrate(Preferences p) {
        if (String.IsNullOrEmpty(p.executable) || Library.Find(p,p.executable) != null) return false;
        Installation game;
        try { game = Installation.Select(p.executable); }
        catch (Exception e) {
            if (!Expected(e)) throw;
            p.executable = null;
            return true;
        }
        if (Library.Find(p,game.Image) == null && p.library.Count < Library.Limit) {
            var entry = new GameEntry { path = game.Image, added = DateTime.UtcNow.Ticks, monitor = p.monitor, preload = p.preload, console = p.console };
            try { entry.title = GamePackage.Read(game.Root).Title; } catch (Exception e) { if (!Expected(e)) throw; }
            p.library.Add(entry);
        }
        p.executable = game.Image;
        return true;
    }
    internal static bool Tidy(Preferences p) {
        bool removed = false;
        var twins = p.library.Where(g => g != null && !String.IsNullOrEmpty(g.path)).GroupBy(g => FileName(g.path),Files.Names)
            .Where(group => group.Count() > 1).Select(group => group.ToList()).ToList();
        foreach (var group in twins) {
            var ghosts = group.Where(g => String.IsNullOrWhiteSpace(g.title) && Unused(g)).ToList();
            if (ghosts.Count == 0) continue;
            var known = group.FirstOrDefault(g => Recognized(g.path));
            if (known == null) continue;
            foreach (var g in ghosts.Where(g => g != known && !Recognized(g.path))) {
                p.library.Remove(g);
                if (Files.Names.Equals(p.executable,g.path)) p.executable = known.path;
                removed = true;
            }
        }
        return removed;
    }
}
}
