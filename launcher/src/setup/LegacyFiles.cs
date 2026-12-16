using System;
using System.IO;

namespace Kelvaroq {
internal static class LegacyFiles {
    static readonly string[] Names = { "enroll-code", "send-consent.json" };

    internal static void Remove() {
        string roaming = SetupPlaces.Roaming;
        if (!String.IsNullOrEmpty(roaming) && Path.IsPathRooted(roaming))
            foreach (string name in Names) Delete(Path.Combine(roaming,"Kelvaroq"),name);
        if (SetupPlaces.TestMode) return;
        try { Microsoft.Win32.Registry.CurrentUser.DeleteSubKeyTree(@"Software\Kelvaroq\Activation",false); }
        catch (Exception e) {
            if (!(e is IOException || e is UnauthorizedAccessException || e is System.Security.SecurityException || e is ArgumentException)) throw;
        }
    }

    static void Delete(string folder,string name) {
        try {
            var directory = new DirectoryInfo(folder);
            if (!directory.Exists || (directory.Attributes & FileAttributes.ReparsePoint) != 0) return;
            var file = new FileInfo(Path.Combine(directory.FullName,name));
            if (!file.Exists || (file.Attributes & FileAttributes.ReparsePoint) != 0) return;
            file.Delete();
        } catch (Exception e) {
            if (!(e is IOException || e is UnauthorizedAccessException || e is System.Security.SecurityException ||
                e is ArgumentException || e is NotSupportedException)) throw;
        }
    }
}
}
