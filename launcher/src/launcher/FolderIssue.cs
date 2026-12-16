using System;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal sealed class FolderIssue {
    internal readonly string Role, PathName, Reason, Suggestion;
    internal FolderIssue(string role,string path,string reason,string suggestion = null) {
        Role = role; PathName = path; Reason = reason; Suggestion = suggestion;
    }
    internal string Text(Locale words) {
        string shown = Product.Shown(PathName);
        if (String.IsNullOrEmpty(shown)) shown = words.T("folderMissing");
        shown = new string(shown.Select(c => Char.IsControl(c) ? '?' : c).ToArray());
        return words.T(Role) + " — " + shown + "\n" + words.T(Reason) +
            (Suggestion == null ? "" : "\n" + words.T("folderSuggest",Product.Shown(Suggestion)));
    }
    internal static Problem Describe(Exception error,string role,string path,Preferences prefs = null,string home = null) {
        var problem = error as Problem ?? new Problem("unsafePath");
        if (problem.Folder != null) return problem;
        string why = problem.FolderReason;
        if (why == null) {
            switch (problem.Message) {
                case "storageProgram": case "storageGame": case "destinationExists": case "overlap":
                    why = problem.Message; break;
                default: why = error is PathTooLongException ? "folderLength" : "folderAccess"; break;
            }
        }
        string suggestion = prefs == null ? null : Suggest(prefs,home,role);
        problem.Folder = new FolderIssue(role,path,why,suggestion);
        return problem;
    }

    static string Suggest(Preferences p,string home,string role) {
        if (role != "data" && role != "cache") return null;
        foreach (string suffix in new[]{"","-2"}) {
            try {
                string folder = FolderPath.Root(Path.Combine(Product.Local,"Kelvaroq",role + suffix));
                if (Directory.Exists(folder) || File.Exists(folder)) continue;
                FolderPath.Separate(folder,home);
                FolderPath.Separate(folder,Product.Base);
                Files.Separate(folder,FolderPath.Root(role == "data" ? p.cache : p.data));
                if (p.profiles != null) foreach (var x in p.profiles)
                    if (x != null) Files.Separate(folder,FolderPath.Root(x.folder));
                if (p.library != null) foreach (var g in p.library)
                    if (g != null) FolderPath.Separate(folder,Installation.Select(g.path).Root);
                return folder;
            } catch (Exception e) { if (!FolderPath.Expected(e)) throw; }
        }
        return null;
    }
    internal static string Storage(Preferences p,string home,string role,string raw) {
        try {
            string path = FolderPath.Root(raw);
            FolderPath.Separate(path,home);
            FolderPath.Separate(path,Product.Base);
            if (role == "data") Files.Separate(path,p.cache);
            return path;
        } catch (Exception e) {
            if (!FolderPath.Expected(e)) throw;
            throw Describe(e,role,raw,p,home);
        }
    }
}
}
