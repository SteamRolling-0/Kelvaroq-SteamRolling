// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Markup;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Media.Imaging;
using System.Windows.Shapes;
using System.Windows.Threading;
using Microsoft.Win32;

namespace Kelvaroq {
internal sealed partial class SetupWindow : Window {
    [DllImport("dwmapi.dll")] static extern int DwmSetWindowAttribute(IntPtr hwnd,int attr,ref int value,int size);
    static readonly FontFamily Display = Theme.Display;
    static readonly FontFamily Mono = Theme.Mono;
    static readonly FontFamily Glyphs = new FontFamily("Segoe Fluent Icons, Segoe MDL2 Assets");

    SetupText text;
    Palette pal;
    readonly bool dark, uninstall;
    readonly Payload payload;
    Installed installed;
    string folder;
    bool detailsOpen;
    bool allUsers, licenseOpen, removeData, desktop = true, startMenu = true;
    BackendRun run;
    string page = "welcome", failure;
    readonly Grid root = new Grid();
    readonly Border host = new Border(), footerHost = new Border();
    DispatcherTimer poll;
    double shownPercent;
    internal int ExitStatus;
    internal readonly bool Capturing;
    internal string SamplePhase; internal long SampleDone, SampleTotal;

    internal SetupWindow(string language,Payload payload,Installed installed,bool uninstall,bool capturing = false,bool? forceDark = null,
            Installed personal = null,Installed shared = null) {
        personalCopy = personal;
        sharedCopy = shared;
        this.payload = payload; this.installed = installed; this.uninstall = uninstall; Capturing = capturing;
        text = new SetupText(language);
        dark = forceDark ?? SystemDark();
        pal = new Palette(dark);
        using (var stream = Assembly.GetExecutingAssembly().GetManifestResourceStream("controls.xaml"))
        using (var reader = new StreamReader(stream))
            Resources.MergedDictionaries.Add((ResourceDictionary)XamlReader.Parse(Theme.Xaml(reader.ReadToEnd(),Assembly.GetExecutingAssembly().GetName().Name)));
        Resources["MonoFace"] = Mono;
        pal.Publish(Resources);
        allUsers = installed != null ? installed.AllUsers : false;
        folder = installed != null ? installed.Location : SetupPlaces.DefaultFolder(false);
        Width = 880; Height = 640; ResizeMode = ResizeMode.CanMinimize; WindowStartupLocation = WindowStartupLocation.CenterScreen;
        Background = pal.Brush("Base"); FontFamily = Theme.Text;
        UseLayoutRounding = true; TextOptions.SetTextFormattingMode(this,TextFormattingMode.Display);
        using (var stream = Assembly.GetExecutingAssembly().GetManifestResourceStream("kelvaroq.ico"))
            if (stream != null) { var icon = BitmapFrame.Create(stream,BitmapCreateOptions.None,BitmapCacheOption.OnLoad); icon.Freeze(); Icon = icon; }
        SourceInitialized += delegate { Chrome(); };
        Closing += (s,e) => { if (run != null && !run.Finished && !Capturing) { e.Cancel = true; AskCancel(); } };
        Content = root;
        page = uninstall ? (installed == null ? "notinstalled" : "uninstall") : "welcome";
        if (personalCopy != null && sharedCopy != null) page = "choose";
        Build();
        if (page == "welcome" && !capturing) Intro();
    }
    static bool SystemDark() {
        try {
            using (var key = Registry.CurrentUser.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"))
                return key == null || !(key.GetValue("AppsUseLightTheme") is int) || (int)key.GetValue("AppsUseLightTheme") == 0;
        } catch (Exception) { return true; }
    }
    void Chrome() {
        var hwnd = new WindowInteropHelper(this).Handle;
        if (hwnd == IntPtr.Zero) return;
        int value = dark ? 1 : 0;
        if (DwmSetWindowAttribute(hwnd,20,ref value,4) != 0) DwmSetWindowAttribute(hwnd,19,ref value,4);
        var c = pal["Base"]; int colour = c.R | (c.G << 8) | (c.B << 16);
        DwmSetWindowAttribute(hwnd,35,ref colour,4);
        Theme.SquareWindow(hwnd);
    }
    string T(string key,params object[] args) { return text.T(key,args); }
    Brush P(string key) { return pal.Brush(key); }
    Style S(string key) { return (Style)Resources[key]; }
    TextBlock Text(string s,double size,Brush color,int weight = 400) {
        return new TextBlock { Text = s, Foreground = color, FontSize = size, FontWeight = FontWeight.FromOpenTypeWeight(weight), TextWrapping = TextWrapping.Wrap, VerticalAlignment = VerticalAlignment.Center };
    }
    TextBlock Heading(string s,double size) { var t = Text(s,size,P("Ink"),600); t.FontFamily = Display; return t; }
    TextBlock Glyph(int code,double size,Brush color) { return Icons.Text(((char)code).ToString(),size,color); }
    Button Btn(string caption,Action act,string style = "Button",int glyph = 0) {
        var button = new Button { Style = S(style), MinHeight = 40 };
        if (glyph == 0) button.Content = caption;
        else {
            var row = new StackPanel { Orientation = Orientation.Horizontal };
            var g = Glyph(glyph,15,null); g.Margin = new Thickness(0,0,9,0);
            g.SetBinding(TextBlock.ForegroundProperty,Kit.GetIconBrush(button) != null
                ? new System.Windows.Data.Binding { Path = new PropertyPath(Kit.IconBrushProperty), Source = button }
                : new System.Windows.Data.Binding("Foreground") { Source = button });
            row.Children.Add(g); row.Children.Add(new TextBlock { Text = caption, VerticalAlignment = VerticalAlignment.Center });
            button.Content = row;
        }
        AutomationProperties.SetName(button,caption);
        if (act != null) button.Click += delegate { Guard(act); };
        return button;
    }
    Button Main(string caption,string sub,string icon,Action act,bool filled = false) {
        var button = new Button { Style = S("PlayStyle"), MinHeight = Tokens.Number("control.playCompact"), Padding = new Thickness(0),
            HorizontalContentAlignment = HorizontalAlignment.Stretch };
        button.Content = Theme.ActionContent(Theme.ActionIcon(icon,P("AccentInk"),filled,false),caption,sub,P("AccentInk"),
            Palette.Solid(pal["AccentInk"],0.72),false,false,text.Culture);
        AutomationProperties.SetName(button,caption);
        if (act != null) button.Click += delegate { Guard(act); };
        return button;
    }
    void Guard(Action act) {
        try { act(); }
        catch (Exception ex) {
            if (ex is OutOfMemoryException) throw;
            var p = ex as SetupProblem;
            failure = p != null ? T(p.Message,p.Args) : T("failError","?") + "\n" + ex.Message;
            Show("failed");
        }
    }
    static ImageSource Image(string name) {
        using (var stream = Assembly.GetExecutingAssembly().GetManifestResourceStream(name)) {
            if (stream == null) return null;
            var image = new BitmapImage(); image.BeginInit(); image.CacheOption = BitmapCacheOption.OnLoad; image.StreamSource = stream; image.EndInit(); image.Freeze();
            return image;
        }
    }
    static Image Picture(ImageSource source,double width,double height) {
        var image = new Image { Source = source, Width = width, Height = height, Stretch = Stretch.Uniform };
        RenderOptions.SetBitmapScalingMode(image,BitmapScalingMode.HighQuality);
        return image;
    }
    string Version { get { return payload != null && !String.IsNullOrEmpty(payload.version) ? payload.version : Assembly.GetExecutingAssembly().GetName().Version.ToString(3); } }

    void Build() {
        root.Children.Clear();
        foreach (var b in new[]{host,footerHost}) { var parent = b.Parent as Panel; if (parent != null) parent.Children.Remove(b); }
        Background = P("Base"); root.Background = P("Base");
        var layout = new Grid();
        layout.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        layout.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1,GridUnitType.Star) });
        layout.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        foreach (var light in Sky()) root.Children.Add(new Border { Background = light, IsHitTestVisible = false });
        var head = new DockPanel { Margin = new Thickness(36,28,36,10) };
        var language = new ComboBox { Width = 190, VerticalAlignment = VerticalAlignment.Center };
        foreach (var name in SetupText.Names) language.Items.Add(name);
        language.SelectedIndex = Array.IndexOf(SetupText.Codes,text.Code);
        AutomationProperties.SetName(language,T("language"));
        language.SelectionChanged += delegate { text = new SetupText(SetupText.Codes[language.SelectedIndex]); Build(); };
        language.IsEnabled = run == null || run.Finished;
        DockPanel.SetDock(language,Dock.Right); head.Children.Add(language);
        var mark = Theme.Logo(30,P(dark ? "Accent" : "AccentLine")); mark.Margin = new Thickness(0,0,14,0); DockPanel.SetDock(mark,Dock.Left); head.Children.Add(mark);
        var names = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
        names.Children.Add(Heading("Kelvaroq",21));
        var sub = Text(T(uninstall ? "uninstallSubtitle" : "installSubtitle",uninstall && installed != null ? installed.Version : Version),12,P("Muted")); sub.FontFamily = Mono;
        names.Children.Add(sub);
        head.Children.Add(names);
        layout.Children.Add(head);
        host.Margin = new Thickness(36,10,36,0);
        Grid.SetRow(host,1); layout.Children.Add(host);
        footerHost.Margin = new Thickness(36,14,36,26);
        Grid.SetRow(footerHost,2); layout.Children.Add(footerHost);
        root.Children.Add(layout);
        Title = T(uninstall ? "windowUninstall" : "windowInstall");
        Show(page,false);
    }
    void Show(string next,bool animate = true) {
        if (next == "failed" && ExitStatus == 0 && Environment.GetEnvironmentVariable("KELVAROQ_SETUP_STATUS") != "0")
            ExitStatus = 1;
        page = next; tabbed = false;
        var content = new StackPanel();
        var buttons = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right };
        switch (page) {
            case "choose": CopyChoices(content,buttons); break;
            case "welcome": Welcome(content,buttons); break;
            case "progress": Progress(content,buttons); break;
            case "done": Done(content,buttons); break;
            case "failed": Failed(content,buttons); break;
            case "cancelled": Cancelled(content,buttons); break;
            case "uninstall": UninstallConfirm(content,buttons); break;
            case "running": StillRunning(content,buttons); break;
            case "uninstalled": Uninstalled(content,buttons); break;
            case "notinstalled": NotInstalled(content,buttons); break;
        }
        var scroll = new ScrollViewer { Style = S("PageScroll"), VerticalScrollBarVisibility = ScrollBarVisibility.Auto, Content = content, Padding = new Thickness(0,0,6,0) };
        Theme.RoomForRings(scroll,content);
        host.Child = scroll;
        var foot = new DockPanel();
        DockPanel.SetDock(buttons,Dock.Right); foot.Children.Add(buttons);
        footerHost.Child = foot;
        if (animate) Motion.Enter(content,10,0,240);
    }
    bool tabbed;
    FrameworkElement Card(UIElement child,double top = 14) {
        double cut = Tokens.Number("shape.cut.card");
        var shell = new Grid { Margin = new Thickness(0,top,0,0) };
        if (!dark) shell.Children.Add(new Chamfer { Fill = P("Surface"), Cut = cut, Corner = Cuts.TopRight, Effect = pal.Shadow(24,6,0.3) });
        shell.Children.Add(new Chamfer { Fill = P("Glass"), Stroke = P("Edge"), Cut = cut, Corner = Cuts.TopRight, Padding = new Thickness(22,18,22,18), Child = child });
        if (!tabbed) { shell.Children.Add(Theme.Tab(P(dark ? "Accent" : "AccentLine"))); tabbed = true; }
        return shell;
    }
    IEnumerable<Brush> Sky() {
        if (!dark) {
            var glow = new RadialGradientBrush { Center = new Point(0.95,-0.05), GradientOrigin = new Point(0.95,-0.05), RadiusX = 0.7, RadiusY = 0.8 };
            glow.GradientStops.Add(new GradientStop(Color.FromArgb(30,pal["Accent"].R,pal["Accent"].G,pal["Accent"].B),0));
            glow.GradientStops.Add(new GradientStop(Colors.Transparent,1));
            yield return glow; yield break;
        }
        foreach (Dictionary<string,object> g in (System.Collections.ArrayList)Tokens.Get("gradient.sky.glows")) {
            var c = Tokens.Color((string)g["color"]); double alpha = Convert.ToDouble(g["alpha"],System.Globalization.CultureInfo.InvariantCulture);
            var at = (System.Collections.ArrayList)g["center"]; var r = (System.Collections.ArrayList)g["radius"];
            Func<object,double> d = o => Convert.ToDouble(o,System.Globalization.CultureInfo.InvariantCulture);
            var brush = new RadialGradientBrush { Center = new Point(d(at[0]),d(at[1])), GradientOrigin = new Point(d(at[0]),d(at[1])), RadiusX = d(r[0]), RadiusY = d(r[1]) };
            brush.GradientStops.Add(new GradientStop(Color.FromArgb((byte)(255 * alpha),c.R,c.G,c.B),0));
            brush.GradientStops.Add(new GradientStop(Color.FromArgb(0,c.R,c.G,c.B),1));
            yield return brush;
        }
    }
    void AddButton(StackPanel buttons,Button b) { b.Margin = new Thickness(10,0,0,0); buttons.Children.Add(b); }

    void Intro() {
        var intro = new Grid { Background = new SolidColorBrush(pal["Scrim"]) };
        var glow = new Ellipse { Width = 520, Height = 520, Opacity = 0, IsHitTestVisible = false };
        var halo = new RadialGradientBrush();
        halo.GradientStops.Add(new GradientStop(Color.FromArgb(90,0x8F,0xF5,0x9D),0)); halo.GradientStops.Add(new GradientStop(Colors.Transparent,1));
        glow.Fill = halo;
        intro.Children.Add(glow);
        var stack = new StackPanel { HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center };
        bool solid = SetupK3D.Available;
        SetupK3D k3d = solid ? new SetupK3D(300) : null;
        var markHost = new Grid { Width = solid ? 300 : 150, Height = solid ? 230 : 150 };
        var mark = Picture(Image("mark.png"),150,150);
        if (solid) { k3d.View.Margin = new Thickness(0,-35,0,-35); markHost.Children.Add(k3d.View); mark.Visibility = Visibility.Collapsed; }
        var scale = new ScaleTransform(0.72,0.72,75,75); mark.RenderTransform = scale; mark.Opacity = 0;
        markHost.Children.Add(mark);
        var shine = new Rectangle { Width = 150, Height = 150, IsHitTestVisible = false };
        var band = new LinearGradientBrush { StartPoint = new Point(0,0), EndPoint = new Point(1,1) };
        band.GradientStops.Add(new GradientStop(Colors.Transparent,0.35)); band.GradientStops.Add(new GradientStop(Color.FromArgb(200,255,255,255),0.5)); band.GradientStops.Add(new GradientStop(Colors.Transparent,0.65));
        var sweep = new TranslateTransform(-160,0); band.RelativeTransform = new TranslateTransform(-1,0);
        shine.Fill = band; shine.OpacityMask = new ImageBrush(Image("mark.png"));
        if (solid) shine.Visibility = Visibility.Collapsed;
        markHost.Children.Add(shine);
        stack.Children.Add(markHost);
        var word = new TextBlock { Text = "Kelvaroq", FontFamily = Display, FontSize = 38, FontWeight = FontWeights.SemiBold, Foreground = Brushes.White, HorizontalAlignment = HorizontalAlignment.Center, Margin = new Thickness(0,22,0,0), Opacity = 0 };
        stack.Children.Add(word);
        intro.Children.Add(stack);
        root.Children.Add(intro);
        var ease = new BackEase { EasingMode = EasingMode.EaseOut, Amplitude = 0.35 };
        var smooth = new CubicEase { EasingMode = EasingMode.EaseOut };
        glow.BeginAnimation(OpacityProperty,new DoubleAnimation(0,1,TimeSpan.FromMilliseconds(700)) { EasingFunction = smooth });
        mark.BeginAnimation(OpacityProperty,new DoubleAnimation(0,1,TimeSpan.FromMilliseconds(520)) { EasingFunction = smooth, BeginTime = TimeSpan.FromMilliseconds(120) });
        scale.BeginAnimation(ScaleTransform.ScaleXProperty,new DoubleAnimation(0.72,1,TimeSpan.FromMilliseconds(760)) { EasingFunction = ease, BeginTime = TimeSpan.FromMilliseconds(120) });
        scale.BeginAnimation(ScaleTransform.ScaleYProperty,new DoubleAnimation(0.72,1,TimeSpan.FromMilliseconds(760)) { EasingFunction = ease, BeginTime = TimeSpan.FromMilliseconds(120) });
        ((TranslateTransform)band.RelativeTransform).BeginAnimation(TranslateTransform.XProperty,new DoubleAnimation(-1,1,TimeSpan.FromMilliseconds(760)) { BeginTime = TimeSpan.FromMilliseconds(640), EasingFunction = new SineEase { EasingMode = EasingMode.EaseInOut } });
        if (solid) k3d.Reveal();
        Motion.Enter(word,12,solid ? 1150 : 900,420);
        bool gone = false;
        Action leave = delegate {
            if (gone) return; gone = true;
            var shrink = new ScaleTransform(1,1); markHost.RenderTransform = shrink; markHost.RenderTransformOrigin = new Point(0.5,0.5);
            shrink.BeginAnimation(ScaleTransform.ScaleXProperty,new DoubleAnimation(1,0.6,TimeSpan.FromMilliseconds(420)) { EasingFunction = smooth });
            shrink.BeginAnimation(ScaleTransform.ScaleYProperty,new DoubleAnimation(1,0.6,TimeSpan.FromMilliseconds(420)) { EasingFunction = smooth });
            var fade = new DoubleAnimation(1,0,TimeSpan.FromMilliseconds(420)) { EasingFunction = smooth };
            fade.Completed += delegate { root.Children.Remove(intro); };
            intro.BeginAnimation(OpacityProperty,fade);
        };
        var timer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(solid ? 2700 : 2300) };
        timer.Tick += delegate { timer.Stop(); leave(); };
        timer.Start();
        intro.MouseLeftButtonDown += delegate { leave(); };
        PreviewKeyDown += (s,e) => { if (!gone && (e.Key == Key.Enter || e.Key == Key.Space || e.Key == Key.Escape)) { leave(); e.Handled = true; } };
    }
    internal FrameworkElement IntroScene(out Action<double> at) {
        var intro = new Grid { Background = new SolidColorBrush(pal["Scrim"]), Width = 880, Height = 600 };
        var halo = new RadialGradientBrush();
        halo.GradientStops.Add(new GradientStop(Color.FromArgb(90,0x8F,0xF5,0x9D),0)); halo.GradientStops.Add(new GradientStop(Colors.Transparent,1));
        var glow = new Ellipse { Width = 520, Height = 520, Fill = halo };
        intro.Children.Add(glow);
        var stack = new StackPanel { HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center };
        var k = new SetupK3D(300);
        var holder = new Grid { Width = 300, Height = 230 }; k.View.Margin = new Thickness(0,-35,0,-35); holder.Children.Add(k.View);
        stack.Children.Add(holder);
        var word = new TextBlock { Text = "Kelvaroq", FontFamily = Display, FontSize = 38, FontWeight = FontWeights.SemiBold, Foreground = Brushes.White, HorizontalAlignment = HorizontalAlignment.Center, Margin = new Thickness(0,22,0,0) };
        stack.Children.Add(word);
        intro.Children.Add(stack);
        Func<double,double> clamp = v => Math.Max(0,Math.Min(1,v));
        Func<double,double> cubic = v => 1 - Math.Pow(1 - v,3);
        Func<double,double> back = v => { double x = 1 - v; return 1 - (x * x * x - x * 0.3 * Math.Sin(Math.PI * x)); };
        at = t => {
            glow.Opacity = cubic(clamp(t / 0.7));
            double u = (t - 0.95) / 0.9;
            k.Pose(-78 * (1 - back(clamp(t / 1.5))),22 * (1 - cubic(clamp(t / 1.3))),0.62 + 0.38 * cubic(clamp(t / 1.2)),
                u >= 0 && u <= 1 ? (double?)(-1 + 2 * (0.5 - 0.5 * Math.Cos(Math.PI * u))) : null,Math.Sin(Math.PI * clamp(u)));
            word.Opacity = cubic(clamp((t - 1.15) / 0.42));
        };
        return intro;
    }
    internal FrameworkElement IntroStill() {
        var intro = new Grid { Background = new SolidColorBrush(pal["Scrim"]) };
        var halo = new RadialGradientBrush();
        halo.GradientStops.Add(new GradientStop(Color.FromArgb(90,0x8F,0xF5,0x9D),0)); halo.GradientStops.Add(new GradientStop(Colors.Transparent,1));
        intro.Children.Add(new Ellipse { Width = 520, Height = 520, Fill = halo });
        var stack = new StackPanel { HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center };
        stack.Children.Add(Picture(Image("mark.png"),150,150));
        stack.Children.Add(new TextBlock { Text = "Kelvaroq", FontFamily = Display, FontSize = 38, FontWeight = FontWeights.SemiBold, Foreground = Brushes.White, HorizontalAlignment = HorizontalAlignment.Center, Margin = new Thickness(0,22,0,0) });
        intro.Children.Add(stack);
        return intro;
    }

    InstallCancellation cancelState = new InstallCancellation();
    SetupProfile profile;
    void ReleaseProfile() {
        if (profile != null) profile.Dispose();
        profile = null;
    }
    void ResetAttempt() {
        ReleaseProfile();
        cancelState = new InstallCancellation();
        run = null;
        cancelButton = null;
        shownPercent = 0;
    }
    void StartInstall() {
        ResetAttempt();
        var confirmed = Selection();
        confirmed.Recheck();
        if (payload == null) throw new SetupProblem("failNoPayload");
        long need = payload.installed_bytes, free = SetupPlaces.Free(folder);
        if (need > 0 && free >= 0 && free < need + (64L << 20)) throw new SetupProblem("noSpace",System.IO.Path.GetPathRoot(folder),SetupPlaces.Size(need,text.Culture),SetupPlaces.Size(free,text.Culture));
        run = new BackendRun(BackendRun.NewFolder());
        Show("progress");
        string temp = run.Folder;
        Task.Run(delegate {
            try {
                confirmed.Recheck();
                profile = SetupProfile.Open(confirmed);
                string options = confirmed.DirectoryArgument +
                    " /LANG=" + text.Backend + " /MERGETASKS=" + BackendRun.Quote("desktopicon") + " /PROGRESS=" + BackendRun.Quote(run.ProgressFile) +
                    " /CANCEL=" + BackendRun.Quote(run.CancelFile) + " /LOG=" + BackendRun.Quote(run.LogFile);
#if KELVAROQ_PC_BIND
                var elevated = confirmed.Elevation(SetupPlaces.Elevated,options);
                if (elevated != null) {
                    confirmed.Recheck();
                    profile.BeforeCopy();
                    run.Start(elevated,false);
                    return;
                }
#endif
                string exe = payload.Extract(temp,v => {});
                confirmed.Recheck();
                profile.BeforeCopy();
                string args = "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART " + (allUsers ? "/ALLUSERS " : "/CURRENTUSER ") + options;
#if KELVAROQ_PC_BIND
                run.Start(SetupScope.Staged(exe,args,TesterField.Read(System.Reflection.Assembly.GetExecutingAssembly().Location)),false);
#else
                run.Start(exe,args,false);
#endif
            } catch (Exception ex) {
                ReleaseProfile();
                var p = ex as SetupProblem;
                SetupPlaces.Refusal(p == null ? ex.GetType().Name : p.Message);
                Dispatcher.BeginInvoke(new Action(delegate { failure = p != null ? T(p.Message,p.Args) : T("failStart",ex.Message); run = null; Show("failed"); }));
            }
        });
        StartPolling(false);
    }
    void RemoveCancelled() {
        try {
            var current = Installed.Find(allUsers);
            new SetupTarget { AllUsers = allUsers, Folder = folder }.Verify(current);
            if (!cancelState.CanUndo(run,installed) || current.Version != Version)
                throw new SetupProblem("failTarget");
            var undo = new BackendRun(BackendRun.NewFolder());
            undo.Start(current.Uninstaller,undo.UninstallArguments(),true);
            run = undo;
            var wait = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(150) };
            wait.Tick += delegate {
                undo.Poll();
                if (!undo.Finished) return;
                wait.Stop();
                if (undo.ExitCode == 0 && undo.Locked().Count == 0 && Installed.Find(allUsers) == null &&
                        !File.Exists(current.Uninstaller)) {
                    ExitStatus = 2;
                    Show("cancelled");
                } else {
                    ExitStatus = 1;
                    failure = T("uninstallFailed",undo.ExitCode == 0 ? 1 : undo.ExitCode.Value);
                    Show("failed");
                }
            };
            wait.Start();
        } catch (Exception ex) {
            if (ex is OutOfMemoryException) throw;
            ExitStatus = 1;
            failure = T("failTarget");
            Show("failed");
        }
    }
    void StartPolling(bool uninstalling) {
        poll = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(100) };
        poll.Tick += delegate {
            if (run == null) { poll.Stop(); return; }
            run.Poll();
            UpdateProgress(uninstalling);
            if (!run.Finished) return;
            poll.Stop();
            try { Finish(uninstalling); }
            finally { ReleaseProfile(); }
        };
        poll.Start();
    }
    void Finish(bool uninstalling) {
        int code = run.ExitCode.Value;
        ExitStatus = code;
        if (uninstalling) {
            if (code == 0) {
                if (removeData && !Capturing) SetupPlaces.RemoveProfile();
                Show("uninstalled");
            }
            else { failure = T("uninstallFailed",code); Show("failed"); }
            return;
        }
#if KELVAROQ_PC_BIND
        if (code == SetupScope.PersonalizationFailed) { SetupPlaces.Refusal("personalization"); failure = T("failPersonalization"); Show("failed"); return; }
#endif
        if (code == 0) {
            try {
                var choice = new SetupTarget { AllUsers = allUsers, Folder = folder };
                var actual = Installed.Find(allUsers);
                choice.Verify(actual);
#if KELVAROQ_PC_BIND
                SetupScope.Personalize(folder,true);
#endif
                profile.Retire(actual,Version);
            }
            catch (Exception ex) {
                if (ex is OutOfMemoryException) throw;
                ExitStatus = 1;
                SetupPlaces.Refusal(ex is SetupProblem ? "failPayload" : ex.GetType().Name);
                var problem = ex as SetupProblem;
#if KELVAROQ_PC_BIND
                failure = T(problem != null && (problem.Message == "failTarget" || problem.Message == "failInUse") ? problem.Message : "failPersonalization");
#else
                failure = problem != null && (problem.Message == "failTarget" || problem.Message == "failInUse") ? T(problem.Message) : T("failError",1);
#endif
                Show("failed");
                return;
            }
            if (cancelState.CanUndo(run,installed)) { RemoveCancelled(); return; }
            if (!Capturing) LegacyFiles.Remove();
            Show("done");
            return;
        }
        if (code == 2 || (code == 7 && run.Phase == "cancelled")) { Show("cancelled"); return; }
        SetupPlaces.Refusal("backend " + code);
        if (code == 5) { string who = run.LockedBy(); failure = who != null ? T("failLocked",who) : T("failInUse"); }
        else if (code == 7 || code == 8) failure = T("failStop",code);
        else failure = T("failError",code);
        Show("failed");
    }
    double Target(string phase,long done,long total,bool uninstalling) {
        double part = total > 0 ? Math.Min(1.0,(double)done / total) : 0;
        if (uninstalling) return phase == "done" ? 100 : 4 + 94 * part;
        switch (phase) {
            case "copy": return 5 + 83 * part;
            case "runtime": return 88 + 6 * part;
            case "finish": return 95;
            case "done": return 100;
            default: return 2 + 3 * part;
        }
    }
    TextBlock percentText, detailText;
    ScaleTransform fill;
    StackPanel stepsPanel;
    string shownPhase;
    void Progress(StackPanel content,StackPanel buttons) {
        bool uninstalling = uninstall;
        content.Children.Add(Heading(T(uninstalling ? "uninstalling" : "progressTitle"),26));
        var box = new StackPanel();
        var top = new DockPanel();
        percentText = new TextBlock { FontFamily = Theme.Pixel, FontSize = 38, Foreground = P("AccentLine") };
        DockPanel.SetDock(percentText,Dock.Right); top.Children.Add(percentText);
        detailText = Text("",13.5,P("Muted")); detailText.VerticalAlignment = VerticalAlignment.Bottom; detailText.Margin = new Thickness(0,0,0,10);
        top.Children.Add(detailText);
        box.Children.Add(top);
        var track = new Grid { Height = 8, Margin = new Thickness(0,8,0,0) };
        track.Children.Add(new Border { Background = P("Field"), BorderBrush = P("Edge"), BorderThickness = new Thickness(1) });
        var bar = new Border { Background = pal.Gradient("progress") };
        fill = new ScaleTransform(Math.Max(0.001,shownPercent / 100),1); bar.RenderTransform = fill; bar.RenderTransformOrigin = new Point(0,0.5);
        track.Children.Add(bar);
        box.Children.Add(track);
        stepsPanel = new StackPanel { Margin = new Thickness(0,20,0,0) };
        box.Children.Add(stepsPanel);
        progressK = null;
        if (SetupK3D.Available || Capturing) {
            progressK = new SetupK3D(150);
            var row = new DockPanel();
            progressK.View.Margin = new Thickness(-14,-10,10,-10); progressK.View.VerticalAlignment = VerticalAlignment.Center;
            DockPanel.SetDock(progressK.View,Dock.Left); row.Children.Add(progressK.View);
            row.Children.Add(box);
            if (!Capturing) progressK.Spin(16);
            else progressK.Pose(SamplePose,6,1,null);
            content.Children.Add(Card(row,18));
        } else content.Children.Add(Card(box,18));
        shownPhase = null;
        if (!uninstalling) {
            if (cancelState.Open) {
                bool upgrade = installed != null;
                var ask = Text(T(upgrade ? "confirmCancelUpdate" : "confirmCancel"),14,P("Ink"));
                ask.Margin = new Thickness(0,12,0,0);
                content.Children.Add(ask);
                AddButton(buttons,Btn(T("keepGoing"),delegate { cancelState.Open = false; Show("progress",false); },"Ghost"));
                AddButton(buttons,Btn(T(upgrade ? "cancelUpdate" : "cancelInstall"),delegate {
                    cancelState.Confirm(run,installed);
                    Show("progress",false);
                },"DangerStyle"));
            } else {
                string current = Capturing ? SamplePhase : run != null ? run.Phase : "prepare";
                if (installed != null && !cancelState.Requested && current != "prepare") {
                    var keep = Text(T("updateNoPowerOff"),13,P("Amber"),600); keep.Margin = new Thickness(0,0,6,0);
                    buttons.Children.Add(keep);
                }
                var cancel = Btn(cancelState.Requested ? T("cancelling") : T(installed != null ? "cancelUpdate" : "cancelInstall"),AskCancel,"Ghost");
                cancel.IsEnabled = !cancelState.Requested && CanCancel;
                cancelButton = cancel;
                AddButton(buttons,cancel);
            }
        }
        UpdateProgress(uninstalling);
    }
    Button cancelButton;
    SetupK3D progressK;
    internal double SamplePose = -28;
    bool CanCancel { get { return Capturing ? SamplePhase == "prepare" : cancelState.Allowed(run,installed); } }
    void AskCancel() {
        if (uninstall || run == null || run.Finished || cancelState.Requested || !CanCancel) return;
        cancelState.Open = true; Show("progress",false);
    }
    void UpdateProgress(bool uninstalling) {
        if (!uninstalling && !Capturing && cancelState.Open) {
            cancelState.Refresh(run,installed);
            if (!cancelState.Open && run != null && !run.Finished) { Show("progress",false); return; }
        }
        if (percentText == null) return;
        string phase = Capturing ? SamplePhase : run != null ? run.Phase : "prepare";
        long done = Capturing ? SampleDone : run != null ? run.Done : 0, total = Capturing ? SampleTotal : run != null ? run.Total : 0;
        double target = Target(phase,done,total,uninstalling);
        shownPercent = Capturing ? target : Math.Max(shownPercent,shownPercent + (target - shownPercent) * 0.25);
        if (Capturing || target - shownPercent < 0.3) shownPercent = Math.Max(shownPercent,target);
        percentText.Text = T("percent",(int)Math.Floor(shownPercent));
        if (fill != null) fill.ScaleX = Math.Max(0.001,shownPercent / 100);
        if (progressK != null) progressK.Fill(shownPercent / 100);
        if (uninstalling) detailText.Text = total > 0 ? T("uninstallDetail",done.ToString("N0",text.Culture),total.ToString("N0",text.Culture)) : T("uninstallStep");
        else if (phase == "copy" && total > 0) detailText.Text = T("copyDetail",done.ToString("N0",text.Culture),total.ToString("N0",text.Culture));
        else if (phase == "runtime") detailText.Text = T("runtimeDetail");
        else if (phase == "finish" || phase == "done") detailText.Text = T("stepFinish");
        else detailText.Text = T("stepPrepare");
        if (cancelButton != null && !cancelState.Requested) cancelButton.IsEnabled = CanCancel;
        if (phase == shownPhase) return;
        shownPhase = phase;
        stepsPanel.Children.Clear();
        var steps = uninstalling ? new[]{"uninstall","done"} : new[]{"prepare","copy","runtime","finish"};
        int at = Array.IndexOf(steps,phase == "done" && !uninstalling ? "finish" : phase);
        if (phase == "done") at = steps.Length;
        for (int i = 0; i < steps.Length; i++) {
            if (uninstalling && steps[i] == "done") continue;
            var row = new StackPanel { Orientation = Orientation.Horizontal, Margin = new Thickness(0,0,0,9) };
            FrameworkElement icon;
            if (i < at) icon = Glyph(0xE73E,13,P("AccentLine"));
            else if (i == at) { var dot = new Rectangle { Width = 9, Height = 9, Fill = P("Teal"), Margin = new Thickness(2,0,2,0) }; if (!Capturing) Motion.Pulse(dot); icon = dot; }
            else icon = new Rectangle { Width = 9, Height = 9, Stroke = P("Faint"), StrokeThickness = 1.5, Margin = new Thickness(2,0,2,0) };
            icon.Width = Math.Max(icon.Width,13); icon.VerticalAlignment = VerticalAlignment.Center;
            row.Children.Add(icon);
            var name = Text(T("step_" + steps[i]),13.5,i <= at ? P("Ink") : P("Faint"),i == at ? 600 : 400); name.Margin = new Thickness(10,0,0,0);
            row.Children.Add(name);
            stepsPanel.Children.Add(row);
        }
    }
    void Done(StackPanel content,StackPanel buttons) {
        var head = new StackPanel { Orientation = Orientation.Horizontal };
        var badge = new Border { Width = 46, Height = 46, Background = P("AccentSoft"), Child = Glyph(0xE73E,21,P("AccentLine")), Margin = new Thickness(0,0,14,0) };
        ((TextBlock)badge.Child).HorizontalAlignment = HorizontalAlignment.Center;
        if (SetupK3D.Available || Capturing) {
            var k = new SetupK3D(96) { };
            k.View.Margin = new Thickness(-16,-22,6,-22);
            head.Children.Add(k.View);
            if (Capturing) k.Pose(-12,4,1,0.1); else k.Celebrate();
        } else head.Children.Add(badge);
        head.Children.Add(Heading(T("doneTitle"),26));
        content.Children.Add(head);
        var l = Hints.Mark(Text(T("doneLine"),14,P("Muted"))); l.Margin = new Thickness(0,10,0,0); content.Children.Add(l);
        var choices = new StackPanel();
        foreach (var pair in new[]{ new KeyValuePair<string,bool>("desktopShortcut",true), new KeyValuePair<string,bool>("startMenu",false) }) {
            bool isDesktop = pair.Value;
            var row = new DockPanel { Margin = new Thickness(0,6,0,6) };
            var sw = new CheckBox { Style = S("Switch"), IsChecked = isDesktop ? desktop : startMenu, VerticalAlignment = VerticalAlignment.Center };
            AutomationProperties.SetName(sw,T(pair.Key));
            sw.Checked += delegate { if (isDesktop) desktop = true; else startMenu = true; };
            sw.Unchecked += delegate { if (isDesktop) desktop = false; else startMenu = false; };
            DockPanel.SetDock(sw,Dock.Right); row.Children.Add(sw);
            row.Children.Add(Text(T(pair.Key),14,P("Ink"),600));
            choices.Children.Add(row);
        }
        content.Children.Add(Card(choices,20));
        var where = Text(T("installedIn",SetupPlaces.Shown(folder)),12.5,P("Faint")); where.Margin = new Thickness(2,12,0,0); content.Children.Add(where);
        if (SetupPlaces.TestMode) {
            var note = Text(T("testNoLaunch"),12.5,P("Amber")); note.Margin = new Thickness(2,8,0,0); content.Children.Add(note);
            var close = Btn(T("close"),delegate { ApplyShortcuts(); Close(); },"Primary");
            AddButton(buttons,close);
            if (!Capturing) Dispatcher.BeginInvoke(new Action(delegate { close.Focus(); }),DispatcherPriority.Input);
            return;
        }
        AddButton(buttons,Btn(T("close"),delegate { ApplyShortcuts(); Close(); },"Ghost"));
        var launch = Main(T("launch"),"Kelvaroq " + Version,"play",delegate {
            try { Installed.RequireIdleProfile(); }
            catch (SetupProblem problem) {
                MessageBox.Show(this,T(problem.Message),"Kelvaroq",MessageBoxButton.OK,MessageBoxImage.Information);
                return;
            }
            ApplyShortcuts();
            Process.Start(new ProcessStartInfo(System.IO.Path.Combine(folder,"Kelvaroq.exe")) { UseShellExecute = true, WorkingDirectory = folder });
            Close();
        },true);
        AddButton(buttons,launch);
        if (!Capturing) Dispatcher.BeginInvoke(new Action(delegate { launch.Focus(); }),DispatcherPriority.Input);
    }
    void Failed(StackPanel content,StackPanel buttons) {
        var head = new StackPanel { Orientation = Orientation.Horizontal };
        var badge = new Border { Width = 46, Height = 46, Background = P("DangerSoft"), Child = Glyph(0xE783,21,P("Danger")), Margin = new Thickness(0,0,14,0) };
        ((TextBlock)badge.Child).HorizontalAlignment = HorizontalAlignment.Center;
        head.Children.Add(badge);
        head.Children.Add(Heading(T(uninstall ? "uninstallFailedTitle" : "failedTitle"),26));
        content.Children.Add(head);
        var why = Text(failure ?? "",14,P("Ink")); why.Margin = new Thickness(0,12,0,0); content.Children.Add(why);
        var tail = run != null ? run.LogTail(8).ToList() : (Capturing ? new List<string>{ "2026-12-06 14:02:11.410   RestartManager found an application using one of our files: Kelvaroq", "2026-12-06 14:02:11.412   Can use RestartManager to avoid reboot? No (0: Not shut down)", "2026-12-06 14:02:11.420   Setup cannot continue." } : new List<string>());
        if (tail.Count > 0) {
            var details = new DockPanel { Margin = new Thickness(0,18,0,0) };
            var copy = Btn(T("copy"),delegate { Clipboard.SetText(String.Join("\r\n",tail)); },"Ghost",0xE8C8);
            copy.Visibility = detailsOpen ? Visibility.Visible : Visibility.Collapsed;
            DockPanel.SetDock(copy,Dock.Right); details.Children.Add(copy);
            var toggle = Btn(T("details"),delegate { detailsOpen = !detailsOpen; Show("failed",false); },"Ghost",detailsOpen ? 0xE70E : 0xE70D);
            toggle.HorizontalAlignment = HorizontalAlignment.Left; details.Children.Add(toggle);
            content.Children.Add(details);
            if (detailsOpen) {
                var box = new TextBox { Text = String.Join("\n",tail), IsReadOnly = true, TextWrapping = TextWrapping.Wrap, FontFamily = Mono, FontSize = 11, Foreground = P("Muted"),
                    Background = P("Field"), BorderBrush = P("Edge"), BorderThickness = new Thickness(1), Padding = new Thickness(10), MaxHeight = 170, Margin = new Thickness(0,8,0,0) };
                content.Children.Add(box);
            }
        }
        if (run != null && File.Exists(run.LogFile))
            AddButton(buttons,Btn(T("openLog"),delegate { Process.Start(new ProcessStartInfo(run.LogFile) { UseShellExecute = true }); },"Button",0xE8A5));
        AddButton(buttons,Btn(T("close"),delegate { Close(); },"Ghost"));
        if (!uninstall) AddButton(buttons,Main(T("retry"),"Kelvaroq " + Version,"refresh-cw",delegate { ResetAttempt(); Show("welcome"); }));
    }
    void Cancelled(StackPanel content,StackPanel buttons) {
        content.Children.Add(Heading(T(installed != null ? "cancelledUpdate" : "cancelledTitle"),26));
        var l = Text(T(installed != null ? "keptVersion" : "cancelledLine"),14,P("Muted")); l.Margin = new Thickness(0,8,0,0); content.Children.Add(l);
        AddButton(buttons,Btn(T("close"),delegate { Close(); },"Ghost"));
        AddButton(buttons,Main(T("retry"),"Kelvaroq " + Version,"refresh-cw",delegate { ResetAttempt(); Show("welcome"); }));
    }

    void UninstallConfirm(StackPanel content,StackPanel buttons) {
        content.Children.Add(Heading(T("uninstallTitle"),26));
        var l = Text(T("uninstallLine",installed.Version,SetupPlaces.Shown(installed.Location)),14,P("Muted")); l.Margin = new Thickness(0,8,0,0); content.Children.Add(l);
        var box = new StackPanel();
        var row = new DockPanel();
        var check = new CheckBox { Style = S("Switch"), IsChecked = removeData, VerticalAlignment = VerticalAlignment.Center };
        AutomationProperties.SetName(check,T("removeData"));
        check.IsEnabled = SetupPlaces.CanRemoveProfile;
        check.Checked += delegate { removeData = true; }; check.Unchecked += delegate { removeData = false; };
        DockPanel.SetDock(check,Dock.Right); row.Children.Add(check);
        var words = new StackPanel();
        words.Children.Add(Text(T("removeData"),14,P("Ink"),600));
        var h = Hints.Mark(Text(T("removeDataHint"),12.5,P("Muted"))); h.Margin = new Thickness(0,3,0,0); words.Children.Add(h);
        row.Children.Add(words);
        box.Children.Add(row);
        content.Children.Add(Card(box,20));
        AddButton(buttons,Btn(T("cancel"),delegate { Close(); },"Ghost"));
        AddButton(buttons,Btn(T("uninstall"),StartUninstall,"DangerStyle",0xE74D));
    }
    void StillRunning(StackPanel content,StackPanel buttons) {
        content.Children.Add(Heading(T("runningTitle"),26));
        var l = Text(T("runningLine"),14,P("Muted")); l.Margin = new Thickness(0,8,0,0); content.Children.Add(l);
        AddButton(buttons,Btn(T("cancel"),delegate { Close(); },"Ghost"));
        AddButton(buttons,Btn(T("closeAndUninstall"),delegate {
            var running = Capturing ? new List<Process>() : installed.Running();
            if (!Installed.Close(running)) { failure = T("failInUse"); Show("failed"); return; }
            StartUninstall();
        },"DangerStyle",0xE74D));
    }
    void StartUninstall() {
        if (!Capturing) {
            var running = installed.Running();
            bool open = running.Count > 0;
            foreach (var p in running) p.Dispose();
            if (open && page != "running") { Show("running"); return; }
        }
        run = new BackendRun(BackendRun.NewFolder());
        Show("progress");
        if (Capturing) { run.Start(installed.Uninstaller,run.UninstallArguments(),true); StartPolling(true); return; }
        var current = run; var target = installed;
        Task.Run(delegate {
            try {
                DriverCacheGiveBack.Run(target,true);
                current.Start(target.Uninstaller,current.UninstallArguments(),true);
            } catch (Exception ex) {
                var p = ex as SetupProblem;
                SetupPlaces.Refusal(p == null ? ex.GetType().Name : p.Message);
                Dispatcher.BeginInvoke(new Action(delegate { failure = p != null ? T(p.Message,p.Args) : T("failStart",ex.Message); run = null; Show("failed"); }));
            }
        });
        StartPolling(true);
    }
    void Uninstalled(StackPanel content,StackPanel buttons) {
        content.Children.Add(Heading(T("uninstalledTitle"),26));
        var l = Text(T(removeData ? "uninstalledRemoved" : "uninstalledKept"),14,P("Muted")); l.Margin = new Thickness(0,8,0,0); content.Children.Add(l);
        var locked = Capturing ? SampleLocked : run == null ? new List<string>() : run.Locked();
        if (locked.Count > 0) {
            var box = new StackPanel();
            box.Children.Add(Text(T("lockedAtRestart"),13.5,P("Amber"),600));
            foreach (var path in locked.Take(6)) { var f = Text(SetupPlaces.Shown(path),12,P("Muted")); f.FontFamily = Mono; f.Margin = new Thickness(0,4,0,0); box.Children.Add(f); }
            if (locked.Count > 6) box.Children.Add(Text("…",12,P("Muted")));
            content.Children.Add(Card(box,16));
        }
        AddButton(buttons,Btn(T("close"),delegate { Close(); },"Primary"));
    }
    List<string> SampleLocked = new List<string>();
    void NotInstalled(StackPanel content,StackPanel buttons) {
        content.Children.Add(Heading(T("notInstalled"),26));
        AddButton(buttons,Btn(T("close"),delegate { Close(); },"Primary"));
    }

    internal void Preset(string dir,bool everyone) {
        if (installed != null) return;
        if (everyone) allUsers = true;
        if (!String.IsNullOrWhiteSpace(dir) && System.IO.Path.IsPathRooted(dir)) folder = dir.TrimEnd('\\');
        else if (everyone) folder = SetupPlaces.DefaultFolder(true);
        Show(page,false);
    }
}
}
