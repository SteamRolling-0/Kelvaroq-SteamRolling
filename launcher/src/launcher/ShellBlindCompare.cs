// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;

namespace Kelvaroq {
internal sealed partial class Shell {
    static readonly Random BlindDraws = new Random();

    readonly bool blindWide = Product.Enabled("KELVAROQ_BLIND_WIDE");

    sealed class BlindView {
        internal BenchRecord A, B;
        internal BenchRoute Route;
        internal List<BenchCaptures.Pair> Places;
        internal int At;
        internal Random Random;
        internal BlindChoice.Round Round;
        internal BlindChoice.Vote? Vote;
        internal Grid Shade;
        internal StackPanel Content, Votes;
        internal UniformGrid Row;
        internal readonly StackPanel[] Columns = new StackPanel[2], Heads = new StackPanel[2];
        internal readonly Border[] Frames = new Border[2];
        internal readonly Image[] Pictures = new Image[2];
        internal TextBlock Ask, Said;
        internal Button Left, None, Right, Another, Close;
    }

    sealed class BlindCard : Grid {
        readonly BlindView blind;
        readonly Thickness padding;
        readonly WrapPanel actions;

        internal BlindCard(BlindView view,Thickness inset,WrapPanel buttons) {
            blind = view; padding = inset; actions = buttons;
            Margin = new Thickness(DialogRoom / 2,0,DialogRoom / 2,0);
        }

        static double HeightExcept(StackPanel stack,UIElement except,double width) {
            double height = 0;
            foreach (UIElement child in stack.Children) {
                if (child == except) continue;
                child.Measure(new Size(width,Double.PositiveInfinity));
                height += child.DesiredSize.Height;
            }
            return height;
        }

        protected override Size MeasureOverride(Size available) {
            double width = Math.Max(0,available.Width - padding.Left - padding.Right);
            actions.Measure(new Size(width,Double.PositiveInfinity));
            double room = available.Height - padding.Top - padding.Bottom - actions.DesiredSize.Height
                - HeightExcept(blind.Content,blind.Row,width) - blind.Row.Margin.Top - blind.Row.Margin.Bottom;
            double labels = 0;
            for (int i = 0; i < 2; i++) {
                var column = blind.Columns[i];
                double side = Math.Max(0,width / 2 - column.Margin.Left - column.Margin.Right);
                labels = Math.Max(labels,HeightExcept(column,blind.Frames[i],side));
            }
            double limit = Math.Max(blind.Frames[0].MinHeight,Math.Floor(room - labels));
            foreach (var image in blind.Pictures) image.MaxHeight = limit;
            return base.MeasureOverride(available);
        }
    }

    internal static BlindChoice.Vote? BlindKey(Key key,ModifierKeys modifiers) {
        if (modifiers != ModifierKeys.None) return null;
        switch (key) {
            case Key.Left: return BlindChoice.Vote.Left;
            case Key.Right: return BlindChoice.Vote.Right;
            case Key.Down: return BlindChoice.Vote.None;
            default: return null;
        }
    }

    BlindView ShowBlindCompare(BenchRecord a,BenchRecord b,BenchRoute route,List<BenchCaptures.Pair> places,IInputElement back,Random random) {
        if (overlay == null || places == null || places.Count == 0) return null;
        var blind = new BlindView { A = a, B = b, Route = route, Places = places, Random = random ?? BlindDraws, Shade = new Grid { Background = P("Shade") },
            Content = new StackPanel() };
        var actions = new WrapPanel { Margin = new Thickness(0,16,0,0) };
        var padding = new Thickness(28,24,28,22);
        Grid card;
        if (blindWide) {
            card = new BlindCard(blind,padding,actions);
        } else {
            double wide = overlay.ActualWidth > 0 ? overlay.ActualWidth : view.Width;
            card = new Grid { Width = Math.Max(560,Math.Min(1600,wide - 80)), HorizontalAlignment = HorizontalAlignment.Center };
        }
        card.VerticalAlignment = VerticalAlignment.Center;
        var face = DialogFace(card,padding);
        var covered = overlay.Children.OfType<UIElement>().Where(x => x.Visibility == Visibility.Visible).ToList();
        Action close = delegate {
            overlay.Children.Remove(blind.Shade);
            foreach (var shown in covered) shown.Visibility = Visibility.Visible;
            if (back != null) back.Focus();
        };
        blind.Another = Btn(T("blindAnother"),delegate { blind.At = (blind.At + 1) % blind.Places.Count; BlindRound(blind); },"Button",GlyphOf(0xE72C));
        blind.Another.Margin = new Thickness(0,0,10,0);
        blind.Close = Btn(T("close"),delegate { close(); },"Ghost");
        actions.Children.Add(blind.Another); actions.Children.Add(blind.Close);
        card.Children.Add(face); FitDialog(card,face,blind.Content,actions);
        blind.Shade.Children.Add(card);
        blind.Shade.MouseDown += (s,e) => { if (e.OriginalSource == blind.Shade) close(); };
        blind.Shade.KeyDown += (s,e) => { if (e.Key == Key.Escape) { close(); e.Handled = true; } };
        blind.Shade.PreviewKeyDown += (s,e) => {
            var vote = BlindKey(e.Key,Keyboard.Modifiers);
            if (!vote.HasValue || blind.Vote.HasValue) return;
            e.Handled = true;
            Guard(delegate { BlindVote(blind,vote.Value); });
        };
        blind.Shade.Tag = blind;
        AutomationProperties.SetName(card,T("blindTitle"));
        foreach (var under in covered) under.Visibility = Visibility.Collapsed;
        overlay.Children.Add(blind.Shade);
        BlindRound(blind);
        Motion.Enter(card,12);
        return blind;
    }

    void BlindRound(BlindView blind) {
        var place = blind.Places[blind.At];
        blind.Round = BlindChoice.Draw(blind.A,blind.B,place,blind.Random);
        blind.Vote = null; blind.Said = null;
        var content = blind.Content;
        content.Children.Clear();
        content.Children.Add(Heading(T("blindTitle"),19,P("Ink")));
        var where = Text(ZoneName(blind.Route,place.Zone) + " · " + ShotPoint(place.Point),12.5,P("Muted")); where.Margin = new Thickness(0,4,0,0);
        content.Children.Add(where);
        blind.Ask = Text(T("blindAsk"),14,P("Ink")); blind.Ask.Margin = new Thickness(0,12,0,0); blind.Ask.Focusable = true;
        content.Children.Add(blind.Ask);
        double tall = overlay.ActualHeight > 0 ? overlay.ActualHeight : view.Height;
        blind.Row = new UniformGrid { Columns = 2, Margin = new Thickness(0,14,0,0) };
        for (int i = 0; i < 2; i++) {
            var column = new StackPanel { Margin = new Thickness(i == 0 ? 0 : 6,0,i == 0 ? 6 : 0,0) };
            var head = new StackPanel { Orientation = Orientation.Horizontal, Margin = new Thickness(0,0,0,8) };
            head.Children.Add(Text(T(i == 0 ? "blindLeft" : "blindRight"),12.5,P("Muted")));
            column.Children.Add(head);
            var image = new Image { Stretch = Stretch.Uniform, HorizontalAlignment = HorizontalAlignment.Center };
            if (!blindWide) image.MaxHeight = Math.Max(180,tall - 380);
            AutomationProperties.SetName(image,T(i == 0 ? "blindLeftPicture" : "blindRightPicture"));
            blind.Frames[i] = new Border { Background = P("Field"), MinHeight = 120, Child = image };
            column.Children.Add(blind.Frames[i]);
            blind.Columns[i] = column; blind.Heads[i] = head; blind.Pictures[i] = image;
            blind.Row.Children.Add(column);
        }
        content.Children.Add(blind.Row);
        ShowPicturePair(blind.Pictures[0],blind.Round.LeftShot.FilePath,blind.Pictures[1],blind.Round.RightShot.FilePath);
        blind.Votes = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Center, Margin = new Thickness(0,16,0,0) };
        blind.Left = BlindVoteButton(T("blindLeft"),"←",delegate { BlindVote(blind,BlindChoice.Vote.Left); });
        blind.None = BlindVoteButton(T("blindNone"),"↓",delegate { BlindVote(blind,BlindChoice.Vote.None); });
        blind.Right = BlindVoteButton(T("blindRight"),"→",delegate { BlindVote(blind,BlindChoice.Vote.Right); });
        blind.None.Margin = new Thickness(10,0,10,0);
        blind.Votes.Children.Add(blind.Left); blind.Votes.Children.Add(blind.None); blind.Votes.Children.Add(blind.Right);
        content.Children.Add(blind.Votes);
        blind.Another.Visibility = Visibility.Collapsed;
        var ask = blind.Ask;
        Dispatcher.BeginInvoke(new Action(delegate { ask.Focus(); }),DispatcherPriority.Input);
    }
    Button BlindVoteButton(string caption,string key,Action act) {
        var button = Btn(caption,act,"Button");
        var row = new StackPanel { Orientation = Orientation.Horizontal };
        var words = new TextBlock { Text = caption, VerticalAlignment = VerticalAlignment.Center }; Kit.SetCenterText(words,true);
        var cap = KeyCap(key); cap.Margin = new Thickness(10,0,0,0);
        row.Children.Add(words); row.Children.Add(cap);
        button.Content = row;
        return button;
    }
    void ShowPicturePair(Image left,string leftPath,Image right,string rightPath) {
        Func<BitmapSource[]> decode = () => new[]{ BenchCaptures.Picture(leftPath,BenchCaptures.MostWidth), BenchCaptures.Picture(rightPath,BenchCaptures.MostWidth) };
        if (demo) { var both = decode(); left.Source = both[0]; right.Source = both[1]; return; }
        if (System.Threading.SynchronizationContext.Current == null) return;
        var ui = TaskScheduler.FromCurrentSynchronizationContext();
        Task.Run(decode).ContinueWith(t => { if (t.Status == TaskStatus.RanToCompletion) { left.Source = t.Result[0]; right.Source = t.Result[1]; } },ui);
    }

    void BlindVote(BlindView blind,BlindChoice.Vote vote) {
        if (blind.Vote.HasValue) return;
        blind.Vote = vote;
        var round = blind.Round;
        BenchRecord left = round.LeftRun, right = round.RightRun, chosen = round.Chosen(vote);
        string chose = vote == BlindChoice.Vote.Left ? T("blindChoseLeft",BlindRunWords(left,right))
            : vote == BlindChoice.Vote.Right ? T("blindChoseRight",BlindRunWords(right,left)) : T("blindChoseNone");
        var named = new List<string> { chose };
        for (int i = 0; i < 2; i++) {
            BenchRecord r = i == 0 ? left : right, other = i == 0 ? right : left;
            string words = BlindRunWords(r,other), figures = T("blindFigures",BlindFigure(r.Fps),BlindFigure(r.Low1));
            string name = T("blindPictureSaid",T(i == 0 ? "blindLeftPicture" : "blindRightPicture"),words,figures);
            AutomationProperties.SetName(blind.Pictures[i],name);
            named.Add(name + ".");
            if (r == chosen) { var badge = BenchBadge(T("blindChosen"),"TealSoft","Teal"); badge.Margin = new Thickness(10,0,0,0); blind.Heads[i].Children.Add(badge); }
            var mode = Text(words,13.5,P("Ink"),600); mode.Margin = new Thickness(0,10,0,0);
            var rate = Text(figures,13,P("Ink")); rate.Margin = new Thickness(0,3,0,0);
            var run = Text(BenchConsole(r) + " · " + (r.Version ?? "—") + " · " + r.At.ToLocalTime().ToString("g",locale.Culture),12,P("Muted")); run.Margin = new Thickness(0,3,0,0);
            blind.Columns[i].Children.Add(mode); blind.Columns[i].Children.Add(rate); blind.Columns[i].Children.Add(run);
        }
        named.Add(T("blindStill"));
        blind.Said = Text(chose,14,P("Ink"),600); blind.Said.Margin = blind.Ask.Margin; blind.Said.Focusable = true;
        AutomationProperties.SetName(blind.Said,String.Join(" ",named));
        var still = Text(T("blindStill"),12.5,P("Muted")); still.Margin = new Thickness(0,4,0,0);
        int at = blind.Content.Children.IndexOf(blind.Ask);
        blind.Content.Children.Insert(at + 1,blind.Said); blind.Content.Children.Insert(at + 2,still);
        blind.Ask.Visibility = Visibility.Collapsed;
        blind.Votes.Visibility = Visibility.Collapsed;
        blind.Another.Visibility = blind.Places.Count > 1 ? Visibility.Visible : Visibility.Collapsed;
        var said = blind.Said;
        Dispatcher.BeginInvoke(new Action(delegate { said.Focus(); }),DispatcherPriority.Input);
    }
    string BlindRunWords(BenchRecord r,BenchRecord other) {
        string words = BenchSettingsLine(r);
        if (BenchConsole(r) != BenchConsole(other)) return BenchConsole(r) + " · " + words;
        if (words != BenchSettingsLine(other)) return words;
        return words + " · " + (r.Version != other.Version ? r.Version ?? "—" : r.At.ToLocalTime().ToString("g",locale.Culture));
    }
    string BlindFigure(double? value) { return value.HasValue ? value.Value.ToString("0.0",locale.Culture) : "—"; }

    static readonly string[] BlindShots = { "bench-blind", "bench-blind-reveal" };
    void BlindShot(string shot) {
        var runs = DemoBenchHistory();
        BenchRecord a = runs[1], b = runs[0];
        a.Folder = DemoShotsRun("20261208-201500",true,0); b.Folder = DemoShotsRun("20261209-201500",true,1);
        ShowBenchCompare(current,a,b);
        var places = BlindChoice.Places(a,BenchCaptures.Read(a.Folder),b,BenchCaptures.Read(b.Folder));
        int night = places.FindIndex(p => p.Zone == 2 && p.Point == 3);
        if (night > 0) places = places.Skip(night).Concat(places.Take(night)).ToList();
        var blind = ShowBlindCompare(a,b,DemoRoute,places,null,new Random(11));
        if (shot == "bench-blind-reveal" && blind != null) BlindVote(blind,BlindChoice.Vote.Right);
    }
}
}
