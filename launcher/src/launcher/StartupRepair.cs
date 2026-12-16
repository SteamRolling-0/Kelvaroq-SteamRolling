// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;

namespace Kelvaroq {
internal static class StartupRepair {
    internal const string Switch = "KELVAROQ_STARTUP_FILE_CHECK";
    const string Shaders = @"native\shader-replace";

    internal static Problem Check(string install) {
        if (!Product.Enabled(Switch)) return null;
        try {
            var inventory = new FileInfo(Path.Combine(install,UpdateManifest.FileList));
            if (!inventory.Exists || inventory.Length > 2 * 1024 * 1024) return null;
            var expected = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            foreach (string name in Updater.Shipped(install)) {
                if (String.Equals(Path.GetDirectoryName(name),Shaders,StringComparison.OrdinalIgnoreCase)
                    && String.Equals(Path.GetExtension(name),".dxil",StringComparison.OrdinalIgnoreCase))
                    expected.Add(Path.GetFileName(name));
            }
            if (expected.Count == 0) return null;
            var folder = new DirectoryInfo(Path.Combine(install,Shaders));
            foreach (FileInfo entry in folder.EnumerateFiles("*.dxil")) {
                if (entry.Length > 0) expected.Remove(entry.Name);
                if (expected.Count == 0) return null;
            }
            foreach (string missing in expected)
                return new Problem("engineShadersMissing",Path.Combine(folder.FullName,missing));
        } catch (Exception e) {
            if (!Diagnostics.Unavailable(e) && !(e is ArgumentException)) throw;
        }
        return null;
    }
}
}
