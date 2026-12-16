// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.IO;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void Intensity38Checks(string root) {
        UiContext();
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("intensity38: " + what); };
        string home = Path.Combine(root,"intensity38"); Directory.CreateDirectory(home);
        var p = new Preferences { onboarded = true, language = "en" };
        var shell = new Shell(home,p,true);
        Demo.Fill(p);
        int processors = Environment.ProcessorCount;
        int calls = 0, calm = -1, now = -1, clocks = 0;
        bool clock = false;
        Precompile.SetWorkersProbe = (c,n) => { calls++; calm = c; now = n; };
        Precompile.SetClockProbe = f => { clocks++; clock = f; };
        int normalComplete = Precompile.CompleteCores ? Precompile.Workers("quiet",processors) : Precompile.Workers("gentle",processors);
        try {
            shell.warmGame = null; shell.IntensityChanged();
            need(calls == 0 && clocks == 0,"nothing without a preparation under way");
            shell.warmGame = p.library[0];
            shell.warmFull = true; shell.warmThenPlay = null; p.warmMode = "fast"; shell.IntensityChanged();
            need(calls == 1 && calm == 0 && now == 0,"a Complete at Maximum: " + calm + "," + now);
            need(clocks == 1 && clock == Precompile.FullClock("fast"),"the clock at Maximum");
            p.warmMode = "gentle"; shell.IntensityChanged();
            need(calm == Precompile.Workers("gentle",processors) && now == calm,"a Complete at Discreet: " + calm + "," + now);
            need(clocks == 2 && !clock,"the clock at Discreet");
            p.warmMode = "quiet"; shell.IntensityChanged();
            need(calm == normalComplete && now == calm,"a Complete at Normal: " + calm + "," + now);
            need(clocks == 3 && clock == Precompile.FullClock("quiet"),"the clock at Normal");
            shell.warmThenPlay = p.library[0]; shell.IntensityChanged();
            need(calm == normalComplete && now == 0,"a player waiting for a Complete: " + calm + "," + now);
            p.warmMode = "gentle"; shell.IntensityChanged();
            need(calm == Precompile.Workers("gentle",processors) && now == calm,"a player waiting for a Complete at Discreet: " + calm + "," + now);
            shell.warmFull = false; shell.warmThenPlay = p.library[0]; p.warmMode = "quiet"; shell.IntensityChanged();
            need(calm == Precompile.Workers("quiet",processors) && now == 0,"a player waiting: " + calm + "," + now);
            shell.warmThenPlay = null; shell.IntensityChanged();
            need(calm == Precompile.Workers("quiet",processors) && now == calm,"an Essential nobody waits for: " + calm + "," + now);
        } finally { Precompile.SetWorkersProbe = null; Precompile.SetClockProbe = null; shell.warmGame = null; }
        Console.WriteLine("intensity38: a change of intensity reaches a Complete, an Essential and a player waiting, Maximum lifts a Complete, a player waiting for a Complete takes an Essential's workers");
    }
}
}
