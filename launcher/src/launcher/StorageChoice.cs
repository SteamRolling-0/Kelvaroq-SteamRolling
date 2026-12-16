using System;
using System.IO;

namespace Kelvaroq {
internal static class StorageChoice {
    internal static bool Enabled { get { return Product.Enabled("KELVAROQ_SETUP_STORAGE"); } }

    internal static Preferences Select(Preferences original,string home,string parent,bool cache) {
        if (!FolderPath.Enabled) return Choose(original,home,parent,cache);
        string dest = parent;
        try {
            dest = Path.Combine(parent,cache ? "Kelvaroq-cache" : "Kelvaroq-data");
            string physical = FolderPath.Resolve(parent);
            return Choose(original,home,physical,cache);
        } catch (Exception e) {
            if (!FolderPath.Expected(e)) throw;
            throw FolderIssue.Describe(e,cache ? "cache" : "data",dest,original,home);
        }
    }
    static Preferences Choose(Preferences original,string home,string parent,bool cache) {
        bool explain = Enabled;
        if (!explain && !FolderPath.Enabled) Files.Probe(parent,"destinationUnwritable");
        string dest = Path.Combine(parent,cache ? "Kelvaroq-cache" : "Kelvaroq-data");
        if (explain || FolderPath.Enabled) {
            string full = Files.Full(dest);
            foreach (string folder in new[]{Product.Base,Environment.GetFolderPath(Environment.SpecialFolder.Windows),
                    Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles),Environment.GetFolderPath(Environment.SpecialFolder.ProgramFilesX86)}) {
                if (!String.IsNullOrEmpty(folder) && Files.Within(full,Files.Full(folder))) throw new Problem("storageProgram");
            }
            Files.Separate(dest,cache ? original.cache : original.data);
            if (FolderPath.Enabled) Files.Separate(dest,cache ? original.data : original.cache);
            foreach (var profile in original.profiles) Files.Separate(dest,profile.folder);
        }
        var next = Files.Json.Deserialize<Preferences>(original.Snapshot());
        if (cache) next.cache = dest; else next.data = dest;
        next.Validate(home);
        foreach (var game in original.library) {
            string root = Installation.Select(game.path).Root;
            if (explain && Files.Within(Files.Full(dest),Files.Full(root))) throw new Problem("storageGame");
            if (FolderPath.Enabled) FolderPath.Separate(dest,root);
            else Files.Separate(dest,root);
        }
        if (explain || FolderPath.Enabled) {
            if (File.Exists(dest) || Directory.Exists(dest)) throw new Problem("destinationExists");
            Files.Probe(parent,"destinationUnwritable");
        }
        return next;
    }
}
}
