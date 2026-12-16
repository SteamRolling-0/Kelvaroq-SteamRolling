// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Linq;

namespace Kelvaroq {
internal static partial class OutputShapes {
    internal static bool ChosenSize { get { return (Environment.GetEnvironmentVariable("KELVAROQ_CHOSEN_SIZE") ?? "").Trim() != "0"; } }

    internal sealed class OutputPlan {
        internal int[] Size, Scene, Stage;
        internal bool Selected;
        internal int[] InterfaceStage(GraphicsSettings g) {
            if (Stage == null) return null;
            if (WideUiOf(g) == "centered") return new[]{3840,2160};
            return Scene[1] < Stage[1] ? Stage : null;
        }
    }

    static bool Supported(int w,int h) {
        return h >= 720 && h <= Lines && w >= 1280 && w <= WidthMost && w % 8 == 0 && w * 9 >= h * 16 && w * 9 <= h * 32;
    }

    static int[] Inside(int[] full,int w,int h) {
        if (full == null)
            return GraphicsSettings.Resolutions.Select(Parse).First(s => s != null && s[0] <= w && s[1] <= h);
        if (SameShape(full[0],full[1],w,h)) return new[]{w,h};
        double scale = Math.Min((double)w / full[0],(double)h / full[1]);
        int width = (int)Math.Round(full[0] * scale,MidpointRounding.AwayFromZero);
        int height = (int)Math.Round(full[1] * scale,MidpointRounding.AwayFromZero);
        if (height < 720) return WideAt(full,720);
        return new[]{Math.Min(w,(width + 4) / 8 * 8),Math.Min(h,(height + 1) / 2 * 2)};
    }

    internal static OutputPlan Plan(GraphicsSettings g,string console,int mw,int mh) {
        return Plan(g,console,mw,mh,ChosenSize);
    }

    internal static OutputPlan Plan(GraphicsSettings g,string console,int mw,int mh,bool enabled) {
        string shape = ShapeOf(g);
        var full = ShapeOutput(shape,mw,mh);
        int? lines = LinesOf(g), width = g.DisplayNumber("width"), height = g.DisplayNumber("height");
        bool pair = width.HasValue && height.HasValue;
        bool native = !pair && !lines.HasValue && g.DisplayValue("shape") != null && full != null
            && mw > 0 && mh > 0 && SameShape(full[0],full[1],mw,mh);
        int w = pair ? width.Value : mw, h = pair ? height.Value : mh;
        if (enabled && (pair || native) && Supported(w,h)) {
            var stage = ShapeOutput(shape,w,h);
            if (stage == null || WideLinesWanted())
                return new OutputPlan { Size = new[]{w,h}, Scene = Inside(stage,w,h), Stage = stage, Selected = true };
        }
        var scene = full == null ? Parse(g.Resolution) ?? ScreenFit(console,mw,mh) : ShapedAt(full,lines);
        return new OutputPlan { Size = scene, Scene = scene, Stage = full };
    }

    internal static void SetSize(GraphicsSettings g,int[] size) {
        g.SetDisplay("width",size == null ? null : (object)size[0]);
        g.SetDisplay("height",size == null ? null : (object)size[1]);
    }

    internal static void ChooseDisplay(GraphicsSettings g,int[] size,bool native) {
        SetSize(g,native && !ChosenSize ? null : size);
        if (ChosenSize) g.SetDisplay("lines",null);
    }

    internal static void ChooseResolution(GraphicsSettings g,string listed,int[] stage,int? lines) {
        if (stage == null) {
            g.Resolution = listed;
            if (ChosenSize) {
                SetSize(g,Parse(listed));
                g.SetDisplay("lines",null);
            }
        } else {
            g.SetDisplay("lines",lines.HasValue ? (object)lines.Value : null);
            if (ChosenSize) SetSize(g,lines.HasValue ? WideAt(stage,lines.Value) : null);
        }
    }
}
}
