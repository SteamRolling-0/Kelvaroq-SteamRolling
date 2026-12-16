// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Globalization;
using System.IO;

namespace Kelvaroq {
internal static class MeasuredSession {
    internal const string Folder = "sessions", Frames = "presents.csv", Lines = "session.jsonl", ResultsFile = "session-results.json";

    internal static string NewFolder(string home) {
        return Path.Combine(home,Folder,FolderName());
    }
    internal static string FolderName() {
        return DateTime.UtcNow.ToString("yyyyMMdd-HHmmss",CultureInfo.InvariantCulture);
    }
}
}
