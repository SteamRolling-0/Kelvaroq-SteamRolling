// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Globalization;
using System.Text.RegularExpressions;

namespace Kelvaroq {
internal static class CommitAdvice {
    internal const string Switch = "KELVAROQ_PAGEFILE_MARGIN";
    internal const string HeadroomSwitch = "KELVAROQ_PAGEFILE_HEADROOM";
    internal const string LargeFile = "pageFileLarge";
    const long SessionBytes = 31L << 30;
    const long MaxPageBytes = 32L << 30;
    const long ExcessBytes = 24L << 30;

    internal static bool HeadroomOnly {
        get { return Product.Enabled(HeadroomSwitch); }
    }

    static bool Valid(long ram,long limit,long available) {
        return ram > 0 && limit > 0 && available >= 0 && available <= limit;
    }

    internal static long? AvailableNow() {
        long ram, limit, available;
        if (!HardwareProbe.CommitLimit(out ram,out limit,out available) || !Valid(ram,limit,available)) return null;
        return available;
    }

    internal static bool Short(long? available) {
        return available >= 0 && available < SessionBytes;
    }

    internal static string Hint(Locale locale) {
        return HeadroomOnly ? locale.T("commitCloseApps") + " " + locale.T("commitShortAdvice")
            : locale.T("crashHint_pagefile");
    }

    internal static long? FixedBytes(string[] entries) {
        if (entries == null) return null;
        long total = 0;
        foreach (string entry in entries) {
            if (String.IsNullOrWhiteSpace(entry)) continue;
            var m = Regex.Match(entry.Trim(),@"^([a-z?]):\\pagefile\.sys(?:\s+([0-9]+)\s+([0-9]+))?$",
                RegexOptions.IgnoreCase | RegexOptions.CultureInvariant);
            if (!m.Success) return null;
            if (m.Groups[1].Value == "?" || !m.Groups[2].Success) return 0;
            long min, max;
            if (!Int64.TryParse(m.Groups[2].Value,NumberStyles.None,CultureInfo.InvariantCulture,out min)
                || !Int64.TryParse(m.Groups[3].Value,NumberStyles.None,CultureInfo.InvariantCulture,out max)
                || min != max || max > ((Int64.MaxValue - total) >> 20)) return null;
            if (max == 0) return 0;
            total += max << 20;
        }
        return total == 0 ? (long?)null : total;
    }

    internal static bool Warns(HardwareCheck row) {
        return row != null && row.State == CheckState.Warn;
    }

    internal static HardwareCheck Check(long ram,long limit,long available,string[] entries,Locale locale) {
        if (!Product.Enabled(Switch)) return null;
        long? fixedBytes = FixedBytes(entries);
        if (!fixedBytes.HasValue) return null;
        var row = new HardwareCheck { Key = "commit", Glyph = "\uE964", Label = locale.T("checkCommit"), State = CheckState.Ok };
        if (fixedBytes == 0) {
            row.Value = locale.T("commitManaged");
            return row;
        }
        if (!Valid(ram,limit,available)) return null;
        if (HeadroomOnly) {
            if (!Short(available)) {
                row.Value = locale.T("commitFixedOk");
                return row;
            }
            row.Value = locale.T("commitRoomShort");
        } else {
            if (ram > Int64.MaxValue - MaxPageBytes || limit > Int64.MaxValue - SessionBytes) return null;
            long need = Math.Min(limit - available + SessionBytes,ram + MaxPageBytes);
            if (limit < need) {
                row.Value = locale.T("commitRoomShort");
            } else if (fixedBytes.Value - Math.Max(0,need - ram) >= ExcessBytes) {
                row.Key = LargeFile;
                row.Value = locale.T("commitLarge");
            } else {
                row.Value = locale.T("commitRoomOk");
                return row;
            }
        }
        row.State = CheckState.Warn;
        row.Advice = Hint(locale) + " " + locale.T("commitWhere",locale.T("commitPath"));
        return row;
    }
}
}
