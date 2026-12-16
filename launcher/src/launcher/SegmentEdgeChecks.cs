// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Linq;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Documents;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Imaging;

namespace Kelvaroq {
internal sealed partial class Shell {
    static void CheckSegment(bool ok,string detail) {
        if (!ok) throw new InvalidOperationException("segmentEdge: " + detail);
    }

    internal static void SegmentEdgeChecks(string home) {
        UiContext();
        var saved = Environment.GetEnvironmentVariable(SegmentTrack.Switch);
        var rendering = RenderOptions.ProcessRenderMode;
        bool still = Motion.Still;
        try {
            RenderOptions.ProcessRenderMode = RenderMode.SoftwareOnly;
            Motion.Still = true;
            Environment.SetEnvironmentVariable(SegmentTrack.Switch,null);
            CheckSegment(SegmentTrack.Enabled,"right edge by default");
            foreach (bool night in new[]{true,false}) {
                var shell = new Shell(home,new Preferences { onboarded = true, language = "en", theme = night ? "dark" : "light" },true);
                try {
                    CheckSegment(shell.pal.Dark == night,"theme");
                    foreach (double scale in new[]{1.0,1.25,1.5}) {
                        int lost = 0;
                        foreach (string kind in new[]{"marked","plain","locked","tabs"})
                        for (int selected = 0; selected < 3; selected++) {
                            Environment.SetEnvironmentVariable(SegmentTrack.Switch,"1");
                            var sizes = shell.CheckSegmentRow(kind,selected,scale,true,ref lost);
                            Environment.SetEnvironmentVariable(SegmentTrack.Switch,"0");
                            var legacy = shell.CheckSegmentRow(kind,selected,scale,false,ref lost);
                            CheckSegment(sizes.SequenceEqual(legacy),"changed control size or line breaks");
                        }
                        Console.WriteLine("segmentEdge: {0} {1}% 24 pairs, legacy right edge losses {2}",night ? "dark" : "light",scale * 100,lost);
                    }
                } finally { shell.Close(); }
            }
        } finally {
            Environment.SetEnvironmentVariable(SegmentTrack.Switch,saved);
            Motion.Still = still;
            RenderOptions.ProcessRenderMode = rendering;
        }
    }

    Size[] CheckSegmentRow(string kind,int selected,double scale,bool enabled,ref int lost) {
        var card = new StackPanel { Background = P("Surface"), UseLayoutRounding = UseLayoutRounding,
            SnapsToDevicePixels = SnapsToDevicePixels, Language = Language };
        TextElement.SetFontFamily(card,TextFace);
        TextOptions.SetTextFormattingMode(card,TextFormattingMode.Ideal);
        pal.Publish(card.Resources);
        var setting = Setting(SegmentSetting);
        var labels = new[]{M("menu.hint.default"),M("off"),M("on")};
        string name = GameMenu.Label(setting,locale.Code,false);
        int locked = selected == 1 ? 2 : 1;
        if (kind == "locked") {
            var reasons = new string[3]; reasons[locked] = T("whilePlaying");
            Opt(card,name,"live",null,LockedSegments(name,labels,selected,reasons,delegate {},true));
        } else if (kind == "tabs") {
            var marks = new string[3]; marks[selected] = "S·X";
            Opt(card,name,"live",null,Segmented(name,labels,selected,delegate {},marks:marks,wrap:false));
        } else {
            consoleValues = DemoConsoleValues();
            if (kind == "marked") foreach (var profile in consoleValues.Values) profile[setting.Key] = "on";
            var graphics = GraphicsSettings.Defaults();
            graphics.SetTitleChoice(setting.Key,selected == 0 ? null : setting.Choices[selected - 1]);
            TitleRow(card,setting,graphics,true);
        }
        var frame = LogicalAll<Border>(card).Single(b => b.Child is Panel && NameOf(b) == name);
        var row = (Panel)frame.Child;
        var buttons = row.Children.Cast<RadioButton>().ToArray();
        CheckSegment(enabled ? frame is SegmentTrack : frame.GetType() == typeof(Border),"switch");
        CheckSegment((kind == "tabs" ? row is StackPanel : row is WrapPanel) && buttons.Length == 3
            && buttons.Single(b => b.IsChecked == true) == buttons[selected],"selection");
        if (kind == "locked")
            CheckSegment(!buttons[locked].IsEnabled && ToolTipService.GetShowOnDisabled(buttons[locked])
                && AutomationProperties.GetHelpText(buttons[locked]) == T("whilePlaying"),"locked choice");
        if (kind == "marked" || kind == "tabs") {
            int marked = kind == "tabs" ? selected : 2;
            CheckSegment(LogicalTexts(buttons[marked]).SequenceEqual(new[]{labels[marked],"S·X"})
                && NameOf(buttons[marked]) == labels[marked] + ", " + MarkName("S·X"),"console mark");
        }
        else CheckSegment((string)buttons[2].Content == labels[2],"plain label");

        var sizes = new Size[8];
        double width = 640;
        card.Measure(new Size(width,Double.PositiveInfinity));
        VisualTreeHelper.SetRootDpi(card,new DpiScale(scale,scale));
        foreach (var child in Below<UIElement>(card)) child.InvalidateMeasure();
        card.InvalidateMeasure();
        for (int pass = 0; pass < 2; pass++) {
            card.Measure(new Size(width,Double.PositiveInfinity));
            card.Arrange(new Rect(0,0,width,card.DesiredSize.Height));
            card.UpdateLayout();
            string where = kind + " choice=" + selected + " width=" + width + " dpi=" + scale * 96 + " enabled=" + enabled;
            var active = buttons[selected];
            var face = (Border)active.Template.FindName("Face",active);
            var wash = (Border)active.Template.FindName("Wash",active);
            var ring = (Border)active.Template.FindName("Ring",active);
            CheckSegment(active.IsEnabled && active.Focusable && active.IsTabStop && wash.Opacity == 0
                && ring.Visibility == Visibility.Collapsed && face.RenderSize == active.RenderSize,where + " template");
            CheckSegment(row.UseLayoutRounding && row.SnapsToDevicePixels,where + " layout rounding and pixel snapping");
            foreach (var element in new FrameworkElement[]{card,frame,row,active,face}) {
                var dpi = VisualTreeHelper.GetDpi(element);
                CheckSegment(dpi.DpiScaleX == scale && dpi.DpiScaleY == scale,where + " DPI "
                    + element.GetType().Name + " " + element.Name + " actual=" + dpi.PixelsPerInchX + "x" + dpi.PixelsPerInchY);
            }
            bool wrapped = buttons[2].TranslatePoint(new Point(),row).Y > buttons[0].TranslatePoint(new Point(),row).Y + 1;
            CheckSegment(wrapped == (pass == 1 && kind != "tabs"),where + " wrap");
            sizes[4 * pass] = frame.RenderSize;
            for (int i = 0; i < buttons.Length; i++) sizes[4 * pass + i + 1] = buttons[i].RenderSize;
            var slot = LayoutInformation.GetLayoutSlot(row);
            var clip = VisualTreeHelper.GetClip(row);
            string info = where + " panel=" + row.DesiredSize.Width + " slot=" + slot.Width
                + " clip=" + (clip == null ? "none" : clip.Bounds.ToString());
            if (kind == "marked" && selected == 2 && pass == 0) Console.WriteLine("segmentEdge: " + info);
            if (!CheckSegmentPixels(card,frame,face,scale,info)) {
                CheckSegment(!enabled,"Face right pixels (outer frame intact) " + info);
                Console.WriteLine("segmentEdge: legacy " + info);
                lost++;
            }
            if (enabled) {
                var hit = VisualTreeHelper.HitTest(card,active.TranslatePoint(new Point(active.ActualWidth - 0.5 / scale,active.ActualHeight / 2),card));
                CheckSegment(hit != null && (hit.VisualHit == active || active.IsAncestorOf(hit.VisualHit)),info + " hit");
                if (kind == "marked" && selected == 2 && pass == 0 && scale == 1) {
                    slot.Width = row.DesiredSize.Width - 1;
                    row.Arrange(slot);
                    CheckSegment(!CheckSegmentPixels(card,frame,face,scale,info),"one-pixel layout clip not reproduced");
                    ((SegmentTrack)frame).FitRow(frame.ActualWidth);
                    CheckSegment(CheckSegmentPixels(card,frame,face,scale,info),"one-pixel layout clip not recovered");
                }
            }
            width = Math.Ceiling(frame.ActualWidth + (kind == "tabs" ? 16 : -buttons[2].ActualWidth / 2));
        }
        return sizes;
    }

    static Color SegmentOver(Color ink,Color background) {
        Func<byte,byte,byte> channel = (a,b) => (byte)((a * ink.A + b * (255 - ink.A) + 127) / 255);
        return Color.FromRgb(channel(ink.R,background.R),channel(ink.G,background.G),channel(ink.B,background.B));
    }

    bool CheckSegmentPixels(FrameworkElement card,Border frame,Border face,double scale,string info) {
        int w = (int)Math.Ceiling(card.ActualWidth * scale), h = (int)Math.Ceiling(card.ActualHeight * scale);
        var image = new RenderTargetBitmap(w,h,96 * scale,96 * scale,PixelFormats.Pbgra32);
        image.Render(card);
        var pixels = new byte[4 * w * h];
        image.CopyPixels(pixels,4 * w,0);
        Func<int,int,Color,bool> matches = (x,y,color) => {
            int i = 4 * (y * w + x);
            return pixels[i+3] == 255 && Math.Abs(pixels[i] - color.B) <= 6
                && Math.Abs(pixels[i+1] - color.G) <= 6 && Math.Abs(pixels[i+2] - color.R) <= 6;
        };
        Func<double,int> px = dip => (int)Math.Round(dip * scale);
        Rect outer = frame.TransformToAncestor(card).TransformBounds(new Rect(frame.RenderSize));
        Rect inner = face.TransformToAncestor(card).TransformBounds(new Rect(face.RenderSize));
        int start = px(outer.Left), end = px(outer.Right) - 1, left = px(inner.Left), right = px(inner.Right) - 1;
        CheckSegment(start >= 0 && end < w && left - start >= 3 && end - right >= 3,info + " frame clearance");
        Color edge = SegmentOver(pal["AccentEdge"],pal["Field"]), fill = SegmentOver(pal["AccentSoft"],pal["Field"]);
        Color outline = SegmentOver(pal["Edge"],pal["Surface"]);
        bool intact = true;
        for (int line = 2; line <= 6; line++) {
            int y = px(inner.Top + inner.Height * line / 8);
            CheckSegment(matches(start,y,outline) && matches(end,y,outline),info + " outer frame");
            CheckSegment(matches(left + 5,y,fill) && matches(right - 5,y,fill),info + " Face fill");
            CheckSegment(matches(left,y,edge) || matches(left + 1,y,edge),info + " Face left pixels");
            intact &= matches(right,y,edge) || matches(right - 1,y,edge);
        }
        return intact;
    }
}
}
