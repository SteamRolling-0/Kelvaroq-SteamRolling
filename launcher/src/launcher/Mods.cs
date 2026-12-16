// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal sealed class ModFile { internal string Name, Path; internal bool Legacy; }
internal sealed class ModRow { internal string Name; internal ModFile File; internal int Order; }
internal static class Mods {
    internal const string Variable = "KELVAROQ_MODS";
    internal static string[] Folders(string local) {
        return new[]{ Path.Combine(local,"Kelvaroq","mods") };
    }
    internal static string[] Folders() { return Folders(Product.Local); }
    internal static bool ValidName(string name) {
        return name != null && name.Length > 4 && name == name.Trim() && name.EndsWith(".dll",StringComparison.OrdinalIgnoreCase) &&
            name.IndexOf(';') < 0 && name.IndexOfAny(Path.GetInvalidFileNameChars()) < 0;
    }
    internal static List<string> Clean(IEnumerable<string> names) {
        var seen = new HashSet<string>(Files.Names);
        return (names ?? new string[0]).Where(n => ValidName(n) && seen.Add(n)).ToList();
    }
    internal static List<ModFile> Scan(string[] folders) {
        var found = new List<ModFile>();
        var seen = new HashSet<string>(Files.Names);
        for (int i = 0; i < folders.Length; i++) {
            string[] paths;
            try { paths = Directory.Exists(folders[i]) ? Directory.GetFiles(folders[i],"*.dll") : new string[0]; }
            catch (IOException) { continue; }
            catch (UnauthorizedAccessException) { continue; }
            foreach (var path in paths) {
                string name = System.IO.Path.GetFileName(path);
                if (ValidName(name) && seen.Add(name)) found.Add(new ModFile { Name = name, Path = path, Legacy = i > 0 });
            }
        }
        return found.OrderBy(m => m.Name.ToLowerInvariant(),StringComparer.Ordinal).ThenBy(m => m.Name,StringComparer.Ordinal).ToList();
    }
    internal static List<ModRow> Rows(List<string> enabled,List<ModFile> found) {
        var rows = enabled.Select((name,i) => new ModRow { Name = name, Order = i + 1,
            File = found.FirstOrDefault(f => Files.Names.Equals(f.Name,name)) }).ToList();
        rows.AddRange(found.Where(f => !enabled.Contains(f.Name,Files.Names)).Select(f => new ModRow { Name = f.Name, File = f }));
        return rows;
    }
    internal static void Toggle(List<string> enabled,string name,bool on) {
        if (!on) enabled.RemoveAll(n => Files.Names.Equals(n,name));
        else if (!enabled.Contains(name,Files.Names)) enabled.Add(name);
    }
    internal static void Move(List<string> enabled,string name,int by) {
        int from = enabled.FindIndex(n => Files.Names.Equals(n,name)), to = from + by;
        if (from < 0 || to < 0 || to >= enabled.Count) return;
        var moved = enabled[from]; enabled[from] = enabled[to]; enabled[to] = moved;
    }
    internal static string List(List<string> enabled) {
        return enabled == null || enabled.Count == 0 ? null : String.Join(";",enabled);
    }
    internal static bool Scripts(IEnumerable<string> paths) {
        return (paths ?? new string[0]).Any(p => p != null && p.EndsWith(".asi",StringComparison.OrdinalIgnoreCase));
    }
    internal static string Guide(string language) { return Guide(Product.Base,language); }
    internal static string Guide(string folder,string language) { return Guide(folder,language,"mods"); }
    internal static string Guide(string folder,string language,string stem) {
        if (!FullPath(folder)) return null;
        foreach (string name in language == "fr" ? new[]{stem + ".fr.md",stem + ".md"} : new[]{stem + ".md"}) {
            string path = System.IO.Path.Combine(folder,"docs",name);
            if (File.Exists(path)) return path;
        }
        return null;
    }
    internal static bool FullPath(string folder) {
        if (String.IsNullOrEmpty(folder)) return false;
        bool slash0 = folder[0] == '\\' || folder[0] == '/', slash1 = folder.Length > 1 && (folder[1] == '\\' || folder[1] == '/');
        if (slash0 && slash1) return folder.Length > 2;
        return folder.Length >= 3 && Char.IsLetter(folder[0]) && folder[1] == ':' && (folder[2] == '\\' || folder[2] == '/');
    }
}
}
