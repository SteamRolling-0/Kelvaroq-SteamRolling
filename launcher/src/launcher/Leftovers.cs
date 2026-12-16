// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal static class Leftovers {
    internal sealed class Found {
        internal string Path, Kind, Place;
        internal long Bytes;
        internal bool Saves;
    }
    internal sealed class Removed {
        internal int Folders, Kept;
        internal long Bytes;
        internal bool Saves, Busy, Refused;
    }
    const int MostFolders = 512;
    internal static IEnumerable<string> Places() {
        return new[]{ Product.Local, Product.Roaming, String.IsNullOrEmpty(Product.Local) ? null : System.IO.Path.Combine(Product.Local,"Programs") };
    }
    static bool Expected(Exception e) {
        return e is IOException || e is UnauthorizedAccessException || e is Problem || e is ArgumentException || e is NotSupportedException || e is System.Security.SecurityException;
    }
    static string FullOrNull(string path) {
        try { return String.IsNullOrWhiteSpace(path) ? null : Files.Full(path); }
        catch (Exception e) { if (Expected(e)) return null; throw; }
    }
    static List<string> Children(string folder) {
        var found = new List<string>();
        try {
            foreach (string child in Directory.EnumerateDirectories(folder)) {
                if (found.Count >= MostFolders) break;
                if ((File.GetAttributes(child) & FileAttributes.ReparsePoint) != 0) continue;
                found.Add(child);
            }
        } catch (Exception e) { if (!Expected(e)) throw; }
        return found;
    }
    internal static bool Build(string folder) {
        foreach (string engine in new[]{ folder, System.IO.Path.Combine(folder,"native") }) {
            try {
                string shaders = System.IO.Path.Combine(engine,"shader-replace");
                if (Directory.Exists(shaders) && Directory.EnumerateFiles(shaders,"*.dxil").Any() && File.Exists(System.IO.Path.Combine(engine,"D3D12","D3D12Core.dll"))) return true;
            } catch (Exception e) { if (!Expected(e)) throw; }
        }
        return false;
    }
    internal static bool Still(Found f) { return f.Kind == "build" ? Build(f.Path) : FormerFolders.Signed(f.Path,f.Kind); }
    static bool Touches(string path,List<string> kept) { return kept.Any(k => Files.Within(path,k) || Files.Within(k,path)); }
    internal static List<Found> Find(IEnumerable<string> places,IEnumerable<string> protect,Action<string> log) {
        var kept = (protect ?? new string[0]).Select(FullOrNull).Where(p => p != null).ToList();
        var found = new List<Found>();
        foreach (string place in (places ?? new string[0]).Select(FullOrNull).Where(p => p != null).Distinct(Files.Names)) {
            if (!Directory.Exists(place)) continue;
            foreach (string folder in Children(place)) {
                if (Files.Names.Equals(System.IO.Path.GetFileName(folder),"Kelvaroq") || Touches(folder,kept)) continue;
                if (Build(folder)) { Add(found,folder,"build",place,log); continue; }
                foreach (string kind in FormerFolders.Kinds) {
                    string sub = System.IO.Path.Combine(folder,kind);
                    if (!Touches(sub,kept) && FormerFolders.Signed(sub,kind)) Add(found,sub,kind,place,log);
                }
                foreach (string child in Children(folder))
                    if (!Touches(child,kept) && !found.Any(f => Files.Within(child,f.Path)) && Build(child)) Add(found,child,"build",place,log);
            }
        }
        return found;
    }
    static void Add(List<Found> found,string path,string kind,string place,Action<string> log) {
        if (found.Any(f => Files.Within(path,f.Path))) return;
        var f2 = new Found { Path = path, Kind = kind, Place = place };
        int files = 0;
        try {
            foreach (string entry in Files.Tree(path)) {
                if (Saved(path,entry)) { f2.Saves = true; continue; }
                var info = new FileInfo(entry);
                if (info.Exists) { f2.Bytes += info.Length; files++; }
            }
        } catch (Exception e) {
            if (!Expected(e)) throw;
            if (log != null) log("Repair: an old installation's " + kind + " folder not offered, " + e.GetType().Name + ": " + e.Message);
            return;
        }
        if (files == 0) return;
        found.RemoveAll(f => Files.Within(f.Path,path));
        found.Add(f2);
    }
    internal static bool Saved(string root,string entry) {
        string rest = entry.Length > root.Length ? entry.Substring(root.Length).TrimStart('\\') : "";
        foreach (string part in rest.Split('\\'))
            if (Files.Names.Equals(part,"saves") || Files.Names.Equals(part,"storage") || part.StartsWith(FormerFolders.BackupPrefix,StringComparison.OrdinalIgnoreCase)) return true;
        return false;
    }
    internal static Removed Remove(List<Found> found,bool agreed,Func<bool> busy,Action<string> log) {
        var r = new Removed();
        if (log == null) log = line => {};
        if (found == null || found.Count == 0) return r;
        if (!agreed) { r.Refused = true; log("Repair: " + found.Count + " old installation folder(s) left in place, the player said no"); return r; }
        if (busy != null && busy()) { r.Busy = true; log("Repair: old installation folders not removed, an engine is running"); return r; }
        foreach (var f in found) {
            string place = Product.Shown(f.Place ?? "?");
            if (!Still(f)) { r.Kept++; log("Repair: an old installation's " + f.Kind + " folder in " + place + " changed since it was found, left in place"); continue; }
            long freed; bool saves;
            bool all;
            try { all = Clear(f.Path,out freed,out saves); }
            catch (Exception e) {
                if (!Expected(e)) throw;
                r.Kept++; log("Repair: an old installation's " + f.Kind + " folder in " + place + " not removed, " + e.GetType().Name + ": " + e.Message);
                continue;
            }
            r.Bytes += freed;
            if (saves) r.Saves = true;
            if (all) r.Folders++; else r.Kept++;
            log("Repair: an old installation's " + f.Kind + " folder in " + place + (all ? " removed" : " partly removed (files in use)") + ", "
                + (freed >> 20) + " MB freed" + (saves ? ", its saves left in place" : ""));
            if (f.Kind != "build")
                try {
                    string parent = System.IO.Path.GetDirectoryName(f.Path);
                    if (parent != null && Directory.Exists(parent) && !Directory.EnumerateFileSystemEntries(parent).Any()) Directory.Delete(parent);
                } catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException)) throw; }
        }
        return r;
    }
    static bool Clear(string root,out long freed,out bool saves) {
        freed = 0; saves = false;
        bool all = true;
        var entries = Files.Tree(root).ToList();
        foreach (string entry in entries) {
            if (Saved(root,entry)) { saves = true; continue; }
            if (Directory.Exists(entry)) continue;
            try {
                long size = new FileInfo(entry).Length;
                File.SetAttributes(entry,FileAttributes.Normal);
                File.Delete(entry);
                freed += size;
            } catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException)) throw; all = false; }
        }
        foreach (string folder in entries.Where(e => !Saved(root,e) && Directory.Exists(e)).OrderByDescending(e => e.Length)) {
            try { if (!Directory.EnumerateFileSystemEntries(folder).Any()) Directory.Delete(folder); }
            catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException)) throw; }
        }
        try { if (!Directory.EnumerateFileSystemEntries(root).Any()) Directory.Delete(root); }
        catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException)) throw; all = false; }
        return all;
    }
}
}
