// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    void DriverCacheAfterRun(GameEntry g) {
        if (demo) return;
        var before = prefs.driverCacheFiles ?? new List<string>();
        string folder = DriverCache.Folder;
        var known = DriverCache.Learn(before,new[]{ g != null ? Path.Combine(TitleHome(g),"capabilities.json") : null, Path.Combine(home,"capabilities.json") },
            n => DriverCache.SizeIn(folder,n),DriverCache.Cap(hardware != null ? hardware.ram : null));
        if (!known.SequenceEqual(before)) { prefs.driverCacheFiles = known; Guard(Persist); }
        DriverCacheTidy(false);
    }
    internal List<string> DriverCacheTidy(bool forced) { return DriverCacheTidy(forced,DriverCache.Folder); }
    internal List<string> DriverCacheTidy(bool forced,string folder) {
        var done = new List<string>();
        if (demo) return done;
        var known = prefs.driverCacheFiles ?? new List<string>();
        bool tiered = DriverCache.Tiered;
        long cap = DriverCache.Cap(hardware != null ? hardware.ram : null,tiered);
        bool capChanged = !tiered && prefs.driverCacheCap != cap;
        bool keyChanged = tiered && CacheKey != null && prefs.driverCacheKey != null && prefs.driverCacheKey != CacheKey;
        if ((EnginePidsProbe != null ? EnginePidsProbe() : Product.EnginePids()).Any()) return done;
        if (known.Count == 0) {
            if (tiered && CacheKey != null && prefs.driverCacheKey != CacheKey) { prefs.driverCacheKey = CacheKey; Guard(Persist); }
            return done;
        }
        Func<string,long> size = n => DriverCache.SizeIn(folder,n);
        var due = forced ? known.Where(n => size(n) > 0).ToList() : DriverCache.Due(known,size,cap,capChanged || keyChanged);
        bool all = true;
        long given = 0;
        foreach (string name in due) {
            long bytes; string aside;
            var freeing = DriverCache.Free(folder,name,line => Diagnostics.LauncherLog(home,line),out bytes,out aside);
            if (freeing == DriverCache.Freeing.None) { all = false; continue; }
            done.Add(name);
            string why = forced ? ", by the player" : keyChanged ? ", the engine's shader cache key changed" : capChanged ? ", the cap changed to " + (cap >> 20) + " MB"
                : ", over the threshold of " + (cap >> 20) + " MB";
            if (freeing == DriverCache.Freeing.Deleted) {
                given += bytes;
                Diagnostics.LauncherLog(home,"Driver cache: " + name + " (" + (bytes >> 20) + " MB, " + bytes + " bytes) deleted" + why);
                continue;
            }
            if (prefs.driverCacheAside == null) prefs.driverCacheAside = new Dictionary<string,string>();
            prefs.driverCacheAside[aside] = DateTime.UtcNow.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'",System.Globalization.CultureInfo.InvariantCulture);
            Guard(Persist);
            Diagnostics.LauncherLog(home,"Driver cache: " + name + " renamed " + aside + why + ", deleted at the next start");
        }
        if (given > 0) Diagnostics.LauncherLog(home,"Driver cache: " + given + " bytes (" + (given >> 20) + " MB) given back");
        if (all && prefs.driverCacheCap != cap) { prefs.driverCacheCap = cap; Guard(Persist); }
        if (all && tiered && CacheKey != null && prefs.driverCacheKey != CacheKey) { prefs.driverCacheKey = CacheKey; Guard(Persist); }
        return done;
    }
    internal void DriverCachePrune() { DriverCachePrune(DriverCache.Folder); }
    internal void DriverCachePrune(string folder) {
        if (demo || playing || working) return;
        if ((EnginePidsProbe != null ? EnginePidsProbe() : Product.EnginePids()).Any()) return;
        int count;
        long freed = DriverCache.Purge(folder,prefs.driverCacheAside,line => Diagnostics.LauncherLog(home,line),out count);
        if (count == 0) return;
        Diagnostics.LauncherLog(home,"Driver cache: " + count + " file(s) set aside before deleted, " + freed + " bytes (" + (freed >> 20) + " MB) given back");
        Guard(Persist);
    }
    void DriverCacheRow(Panel card) {
        var clear = Btn(T("driverCacheClear"),delegate {
            if (demo || working) return;
            Ask(T("driverCache"),T("confirmDriverCache"),T("driverCacheClear").TrimEnd('\u2026'),delegate {
                var set = DriverCacheTidy(true);
                Toast(T(set.Count > 0 ? "driverCacheCleared" : "driverCacheNone"),set.Count > 0 ? String.Join(", ",set) : "","info");
            },true);
        },"Button",GlyphOf(0xE74D));
        WhilePlaying(clear);
        Row(card,T("driverCache"),null,clear);
    }
}
}
