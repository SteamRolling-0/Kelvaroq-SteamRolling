// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;

namespace Kelvaroq {
internal static class GraphicsRefusals {
    static readonly Dictionary<string,string> said = new Dictionary<string,string>(StringComparer.OrdinalIgnoreCase);

    internal static string Line(string path,GraphicsSettings g) {
        if (g == null || g.Text == null || path == null) return null;
        string before;
        lock (said) {
            if (said.TryGetValue(path,out before) && before == g.Text) return null;
            said[path] = g.Text;
        }
        if (g.Refused.Count == 0) return null;
        return "Game settings: " + System.IO.Path.GetFileName(path) + " holds values the engine does not take, read at their defaults: "
            + String.Join(", ",g.Refused.ToArray()) + (g.UpdatedBy == "overlay" || g.UpdatedBy == "launcher" ? " (last written by the " + g.UpdatedBy + ")" : "");
    }
    internal static bool Say(string path,GraphicsSettings g,Action<string> log) {
        string line = Line(path,g);
        if (line == null) return false;
        log(line);
        return true;
    }
}
}
