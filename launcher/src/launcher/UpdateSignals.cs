using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;

namespace Kelvaroq {
internal sealed partial class UpdateStore {
    internal string NoticePath { get { return Path.Combine(Root,"notice.json"); } }
    internal string MinimizedPath { get { return Path.Combine(Root,"start-minimized"); } }

    static bool Notices { get { return Enabled && Product.Enabled("KELVAROQ_COPY_NOTICES"); } }

    internal void ConfigureNotice(ProcessStartInfo start) {
        start.EnvironmentVariables["KELVAROQ_NOTICE_FILE"] = NoticePath;
        if (!Notices) start.EnvironmentVariables["KELVAROQ_NOTICES"] = "0";
    }

    internal void ClearNotice(string current) {
        try {
            if (!File.Exists(NoticePath)) return;
            Files.NoLinks(NoticePath);
            var notice = Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(NoticePath));
            object v; string version = notice != null && notice.TryGetValue("version",out v) ? v as string : null;
            var theirs = Release.Number("v" + version); var mine = Release.Number("v" + current);
            if (theirs == null || (mine != null && theirs <= mine)) File.Delete(NoticePath);
        } catch (Exception e) { if (!(Diagnostics.Unavailable(e) || e is ArgumentException || e is InvalidOperationException)) throw; }
    }

    internal bool TakeMinimized(string version,DateTime now) {
        try {
            string file = MinimizedPath;
            if (!File.Exists(file)) {
                if (!Product.Enabled("KELVAROQ_LEGACY_MINIMIZED")) return false;
                file = Path.Combine(common,"start-minimized");
                if (!File.Exists(file)) return false;
                var shared = Read(true);
                if (shared == null || shared.state != "applied" || shared.tag != "v" + version) return false;
            }
            Files.NoLinks(file);
            long ticks;
            bool fresh = Int64.TryParse(File.ReadAllText(file).Trim(),out ticks) &&
                ticks > now.Ticks - TimeSpan.TicksPerMinute * 5 && ticks <= now.Ticks;
            File.Delete(file);
            return fresh;
        } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; return false; }
    }
}
}
