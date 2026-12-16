// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Threading;

namespace Kelvaroq {
internal static class AgentBanner {
    static readonly Brush Surface = Brush(0x0B,0x12,0x20), Raised = Brush(0x11,0x1B,0x2E), Ink = Brush(0xF0,0xF5,0xFA), Muted = Brush(0xAC,0xCB,0xD4),
        Accent = Brush(0x8F,0xF5,0x9D), AccentInk = Brush(0x06,0x0B,0x17), Edge = EdgeBrush();
    static Brush EdgeBrush() {
        var edge = new SolidColorBrush(Color.FromArgb(0x33,0xF0,0xF5,0xFA));
        if (AgentPolicy.ShareEdge) edge.Freeze();
        return edge;
    }
    static Brush Brush(byte r,byte g,byte b) { var x = new SolidColorBrush(Color.FromRgb(r,g,b)); x.Freeze(); return x; }
    static TextBlock Line(string text,double size,Brush brush,FontWeight weight) {
        return new TextBlock { Text = text, FontSize = size, Foreground = brush, FontWeight = weight, TextWrapping = TextWrapping.Wrap, Margin = new Thickness(0,0,0,8) };
    }
    static Button Button(string text,bool primary) {
        var b = new Button { Content = text, MinWidth = 120, Height = 36, Margin = new Thickness(10,0,0,0), Padding = new Thickness(16,0,16,0),
            Background = primary ? Accent : Raised, Foreground = primary ? AccentInk : Ink, BorderBrush = Edge, BorderThickness = new Thickness(1), FontSize = 14 };
        return b;
    }
    static Locale Words(string language) {
        try { return new Locale(language ?? "en"); } catch (Exception e) { if (e is ArgumentException || e is KeyNotFoundException || e is System.IO.IOException) return new Locale("en"); throw; }
    }

    internal static string Title(string kind) {
        switch (kind) {
            case "apply": return "agentConsentApply";
            case "apply-cli": return "agentConsentApplyCli";
            case "prep": return "agentConsentPrep";
            case "profile-save": return "agentConsentProfileSave";
            case "profile-replace": return "agentConsentProfileReplace";
            case "profile-delete": return "agentConsentProfileDelete";
            case "profile-save-cli": return "agentConsentProfileSaveCli";
            case "profile-replace-cli": return "agentConsentProfileReplaceCli";
            case "profile-delete-cli": return "agentConsentProfileDeleteCli";
            default: return "agentConsentBench";
        }
    }
    internal static string ChangesText(Locale l,AgentPolicy.Ask ask) { return l.T("agentConsentChanges",String.Join(", ",ask.Changes)); }
    internal static string AskConsent(AgentPolicy.Ask ask,int seconds) {
        if (Product.TestHeadless) return "refused";
        string answer = "refused";
        var thread = new Thread(() => {
            var dialog = new ConsentDialog(ask,seconds);
            dialog.View.Closed += delegate { Dispatcher.CurrentDispatcher.BeginInvokeShutdown(DispatcherPriority.Background); };
            dialog.View.Show();
            Dispatcher.Run();
            answer = dialog.Answer;
        });
        thread.SetApartmentState(ApartmentState.STA);
        thread.IsBackground = true;
        thread.Start();
        thread.Join();
        return answer;
    }

    internal sealed class ConsentDialog {
        internal readonly Window View;
        internal readonly Button Allow, Refuse;
        internal string Answer { get; private set; }
        readonly Locale words;
        readonly TextBlock countdown;
        readonly DispatcherTimer timer;
        int left;

        internal ConsentDialog(AgentPolicy.Ask ask,int seconds) {
            Answer = "refused";
            words = Words(ask.Language);
            View = new Window { Title = "Kelvaroq", Width = 520, SizeToContent = SizeToContent.Height, ResizeMode = ResizeMode.NoResize, WindowStyle = WindowStyle.ToolWindow,
                Topmost = true, ShowInTaskbar = true, WindowStartupLocation = WindowStartupLocation.CenterScreen, Background = Surface };
            var body = new StackPanel { Margin = new Thickness(24,20,24,20) };
            body.Children.Add(Line(words.T(Title(ask.Kind)),18,Ink,FontWeights.SemiBold));
            if (ask.Game != null) body.Children.Add(Line(words.T("agentConsentGame",ask.Game),14,Ink,FontWeights.Normal));
            if (ask.Profile != null) body.Children.Add(Line(words.T("agentConsentProfile",ask.Profile),14,Ink,FontWeights.Normal));
            if (ask.Changes.Count > 0) body.Children.Add(new ScrollViewer { MaxHeight = 240, VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
                Content = Line(ChangesText(words,ask),13,Muted,FontWeights.Normal) });
            if (ask.Games > 0) body.Children.Add(Line(ask.Allowed > ask.Games ? words.T("agentConsentGamesUpTo",ask.Games,ask.Allowed,Math.Max(1,ask.Minutes))
                : words.T("agentConsentGames",ask.Games,Math.Max(1,ask.Minutes)),13,Muted,FontWeights.Normal));
            if (ask.WindowCloses) body.Children.Add(Line(words.T("agentConsentScreen"),13,Muted,FontWeights.Normal));
            countdown = Line(words.T("agentConsentCountdown",seconds),12,Muted,FontWeights.Normal);
            body.Children.Add(countdown);
            var row = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right, Margin = new Thickness(0,8,0,0) };
            Allow = Button(words.T("agentConsentAllow"),false);
            Refuse = Button(words.T("agentConsentRefuse"),true);
            Refuse.IsDefault = true; Refuse.IsCancel = true;
            Allow.Click += delegate { Answer = "granted"; View.Close(); };
            Refuse.Click += delegate { Answer = "refused"; View.Close(); };
            row.Children.Add(Allow); row.Children.Add(Refuse);
            body.Children.Add(row);
            View.Content = new Border { BorderBrush = Edge, BorderThickness = new Thickness(1), Child = body };
            left = seconds;
            timer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(1) };
            timer.Tick += delegate { Tick(); };
            View.Loaded += delegate { View.Activate(); Refuse.Focus(); timer.Start(); };
            View.Closed += delegate { timer.Stop(); };
        }
        internal void Tick() {
            left--;
            countdown.Text = words.T("agentConsentCountdown",Math.Max(0,left));
            if (left <= 0) { Answer = "timeout"; timer.Stop(); View.Close(); }
        }
    }

    internal sealed class Banner {
        Window window;
        TextBlock text;
        System.Windows.Forms.NotifyIcon icon;
        readonly Locale words;
        internal Window View { get { return window; } }
        internal Banner(string language,Action stop,bool preview = false) {
            words = Words(language);
            if (Product.TestHeadless && !preview) return;
            text = new TextBlock { Foreground = Ink, FontSize = 13, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(14,0,10,0) };
            var stopButton = Button(words.T("agentBannerStop"),false);
            stopButton.Height = 28; stopButton.MinWidth = 90;
            stopButton.Click += delegate { stop(); };
            var row = new StackPanel { Orientation = Orientation.Horizontal, Margin = new Thickness(0,6,8,6) };
            row.Children.Add(text); row.Children.Add(stopButton);
            window = new Window { WindowStyle = WindowStyle.None, ResizeMode = ResizeMode.NoResize, Topmost = true, ShowInTaskbar = false, ShowActivated = false,
                SizeToContent = SizeToContent.WidthAndHeight, Background = Surface, Content = new Border { BorderBrush = Edge, BorderThickness = new Thickness(1), Child = row } };
            if (preview) {
                window.Topmost = false;
                window.Left = window.Top = -32000;
                return;
            }
            window.Loaded += delegate { window.Left = (SystemParameters.PrimaryScreenWidth - window.ActualWidth) / 2; window.Top = 8; };
            try {
                icon = new System.Windows.Forms.NotifyIcon { Text = "Kelvaroq", Visible = true };
                icon.Icon = System.Drawing.Icon.ExtractAssociatedIcon(System.Reflection.Assembly.GetExecutingAssembly().Location);
                icon.Click += delegate { stop(); };
            } catch (Exception e) { if (!(e is ArgumentException || e is System.ComponentModel.Win32Exception || e is System.IO.IOException)) throw; icon = null; }
        }
        internal void Show(int step,int steps,int minutesLeft,bool measuring) {
            string said = words.T("agentBanner",step,steps,Math.Max(1,minutesLeft));
            if (icon != null) icon.Text = said.Length > 63 ? said.Substring(0,63) : said;
            if (window == null) return;
            text.Text = said;
            if (measuring) { if (window.IsVisible) window.Hide(); return; }
            if (!window.IsVisible) window.Show();
        }
        internal void Close() {
            if (window != null) window.Close();
            if (icon != null) { icon.Visible = false; icon.Dispose(); icon = null; }
        }
        internal void Summary(string title,string body) {
            if (icon == null) return;
            try { icon.ShowBalloonTip(8000,title,body,System.Windows.Forms.ToolTipIcon.Info); } catch (InvalidOperationException) {}
        }
    }

    internal static Func<int,int,bool> OpenProbe;
    internal static bool AskOpen(string language,int step,int steps) {
        if (OpenProbe != null) return OpenProbe(step,steps);
        if (Product.TestHeadless) return false;
        var l = Words(language);
        bool stop = true;
        var window = new Window { Title = "Kelvaroq", Width = 460, SizeToContent = SizeToContent.Height, ResizeMode = ResizeMode.NoResize, WindowStyle = WindowStyle.ToolWindow,
            Topmost = true, WindowStartupLocation = WindowStartupLocation.CenterScreen, Background = Surface };
        var body = new StackPanel { Margin = new Thickness(24,20,24,20) };
        body.Children.Add(Line(l.T("agentOpenTitle",step,steps),16,Ink,FontWeights.SemiBold));
        var row = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right, Margin = new Thickness(0,8,0,0) };
        var finish = Button(l.T("agentOpenFinish"),false);
        var open = Button(l.T("agentOpenStop"),true);
        open.IsDefault = true;
        finish.Click += delegate { stop = false; window.Close(); };
        open.Click += delegate { stop = true; window.Close(); };
        row.Children.Add(finish); row.Children.Add(open);
        body.Children.Add(row);
        window.Content = new Border { BorderBrush = Edge, BorderThickness = new Thickness(1), Child = body };
        window.Loaded += delegate { window.Activate(); open.Focus(); };
        window.ShowDialog();
        return stop;
    }
}
}
