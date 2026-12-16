// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System.Diagnostics;
using System.IO;

namespace Kelvaroq {
internal sealed partial class Shell {
    string sessionFolder;

    internal bool ApplySession(ProcessStartInfo command) {
        sessionFolder = MeasuredSession.NewFolder(home);
        if (CliRun != null && !CliMark(sessionFolder)) { Guard(delegate { if (Directory.Exists(sessionFolder)) Files.RemoveTree(sessionFolder); }); sessionFolder = null; return false; }
        command.EnvironmentVariables["KELVAROQ_SESSION_DIR"] = sessionFolder;
        return true;
    }
    internal string Gb(int mb) { return (mb / 1024.0).ToString("0.0",locale.Culture) + " " + T(RunMetrics.Enabled ? "benchBinaryUnit" : "sessionGb"); }
}
}
