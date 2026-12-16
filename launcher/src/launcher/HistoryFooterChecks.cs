// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Globalization;
using System.Linq;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Imaging;

namespace Kelvaroq {
internal sealed partial class Shell {
    static void CheckFooter(bool ok,string what) {
        if (!ok) throw new InvalidOperationException("historyFooter: " + what);
    }

    internal static void HistoryFooterChecks(string home) {
        RenderOptions.ProcessRenderMode = System.Windows.Interop.RenderMode.SoftwareOnly;
        UiContext();
        bool still = Motion.Still;
        string previous = Environment.GetEnvironmentVariable(HistoryFooterSwitch);
        try {
            Motion.Still = true;
            Environment.SetEnvironmentVariable(HistoryFooterSwitch,null);
            CheckFooter(HistoryFooterEnabled,"focus ring space by default");
            foreach (string theme in new[]{"dark","light"})
                foreach (int percent in new[]{100,125,150})
                    foreach (string lang in new[]{"en","fr"}) {
                        var shell = new Shell(home,new Preferences { onboarded = true, language = lang, theme = theme },true);
                        try {
                            var check = new FooterCheck(shell,percent);
                            foreach (string shot in FooterShots)
                                foreach (bool enabled in new[]{true,false}) check.Run(shot,enabled);
                            Console.WriteLine("historyFooter: {0} {1} {2}% {3} frames, legacy losses {4}",
                                lang,theme,percent,check.Frames,check.Losses);
                        } finally { shell.Close(); }
                    }
            HistoryKeyboard(home);
        } finally {
            Environment.SetEnvironmentVariable(HistoryFooterSwitch,previous);
            Motion.Still = still;
        }
    }

    static void HistoryKeyboard(string home) {
        Environment.SetEnvironmentVariable(HistoryFooterSwitch,"1");
        var shell = new Shell(home,new Preferences { onboarded = true, language = "fr" },true);
        try {
            shell.Show();
            shell.benchShot = "bench-history-seven";
            shell.ShowBenchHistory(shell.prefs.library[0]);
            shell.UpdateLayout();
            var shade = shell.overlay.Children.OfType<Grid>().Last();
            var buttons = Below<HistoryActionSlot>(shade).Select(s => (Button)s.Child).ToArray();
            var choices = Below<CheckBox>(shade).Where(b => b.IsEnabled).Take(2).ToArray();
            foreach (var choice in choices) choice.IsChecked = true;
            CheckFooter(buttons[0].IsEnabled && buttons[0].Focus(),"focus Compare");
            for (int i = 1; i < buttons.Length; i++) {
                buttons[i - 1].MoveFocus(new TraversalRequest(FocusNavigationDirection.Next));
                CheckFooter(buttons[i].IsKeyboardFocused,"Tab " + i);
            }
            var escape = new KeyEventArgs(Keyboard.PrimaryDevice,PresentationSource.FromVisual(shade),0,Key.Escape) {
                RoutedEvent = Keyboard.KeyDownEvent };
            buttons.Last().RaiseEvent(escape);
            CheckFooter(escape.Handled && !shell.overlay.Children.Contains(shade),"Escape");
            Console.WriteLine("historyFooter: Tab and Escape passed");
        } finally { shell.Close(); }
    }

    sealed class FooterCheck {
        readonly Shell shell;
        readonly DpiScale initialDpi;
        readonly double scale;
        readonly string screen;
        ScrollViewer dialog;
        StackPanel content;
        WrapPanel panel;
        Button[] buttons;
        bool enabled;
        string where;
        internal int Frames, Losses;

        public FooterCheck(Shell window,int percent) {
            shell = window;
            scale = percent / 100.0;
            screen = shell.locale.Code + (shell.dark ? " dark " : " light ") + percent + "%";
            shell.root.UseLayoutRounding = true;
            shell.root.SnapsToDevicePixels = true;
            initialDpi = VisualTreeHelper.GetDpi(shell.root);
        }

        void Layout(double width,double height) {
            shell.view = new Size(width,height);
            for (int pass = 0; pass < 2; pass++) {
                shell.root.Measure(shell.view);
                shell.root.Arrange(new Rect(shell.view));
                shell.root.UpdateLayout();
            }
        }

        internal void Run(string shot,bool on) {
            enabled = on;
            Environment.SetEnvironmentVariable(HistoryFooterSwitch,on ? "1" : "0");
            where = screen + " " + shot + " enabled=" + on;
            CheckFooter(HistoryFooterEnabled == on,"switch " + where);
            Layout(1120,920);
            shell.benchShot = shot;
            shell.ShowBenchHistory(shell.prefs.library[0]);
            Layout(1120,920);
            VisualTreeHelper.SetRootDpi(shell.root,new DpiScale(scale,scale));
            foreach (var element in Below<UIElement>(shell.root)) element.InvalidateMeasure();
            shell.root.InvalidateMeasure();
            Layout(1120,920);
            var shade = shell.overlay.Children.OfType<Grid>().Last();
            dialog = Below<ScrollViewer>(shade).First();
            content = (StackPanel)dialog.Content;
            panel = content.Children.OfType<WrapPanel>().Single();
            buttons = Below<Button>(panel).ToArray();
            bool empty = shot == "bench-history-empty";
            string[] names = {shell.T("benchCompare"),shell.T("benchHistoryExport"),shell.T("close")};
            CheckFooter(buttons.Select(AutomationProperties.GetName).SequenceEqual(names),"order " + where);
            CheckFooter(buttons.All(b => b.Focusable && b.IsTabStop && b.FocusVisualStyle != null && VisibleInLayout(b))
                && !buttons[0].IsEnabled && buttons[1].IsEnabled == !empty && buttons.Last().IsEnabled,"keyboard targets " + where);
            CheckFooter(Below<CheckBox>(content).Count(b => b.IsEnabled) == (empty ? 0 : 7),"demo runs " + where);
            CheckFooter(panel.Children.Cast<UIElement>().All(b => on ? b is HistoryActionSlot : b is Button)
                && content.Margin.Bottom == (on ? 0 : Theme.RingRoom),"ring placement " + where);
            CheckFooter(dialog.ScrollableHeight == 0,"initial height " + where);
            Frame("loaded",1);

            double width = Math.Max(buttons[0].DesiredSize.Width,buttons.Skip(1).Sum(b => b.DesiredSize.Width)) + 4;
            panel.MaxWidth = width;
            Layout(960,empty ? 180 : 337);
            Bottom();
            Frame("wrapped",2);
            panel.ClearValue(FrameworkElement.MaxWidthProperty);
            Layout(1104,empty ? 174 : 365);
            Bottom();
            Frame("restored",1);
            buttons.Last().RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
            CheckFooter(!shell.overlay.Children.Contains(shade),"close " + where);
            VisualTreeHelper.SetRootDpi(shell.root,initialDpi);
        }

        void Bottom() {
            var lists = Below<ScrollViewer>(content).ToArray();
            foreach (var list in lists) list.ScrollToBottom();
            dialog.ScrollToBottom();
            shell.root.UpdateLayout();
            CheckFooter(dialog.ScrollableHeight > 0 && Math.Abs(dialog.VerticalOffset - dialog.ScrollableHeight) < 0.01,
                "scroll end " + where);
            CheckFooter(lists.All(s => Math.Abs(s.VerticalOffset - s.ScrollableHeight) < 0.01),"list end " + where);
        }

        Rect Bounds(FrameworkElement item) {
            return item.TransformToAncestor(shell.root).TransformBounds(new Rect(item.RenderSize));
        }
        int Pixel(double dip) { return (int)Math.Round(dip * scale); }

        void CheckDpi(Visual item,string at) {
            var dpi = VisualTreeHelper.GetDpi(item);
            CheckFooter(Math.Abs(dpi.DpiScaleX - scale) < 0.001 && Math.Abs(dpi.DpiScaleY - scale) < 0.001,
                String.Format(CultureInfo.InvariantCulture,"dpi {0} {1} received {2:F3} x {3:F3}",
                    at,item.GetType().Name,dpi.DpiScaleX,dpi.DpiScaleY));
        }

        void Frame(string step,int lines) {
            string at = where + " " + step;
            var viewport = (ScrollContentPresenter)dialog.Template.FindName("PART_ScrollContentPresenter",dialog);
            CheckFooter(panel.UseLayoutRounding,"layout rounding " + at);
            CheckDpi(shell.root,at);
            CheckDpi(viewport,at);
            CheckDpi(panel,at);
            foreach (var element in Below<FrameworkElement>(panel)) CheckDpi(element,at);
            var rows = buttons.Select(b => Bounds(b)).ToArray();
            CheckFooter(rows.Select(r => Pixel(r.Top)).Distinct().Count() == lines,"line count " + at);
            double last = rows.Max(r => r.Bottom);
            var visible = Bounds(viewport);
            double room = visible.Bottom - last;
            CheckFooter(last <= shell.view.Height + 0.01 && rows.All(r => r.Top >= visible.Top - 0.01
                && r.Left >= 0 && r.Right <= shell.view.Width && r.Height > 0
                && r.Left >= visible.Left - 0.01 && r.Right <= visible.Right + 0.01),"visible rows " + at);
            var bitmap = new RenderTargetBitmap(Pixel(shell.view.Width),Pixel(shell.view.Height),96 * scale,96 * scale,PixelFormats.Pbgra32);
            bitmap.Render(shell.root);
            var pixels = new byte[bitmap.PixelWidth * bitmap.PixelHeight * 4];
            bitmap.CopyPixels(pixels,bitmap.PixelWidth * 4,0);
            Frames++;
            foreach (int i in new[]{1,0}) {
                var button = buttons[i];
                var face = (Chamfer)button.Template.FindName("Face",button);
                var rect = Bounds(face);
                var label = Below<TextBlock>(button).Single(t => t.Text == AutomationProperties.GetName(button));
                var text = Bounds(label);
                CheckFooter(text.Height > 0 && rect.Contains(text) && text.Bottom < rect.Bottom - 1
                    && (i == 0 || HasInk(pixels,bitmap.PixelWidth,text)),"label " + at);
                bool intact = Edge(pixels,bitmap.PixelWidth,rect,i == 0);
                string clip = BottomClip(face);
                var slot = LayoutInformation.GetLayoutSlot(button);
                string name = i == 1 ? "Export" : "Compare";
                Console.WriteLine(String.Format(CultureInfo.InvariantCulture,
                    "footer {0} {1} desired={2:F2} slot={3:F2} face={4:F2} panel={5:F2}/{6:F2} end={7:F2} room={8:F2} clip={9} pixels={10}",
                    at,name,button.DesiredSize.Height,slot.Height,rect.Height,panel.DesiredSize.Height,panel.ActualHeight,last,room,clip,intact));
                if (enabled) CheckFooter(intact,"bottom pixels " + name + " " + at);
                else if (!intact) Losses++;
                if (enabled) CheckFooter(clip == "none" && Math.Abs(slot.Height - button.DesiredSize.Height) < 0.01
                    && Math.Abs(rect.Height - button.ActualHeight) < 0.01 && rect.Height >= button.MinHeight - 0.01,
                    "button bounds " + name + " " + at);
            }
            if (enabled) {
                double offset = Tokens.Number("shape.focusRing.offset");
                CheckFooter(room >= offset - 0.01 && Bounds(content).Bottom >= last + offset - 0.01
                    && Bounds(panel).Bottom >= last + offset - 0.01,"last focus ring " + at);
                foreach (var button in buttons) {
                    double gap = Bounds((HistoryActionSlot)button.Parent).Bottom - Bounds(button).Bottom;
                    CheckFooter(Pixel(gap) == (int)Math.Ceiling(Theme.RingRoom * scale),"row reserve " + at);
                }
            }
        }

        string BottomClip(Chamfer face) {
            var point = new Point(face.ActualWidth / 2,face.ActualHeight - 0.5 / scale);
            for (Visual v = face; v != null; v = VisualTreeHelper.GetParent(v) as Visual) {
                var clip = VisualTreeHelper.GetClip(v);
                if (clip != null && !clip.FillContains(v == face ? point : face.TransformToAncestor(v).Transform(point)))
                    return v.GetType().Name;
            }
            return "none";
        }

        bool HasInk(byte[] pixels,int width,Rect text) {
            Color surface = shell.pal["Surface"];
            for (int y = Pixel(text.Top); y < Pixel(text.Bottom); y++)
                for (int x = Pixel(text.Left); x < Pixel(text.Right); x++)
                    if (Distance(Read(pixels,width,x,y),surface) > 40) return true;
            return false;
        }

        bool Edge(byte[] pixels,int stride,Rect rect,bool primary) {
            int top = Pixel(rect.Top), bottom = Pixel(rect.Bottom) - 1;
            Color surface = shell.pal["Surface"];
            for (int n = 2; n <= 6; n++) {
                int x = Pixel(rect.Left + rect.Width * n / 10);
                Color edge = Read(pixels,stride,x,bottom);
                Color expected = Read(pixels,stride,x,primary ? bottom - 3 : top);
                if (Distance(expected,surface) < 9 || Distance(edge,surface) < 9 || Distance(edge,expected) > 12) return false;
                if (!primary && Distance(Read(pixels,stride,x,bottom - 3),surface) > 4) return false;
            }
            return true;
        }

        static Color Read(byte[] pixels,int width,int x,int y) {
            int p = 4 * (y * width + x);
            return Color.FromArgb(pixels[p + 3],pixels[p + 2],pixels[p + 1],pixels[p]);
        }
        static int Distance(Color a,Color b) {
            return Math.Max(Math.Abs(a.R - b.R),Math.Max(Math.Abs(a.G - b.G),Math.Abs(a.B - b.B)));
        }
    }
}
}
