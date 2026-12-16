// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;

namespace Kelvaroq {
internal static class CommitAdviceChecks {
    const long G = 1L << 30;

    static void Need(bool ok,string what) {
        if (!ok) throw new InvalidOperationException("commitAdvice: " + what);
    }

    static string[] Fixed(int gib) {
        string mb = (gib * 1024).ToString(CultureInfo.InvariantCulture);
        return new[]{@"C:\pagefile.sys " + mb + " " + mb};
    }

    static void Matrix(Locale locale,bool headroom) {
        foreach (int ram in new[]{16,32,64}) {
            foreach (int file in new[]{4,24,87}) {
                long limit = (ram + file) * G;
                string pc = ram + "/" + file;
                foreach (string entry in new[]{@"?:\pagefile.sys",@"?:\pagefile.sys 0 0",@"C:\pagefile.sys 0 0",@"D:\pagefile.sys"}) {
                    foreach (long free in new[]{0L,limit - 8 * G}) {
                        var auto = CommitAdvice.Check(ram * G,limit,free,new[]{entry},locale);
                        Need(auto != null && auto.State == CheckState.Ok && auto.Advice == null && !CommitAdvice.Warns(auto),
                            "automatic management must stay silent " + pc);
                    }
                }

                var row = CommitAdvice.Check(ram * G,limit,limit - 8 * G,Fixed(file),locale);
                bool shortage = file == 4 && ram < 64;
                bool large = !headroom && (file == 87 || (file == 24 && ram == 64));
                Need(row != null && CommitAdvice.Warns(row) == (shortage || large),"fixed " + pc);
                string adequate = headroom ? "commitFixedOk" : "commitRoomOk";
                Need(row.Value == locale.T(shortage ? "commitRoomShort" : large ? "commitLarge" : adequate),"reason " + pc);
                Need(row.Key == (large ? CommitAdvice.LargeFile : "commit"),"row " + pc);
                var obstacle = StartObstacle.Find(new[]{row},null,"C:",null);
                Need(obstacle.Check == (shortage ? row : null),"start diagnosis " + pc);
                if (!shortage && !large) Need(row.Advice == null,"adequate " + pc);
            }
        }
    }

    static void Languages(bool headroom) {
        var labels = new Dictionary<string,string> {
            {"en","System managed size"}, {"fr","Taille gérée par le système"}, {"es","Tamaño administrado por el sistema"},
            {"de","Vom System verwaltete Größe"}, {"it","Dimensioni gestite dal sistema"},
            {"pt-BR","Tamanho gerenciado pelo sistema"}, {"ru","Размер по выбору системы"},
            {"pl","Rozmiar kontrolowany przez system"}, {"zh-CN","系统管理的大小"}
        };
        foreach (string code in Locale.Codes) {
            var l = new Locale(code);
            var low = CommitAdvice.Check(16 * G,20 * G,12 * G,Fixed(4),l);
            var large = CommitAdvice.Check(64 * G,88 * G,80 * G,Fixed(24),l);
            string hint = headroom ? l.T("commitCloseApps") + " " + l.T("commitShortAdvice") : l.T("crashHint_pagefile");
            Need(hint.Contains(labels[code]) && low.Advice == hint + " " + l.T("commitWhere",l.T("commitPath"))
                && large.Advice == (headroom ? null : low.Advice) && low.Value != large.Value,code + " recommendation");
            Need(!(low.Advice + low.Value + large.Value + l.T("commitGateBody")).Any(Char.IsDigit),code + " numeric advice");
            Need(!l.Strings.Keys.Any(k => k.StartsWith("adviceCommit",StringComparison.Ordinal)),code + " retired advice");
        }
    }

    internal static void Run() {
        var en = new Locale("en");
        const long margin = 31 * G;
        Need(CommitAdvice.HeadroomOnly,"default");
        var ample = CommitAdvice.Check(32 * G,64 * G,51 * G,Fixed(32),en);
        Need(ample.State == CheckState.Ok && ample.Advice == null,"keep a sufficient fixed file");
        Need(!CommitAdvice.Warns(CommitAdvice.Check(16 * G,48 * G,margin,Fixed(32),en)),"exact session margin");
        Need(CommitAdvice.Warns(CommitAdvice.Check(16 * G,48 * G,margin - 1,Fixed(32),en)),"one byte short despite file size");
        Need(CommitAdvice.Warns(CommitAdvice.Check(64 * G,151 * G,0,Fixed(87),en)),"exhausted large file");
        Matrix(en,true);
        Languages(true);
        var mixed = new[]{Fixed(87)[0],@"D:\pagefile.sys 0 0"};
        Need(!CommitAdvice.Warns(CommitAdvice.Check(16 * G,103 * G,0,mixed,en)),"managed drive takes precedence");
        var split = new[]{@"C:\pagefile.sys 12288 12288",@"d:\PAGEFILE.SYS  12288 12288"};
        Need(CommitAdvice.Check(64 * G,88 * G,80 * G,split,en).State == CheckState.Ok,"adequate across drives");
        foreach (string entry in new[]{"","bad",@"C:\pagefile.sys 2048 4096",@"C:\pagefile.sys 0 4096",
            @"C:\pagefile.sys 4096 x",@"C:\pagefile.sys 99999999999999 99999999999999"}) {
            Need(CommitAdvice.Check(16 * G,20 * G,0,new[]{entry},en) == null,"unknown or variable " + entry);
        }
        Need(CommitAdvice.Check(16 * G,20 * G,0,null,en) == null,"unreadable registry");
        Need(CommitAdvice.Check(0,20 * G,0,Fixed(4),en) == null && CommitAdvice.Check(16 * G,0,0,Fixed(4),en) == null
            && CommitAdvice.Check(16 * G,20 * G,-1,Fixed(4),en) == null && CommitAdvice.Check(16 * G,20 * G,21 * G,Fixed(4),en) == null,
            "inconsistent sample");
        Need(!CommitAdvice.Warns(CommitAdvice.Check(16 * G,40 * G,31 * G,Fixed(24),en)),"exact session margin");
        Need(CommitAdvice.Warns(CommitAdvice.Check(16 * G,40 * G,31 * G - 1,Fixed(24),en)),"one byte short");
        Environment.SetEnvironmentVariable(CommitAdvice.HeadroomSwitch,"0");
        try {
            Matrix(en,false);
            Languages(false);
            Need(CommitAdvice.Check(64 * G,88 * G,80 * G,split,en).Key == CommitAdvice.LargeFile,"sum across drives");
            Need(!CommitAdvice.Warns(CommitAdvice.Check(16 * G,48 * G,0,Fixed(32),en)),"capped need");
            Need(CommitAdvice.Warns(CommitAdvice.Check(16 * G,48 * G - 1,0,Fixed(32),en)),"one byte below cap");
            Need(!CommitAdvice.Warns(CommitAdvice.Check(64 * G,87 * G,79 * G,Fixed(23),en)),"below excess threshold");
        } finally { Environment.SetEnvironmentVariable(CommitAdvice.HeadroomSwitch,null); }

        Environment.SetEnvironmentVariable(CommitAdvice.Switch,"0");
        Need(CommitAdvice.Check(16 * G,20 * G,0,Fixed(4),en) == null
            && CommitAdvice.Check(64 * G,88 * G,80 * G,Fixed(24),en) == null,"switch off");
        Console.WriteLine("commitAdvice: session headroom, fixed sizes, managed silent, 7 languages, fallback");
    }
}
}
