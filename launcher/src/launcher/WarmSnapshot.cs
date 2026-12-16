// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;

namespace Kelvaroq {
internal sealed class WarmSnapshot {
    internal const string Switch = "KELVAROQ_WARMUP_TAIL";
    internal static bool Enabled { get { return (Environment.GetEnvironmentVariable(Switch) ?? "1") == "1"; } }
    internal static bool Live { get { return Enabled && Product.Enabled("KELVAROQ_WARMUP_PROGRESS"); } }

    internal long? EtaMs;
    internal bool Finishing;
    int pid, done, total;

    internal int Advance(int process,int count,int maximum) {
        return pid == process && total == maximum && done > count && done < total ? done : count;
    }

    internal static WarmSnapshot Read(string path) {
        try {
            using (var stream = new FileStream(path,FileMode.Open,FileAccess.Read,FileShare.ReadWrite | FileShare.Delete))
            using (var reader = new StreamReader(stream)) {
                if (!Live) return Parse(reader.ReadToEnd());
                const int limit = 16384;
                var buffer = new char[limit + 1];
                int n = reader.ReadBlock(buffer,0,buffer.Length);
                return n > limit ? new WarmSnapshot() : Parse(new string(buffer,0,n));
            }
        } catch (IOException) { return new WarmSnapshot(); }
        catch (UnauthorizedAccessException) { return new WarmSnapshot(); }
    }

    internal static WarmSnapshot Parse(string json) {
        var result = new WarmSnapshot();
        Dictionary<string,object> fields;
        try { fields = Files.Json.Deserialize<Dictionary<string,object>>(json); }
        catch (ArgumentException) { return result; }
        catch (InvalidOperationException) { return result; }
        catch (FormatException) { if (!Live) throw; return result; }
        catch (OverflowException) { if (!Live) throw; return result; }
        if (fields == null) return result;
        string phase = fields.Get("phase") as string;
        result.Finishing = phase == "saving" || phase == "done";
        if (Live && phase == "building" && Object.Equals(fields.Get("schema"),1) && fields.Get("pid") is int &&
            fields.Get("done") is int && fields.Get("total") is int && fields.Get("failed") is int) {
            int failed = (int)fields["failed"], done = (int)fields["done"];
            if (failed >= 0 && failed <= done) {
                result.pid = (int)fields["pid"];
                result.done = done;
                result.total = (int)fields["total"];
            }
        }
        object value = fields.Get("eta_ms");
        if (phase != "building" || !(value is int || value is long || value is decimal || value is double)) return result;
        double ms = Convert.ToDouble(value,CultureInfo.InvariantCulture);
        if (ms >= 0 && ms < 7 * 86400000.0) result.EtaMs = (long)ms;
        return result;
    }
}
}
