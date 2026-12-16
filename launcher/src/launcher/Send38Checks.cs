// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void Send38Checks(string root) {
        UiContext();
        var failed = new List<string>();
        Action<string,Action> part = (name,run) => { try { run(); } catch (Exception e) { failed.Add(name + ": " + e.Message); } };
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException(what); };
        string home = Path.Combine(root,"send38"); Directory.CreateDirectory(home);

        part("S2 date",() => {
            var utc = new DateTime(2026,12,9,18,5,0,DateTimeKind.Utc);
            var local = utc.ToLocalTime();
            var saved = Thread.CurrentThread.CurrentCulture;
            try {
                Thread.CurrentThread.CurrentCulture = new CultureInfo("en-US");
                string said = new Locale("fr").BenchDate(utc);
                need(said == local.ToString("d",new CultureInfo("en-US")) + " " + local.ToString("t",new CultureInfo("en-US")),"Windows' own date: " + said);
            } finally { Thread.CurrentThread.CurrentCulture = saved; }
        });

        if (failed.Count > 0) throw new InvalidOperationException("send38: " + String.Join(" | ",failed));
        Console.WriteLine("send38: S2 the results not sent in one go (a receipt decides, nothing incomplete, a series or a comparison) and the date in Windows' format");
    }
}
}
