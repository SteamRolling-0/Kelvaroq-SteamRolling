using System;
using System.Collections.Generic;
using System.IO;

namespace Kelvaroq {
internal sealed class SetupProfile : IDisposable {
    readonly List<FileStream> locks = new List<FileStream>();
    readonly SetupTarget target;
    LegacyUpdate pending;

    SetupProfile(SetupTarget target) {
        this.target = target;
    }

    internal static SetupProfile Open(SetupTarget target) {
        if (Environment.GetEnvironmentVariable("KELVAROQ_SETUP_RESERVE") == "0")
            throw new SetupProblem("failInUse");
        var profile = new SetupProfile(target);
        target.ClosePrograms();
        try {
            foreach (string folder in Installed.LockFolders()) profile.Reserve(folder);
            if (Installed.ProfileChecks) new Installed { Location = target.Folder }.RequireStopped();
            profile.CheckReserved();
            profile.pending = LegacyUpdate.Inspect(target);
            return profile;
        } catch {
            profile.Dispose();
            throw;
        }
    }

    void Reserve(string folder) {
        if (!Path.IsPathRooted(folder)) throw new SetupProblem("failOtherCopy");
        try {
            Directory.CreateDirectory(folder);
            string path = Path.Combine(folder,"session.lock");
            var file = new FileStream(path,FileMode.OpenOrCreate,FileAccess.ReadWrite,FileShare.None);
            locks.Add(file);
            if (!ProfileFile.SingleFile(file.SafeFileHandle,path)) throw new SetupProblem("failOtherCopy");
        } catch (Exception e) {
            if (!(e is IOException || e is UnauthorizedAccessException || e is System.Security.SecurityException)) throw;
            throw new SetupProblem("failOtherCopy");
        }
    }

    void CheckReserved() {
        if (locks.Count == 0) throw new SetupProblem("failOtherCopy");
    }

    internal void BeforeCopy() {
        CheckReserved();
        var current = LegacyUpdate.Inspect(target);
        if (pending == null ? current != null : !pending.Unchanged(current))
            throw new SetupProblem("failInUse");
    }

    internal void Retire(Installed installed,string version) {
        CheckReserved();
        if (pending != null) pending.Retire(installed,version);
    }

    public void Dispose() {
        foreach (var file in locks) file.Dispose();
        locks.Clear();
    }
}
}
