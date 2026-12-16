// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;

namespace Kelvaroq {
internal static class Memory38Checks {
    internal static void Run() {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("memory38: " + what); };
        const long G = 1L << 30;
        var en = new Locale("en");
        var file = new[]{@"C:\pagefile.sys 4096 4096"};
        var shortRow = CommitAdvice.Check(24 * G,28 * G,20 * G,file,en);
        need(shortRow.Key == "commit" && shortRow.State == CheckState.Warn,"insufficient commit on 24 GiB");
        need(shortRow.Advice.Contains("System managed size"),"managed size advice");
        var high = CommitAdvice.Check(64 * G,68 * G,60 * G,file,en);
        need(high.State == CheckState.Ok && high.Advice == null,"adequate commit on 64 GiB");
        foreach (int video in new[]{6,8,12,16,24}) {
            var h = Hardware.Sample();
            h.gpus[0].vram = (long)video << 30; h.ram = 32L << 30;
            var t = Tuning.For(h,true);
            need(t != null && t.CardBudget == 0,video + " GB: a fixed card budget written");
            need(video > 8 || t.TextureDetail >= 1,video + " GB: texture_detail " + t.TextureDetail);
            need(video > 8 || t.FrameGeneration == "off",video + " GB: frame generation " + t.FrameGeneration);
        }
        Console.WriteLine("memory38: the page file advised above 16 GB of RAM from a simulated commit limit, no fixed card budget, 8 GB cards without frame generation and at texture_detail 1");
    }
}
}
