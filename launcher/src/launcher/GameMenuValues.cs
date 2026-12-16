// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Globalization;
using System.Linq;

namespace Kelvaroq {
internal static partial class GameMenu {
    internal static MenuSetting Find(string key) { return Settings.FirstOrDefault(s => s.Key == key); }
    internal static string Chosen(GraphicsSettings g,MenuSetting s) {
        switch (s.Key) {
            case "frame_rate": {
                string rate = g.MenuFrameRate;
                return rate == null ? null : rate == "0" ? "unlocked" : rate;
            }
            case "upscaler": return s.Choices.Contains(g.Upscaler) ? g.Upscaler : null;
            case "upscaler_mode": {
                string mode = (g.DlssMode ?? "").Replace('_',' ');
                return s.Choices.Contains(mode) ? mode : null;
            }
            case "render_scale": return g.RenderScale.HasValue ? g.RenderScale.Value.ToString(CultureInfo.InvariantCulture) + "%" : null;
            case "upscaler_sharpening": {
                double v = Math.Max(0,Math.Min(1,g.Sharpen));
                int step = Enumerable.Range(0,GraphicsSettings.Sharpens.Length).OrderBy(i => Math.Abs(GraphicsSettings.Sharpens[i] - v)).First();
                return step == 0 ? "off" : GraphicsSettings.Sharpens[step].ToString("0.#",CultureInfo.InvariantCulture);
            }
            case "frame_generation": return s.Choices.Contains(g.FrameGeneration) ? g.FrameGeneration : null;
            case "frame_generator": return g.FrameGenerator;
            case "reflex": return s.Choices.Contains(g.Reflex) ? g.Reflex : null;
            case "texture_detail": return s.Choices[Math.Max(0,Math.Min(s.Choices.Length - 1,g.TextureDetail))];
            case "draw_distance": return g.DrawDistance + "%";
            case "crowd_density": return g.CrowdDensity + "%";
            case "traffic_density": return g.TrafficDensity + "%";
            default: return g.TitleChoice(s.Key,s.Choices);
        }
    }
    static int Percent(string choice) { return choice == null ? 100 : Int32.Parse(choice.TrimEnd('%'),NumberStyles.None,CultureInfo.InvariantCulture); }
    internal static string Imposed(MenuSetting s,string value) {
        if (s == null || s.Choices == null || value == null) return null;
        string w = value.Trim();
        if (s.Key == "motion_blur") return w == "0" ? "off" : w == "1" ? "on" : null;
        return s.Choices.FirstOrDefault(c => String.Equals(c,w,StringComparison.OrdinalIgnoreCase));
    }
    internal static void Choose(GraphicsSettings g,MenuSetting s,string choice) {
        if (choice != null && !s.Choices.Contains(choice)) throw new ArgumentException(s.Key + ": " + choice);
        switch (s.Key) {
            case "frame_rate": g.MenuFrameRate = choice == "unlocked" ? "0" : choice; break;
            case "upscaler": g.Upscaler = choice ?? "off"; break;
            case "upscaler_mode": g.DlssMode = choice == null ? "quality" : choice.Replace(' ','_'); break;
            case "render_scale":
                g.RenderScale = choice == null ? (int?)null : Int32.Parse(choice.TrimEnd('%'),NumberStyles.None,CultureInfo.InvariantCulture);
                break;
            case "upscaler_sharpening":
                g.Sharpen = choice == null || choice == "off" ? 0 : Double.Parse(choice,NumberStyles.Float,CultureInfo.InvariantCulture);
                break;
            case "frame_generation":
                g.FrameGeneration = choice ?? "off";
                if (g.FrameGeneration == "off") g.FrameGenerator = null;
                break;
            case "frame_generator": g.FrameGenerator = choice; break;
            case "reflex": g.Reflex = choice ?? "off"; break;
            case "texture_detail": g.TextureDetail = choice == null ? 0 : Array.IndexOf(s.Choices,choice); break;
            case "draw_distance": g.DrawDistance = Percent(choice); break;
            case "crowd_density": g.CrowdDensity = Percent(choice); break;
            case "traffic_density": g.TrafficDensity = Percent(choice); break;
            default: g.SetTitleChoice(s.Key,choice); break;
        }
    }
}
}
