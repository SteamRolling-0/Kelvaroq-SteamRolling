// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Globalization;
using System.Linq;
using System.Text;
using System.Windows;
using System.Windows.Media;

namespace Kelvaroq {
internal static class TextChecks {
    static void Check(bool ok,string what) { if (!ok) throw new InvalidOperationException("textFit: " + what); }
    internal static void Run() {
        string sample = "ĄąĆćĘęŁłŃńÓóŚśŹźŻż System language Português (Brasil) Español Français Ägypten gjpqy() Системный язык Русский Ёжик дружу уф";
        double listLine = Tokens.Number("control.listLine");
        if (InterfaceLanguages.Extended) {
            string family = Theme.ChineseFaces.Split(',').Select(name => name.Trim()).FirstOrDefault(name => {
                GlyphTypeface actual;
                return new Typeface(name).TryGetGlyphTypeface(out actual)
                    && "简体中文帧生成光线追踪".All(c => actual.CharacterToGlyphMap.ContainsKey(c) && actual.CharacterToGlyphMap[c] != 0);
            });
            Console.WriteLine(family == null ? "textFit: Chinese font unavailable" : "textFit: Chinese glyphs in " + family);
            foreach (var face in new[]{ Theme.Text, Theme.Display, Theme.Mono }) {
                Check(face.Source.Contains("Microsoft YaHei UI"),"Chinese fallback");
                var type = new Typeface(face,FontStyles.Normal,FontWeights.SemiBold,FontStretches.Normal);
                var label = new FormattedText("简体中文 帧生成 光线追踪",CultureInfo.GetCultureInfo("zh-CN"),
                    FlowDirection.LeftToRight,type,13.5,Brushes.Black,1.0);
                var bounds = label.BuildGeometry(new Point()).Bounds;
                Check(!bounds.IsEmpty && bounds.Top >= -0.5 && bounds.Bottom <= label.Height + 0.5
                    && bounds.Height <= listLine,"Chinese list entry in " + face.Source);
            }
        }
        foreach (var face in new[]{ Tuple.Create("text",Theme.Text), Tuple.Create("display",Theme.Display),
                Tuple.Create("text-plain",Theme.TextPlain), Tuple.Create("display-plain",Theme.DisplayPlain) })
            foreach (var weight in new[]{ FontWeights.Medium, FontWeights.SemiBold, FontWeights.Bold })
                foreach (double size in new[]{ 12.0, 12.5, 13.0, 13.5, 14.0, 15.0 }) {
                    double lift = Theme.TextLift(face.Item2,weight,size);
                    var typeface = new Typeface(face.Item2,FontStyles.Normal,weight,FontStretches.Normal);
                    var text = new FormattedText(sample,CultureInfo.InvariantCulture,FlowDirection.LeftToRight,typeface,size,Brushes.Black,1.0);
                    var ink = text.BuildGeometry(new Point()).Bounds;
                    double below = listLine * (text.Height - text.Baseline) / text.Height, reach = ink.Bottom - text.Baseline;
                    Console.Write(face.Item1 + " " + weight + " " + size.ToString(CultureInfo.InvariantCulture) + ": line " + text.Height.ToString("0.00") + ", baseline " + text.Baseline.ToString("0.00")
                        + ", ink " + ink.Top.ToString("0.00") + ".." + ink.Bottom.ToString("0.00") + ", lift " + lift.ToString("0.00") + " (device px at 100/125/150 %: "
                        + String.Join("/",new[]{ 1.0, 1.25, 1.5 }.Select(z => Math.Round(lift * z).ToString(CultureInfo.InvariantCulture))) + ")"
                        + (size == 13.5 ? ", list line " + listLine + ": room " + below.ToString("0.00") + " for " + reach.ToString("0.00") : "") + "\n");
                    Check(lift >= 0 && lift <= size * 0.2,face.Item1 + " " + size + ": lift " + lift);
                    Check(ink.Bottom <= text.Height + 0.5,face.Item1 + " " + size + ": ink " + ink.Bottom.ToString("0.00") + " below its line " + text.Height.ToString("0.00"));
                    if (size == 13.5) Check(reach <= below,"list line " + listLine + " leaves " + below.ToString("0.00") + " below the baseline for " + reach.ToString("0.00"));
                }
    }
}
}
