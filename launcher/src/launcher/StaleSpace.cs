// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;

namespace Kelvaroq {
internal static class StaleSpace {
    internal static string Root(string folder) {
        if (String.IsNullOrEmpty(folder)) return null;
        try {
            string root = (Path.GetPathRoot(Path.GetFullPath(folder)) ?? "").TrimEnd(Path.DirectorySeparatorChar);
            return root.Length == 0 ? null : root;
        } catch (Exception e) {
            if (e is ArgumentException || e is NotSupportedException || e is PathTooLongException || e is System.Security.SecurityException) return null;
            throw;
        }
    }
    internal static string Line(Locale l,Func<long,string> size,string cacheRoot,long? cacheFree,string driverRoot,long? driverFree,long oldBytes,bool held = false) {
        var parts = new List<string>();
        if (oldBytes > 0) parts.Add(l.T(held ? "staleOldCacheHeld" : "staleOldCache",size(oldBytes)));
        if (cacheRoot != null && String.Equals(cacheRoot,driverRoot,StringComparison.OrdinalIgnoreCase)) {
            long? free = cacheFree ?? driverFree;
            if (free.HasValue) parts.Add(l.T("diskValue",size(free.Value),cacheRoot) + ".");
        } else {
            if (cacheRoot != null && cacheFree.HasValue) parts.Add(l.T("staleFreeShaders",size(cacheFree.Value),cacheRoot));
            if (driverRoot != null && driverFree.HasValue) parts.Add(l.T("staleFreeDriver",size(driverFree.Value),driverRoot));
        }
        return parts.Count == 0 ? null : String.Join(" ",parts);
    }
}
}
