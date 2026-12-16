// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;

namespace Kelvaroq {
internal sealed partial class Shell {
    ListBox startPointsList;
    TextBlock startPointsEmpty;
    Button startOpen, startAgain, startRemove;
    FrameworkElement startPointsCard;
    StartPointChannel.Catalog startCatalog;

    void StartPointsCard(Panel column) {
        var card = Card(column,T("startPoints"));
        startPointsCard = column.Children[column.Children.Count - 1] as FrameworkElement;
        startPointsList = new ListBox { MaxHeight = 260, Background = Brushes.Transparent, BorderThickness = new Thickness(0), Margin = new Thickness(-6,4,-6,0),
            Foreground = P("Ink") };
        ScrollViewer.SetHorizontalScrollBarVisibility(startPointsList,ScrollBarVisibility.Disabled);
        AutomationProperties.SetName(startPointsList,T("startPoints"));
        startPointsEmpty = Text(T("startEmpty"),13.5,P("Muted")); startPointsEmpty.Margin = new Thickness(0,6,0,6);
        card.Children.Add(startPointsList); card.Children.Add(startPointsEmpty);
        var actions = Actions(card,12);
        startOpen = Add(actions,Btn(T("startOpen"),delegate { OpenStartPoint(false); },"Primary",Icons.Of("play")));
        startAgain = Add(actions,Btn(T("startAgain"),delegate { OpenStartPoint(true); },"Button",Icons.Of("rotate-ccw")));
        var keep = Add(actions,Btn(T("startSave"),delegate { NewStartPoint(); },"Button",Icons.Of("save")));
        startRemove = Add(actions,Btn(T("startRemove"),RemoveStartPoint,"DangerStyle",Icons.Of("trash")));
        WhilePlaying(keep);
        startPointsList.SelectionChanged += delegate { StartPointButtons(); };
        FillStartPoints();
    }
    List<StartPoint> StartPointsShown() {
        if (demo) return DemoStartPoints();
        if (startCatalog == null) startCatalog = StartPointChannel.Cached(home,Preview);
        bool title = current != null && Benchmark.Supports(current);
        var list = StartPoints.List(home,Benchmark.BundledSave,startCatalog,locale.Code).Where(x => title || x.Origin == StartPoints.OriginOwn).ToList();
        foreach (var x in list.Where(x => x.Origin == StartPoints.OriginBenchmark)) { x.Name = T("startBenchName"); x.Situation = T("startBenchSituation"); }
        return list;
    }
    void FillStartPoints() {
        if (startPointsList == null) return;
        var before = SelectedStartPoint();
        List<StartPoint> points;
        try { points = StartPointsShown(); }
        catch (Exception e) { if (!(e is System.IO.IOException || e is UnauthorizedAccessException || e is Problem)) throw; points = new List<StartPoint>(); }
        var profiles = demo ? DemoProfiles() : prefs.profiles ?? new List<PlayerProfile>();
        startPointsList.Items.Clear();
        foreach (var point in points) {
            var row = new DockPanel();
            var badge = Badge(T(point.Origin == StartPoints.OriginBenchmark ? "startOriginBenchmark" : point.Origin == StartPoints.OriginTeam ? "startOriginTeam" : "startOriginOwn"),
                P("Raised"),P("Muted"));
            badge.VerticalAlignment = VerticalAlignment.Top; badge.Margin = new Thickness(12,2,0,0);
            DockPanel.SetDock(badge,Dock.Right); row.Children.Add(badge);
            var text = new StackPanel();
            text.Children.Add(Line(point.Name ?? point.Id,13.5,P("Ink"),600));
            if (!String.IsNullOrEmpty(point.Situation)) text.Children.Add(Text(point.Situation,12.5,P("Muted")));
            var own = profiles.FirstOrDefault(x => x.kind == PlayerProfiles.Start && x.point == point.Id);
            if (own != null) { var made = Line(T("startProfileLine",own.name),12,P("Faint")); made.Margin = new Thickness(0,2,0,0); text.Children.Add(made); }
            row.Children.Add(text);
            var item = new ListBoxItem { Content = row, Tag = point };
            AutomationProperties.SetName(item,(point.Name ?? point.Id) + (String.IsNullOrEmpty(point.Situation) ? "" : ", " + point.Situation));
            startPointsList.Items.Add(item);
            if (before != null && before.Id == point.Id) item.IsSelected = true;
        }
        if (startPointsList.SelectedItem == null && points.Count > 0) startPointsList.SelectedIndex = 0;
        startPointsList.Visibility = points.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
        startPointsEmpty.Visibility = points.Count > 0 ? Visibility.Collapsed : Visibility.Visible;
        StartPointButtons();
    }
    StartPoint SelectedStartPoint() {
        var item = startPointsList == null ? null : startPointsList.SelectedItem as ListBoxItem;
        return item == null ? null : item.Tag as StartPoint;
    }
    PlayerProfile StartProfile(StartPoint point) {
        return point == null ? null : demo ? DemoProfiles().FirstOrDefault(x => x.point == point.Id) : StartPoints.ProfileFor(prefs,point.Id);
    }
    void StartPointButtons() {
        if (startOpen == null) return;
        var point = SelectedStartPoint();
        var own = StartProfile(point);
        bool inUse = own != null && own.id == ProfileInUseId;
        startOpen.IsEnabled = point != null && !inUse && !playing;
        startAgain.IsEnabled = own != null && !playing;
        startRemove.IsEnabled = point != null && point.Origin == StartPoints.OriginOwn;
        if (playing) { WhilePlaying(startOpen); WhilePlaying(startAgain); }
    }

    void OpenStartPoint(bool again) {
        var point = SelectedStartPoint();
        if (point == null) return;
        var own = StartProfile(point);
        if (again && own == null) return;
        if (SavesHeld()) throw new Problem("savesHeld");
        string leaving = ProfileName(demo ? null : PlayerProfiles.InUse(prefs));
        string body = again ? T("startAgainBody",own.name) : own != null ? T("profileUseBody",leaving) : T("startOpenBody");
        Ask(T(again ? "startAgainAsk" : "startOpenAsk",point.Name),body,T(again ? "startAgainDo" : "startOpenDo"),delegate {
            if (demo) return;
            if (SavesHeld()) throw new Problem("savesHeld");
            Work(() => QueueSettings(() => StartPoints.Open(point,again,prefs,home,BuildId,EngineRuns,DateTime.UtcNow,x => StartPointChannel.Fetch(home,x.Remote))),
                T("busy"),null,null,T("startOpened",point.Name));
        },again);
    }

    void NewStartPoint(string shot = null) {
        if (overlay == null) return;
        var shade = new Grid { Background = P("Shade") };
        StackPanel body;
        var card = FloatingCard(480,"Accent",out body);
        body.Children.Add(Heading(T("startSaveTitle"),19,P("Ink")));
        var from = Text(T("startSaveFrom",ProfileName(demo ? null : PlayerProfiles.InUse(prefs))),13,P("Muted")); from.Margin = new Thickness(0,6,0,0);
        body.Children.Add(from);
        var name = new TextBox { Style = S("FieldStyle"), Tag = T("startName"), MaxLength = Presets.MostName, MinHeight = 34, Margin = new Thickness(0,16,0,0), Text = shot ?? "" };
        AutomationProperties.SetName(name,T("startName"));
        body.Children.Add(name);
        var situation = new TextBox { Style = S("FieldStyle"), Tag = T("startSituation"), MaxLength = StartPoints.MostSituation, MinHeight = 34, Margin = new Thickness(0,10,0,0),
            Text = shot != null ? "Halfway up, the storm about to break" : "" };
        AutomationProperties.SetName(situation,T("startSituation"));
        body.Children.Add(situation);
        var buttons = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right, Margin = new Thickness(0,24,0,0) };
        bool wasEnabled = layout.IsEnabled;
        Action close = delegate { overlay.Children.Remove(shade); if (!Locked) layout.IsEnabled = wasEnabled; };
        Action keep = delegate {
            if (demo) { close(); return; }
            string chosen = Presets.Clean(name.Text), words = situation.Text;
            if (chosen == null) throw new Problem("startNameEmpty");
            if (SavesHeld()) throw new Problem("savesHeld");
            string data = prefs.ActiveData;
            close();
            Work(() => Task.Run(delegate { StartPoints.SaveOwn(home,data,BuildId,chosen,words,DateTime.UtcNow); }),T("busy"),null,null,T("startSaved",chosen));
        };
        var cancel = Btn(T("cancel"),delegate { close(); },"Button");
        var ok = Btn(T("startSaveDo"),keep,"Primary",Icons.Of("save"));
        ok.Margin = new Thickness(10,0,0,0);
        buttons.Children.Add(cancel); buttons.Children.Add(ok);
        body.Children.Add(buttons);
        KeyEventHandler enter = (s,e) => { if (e.Key == Key.Enter) { e.Handled = true; Guard(keep); } };
        name.KeyDown += enter; situation.KeyDown += enter;
        Dialog(shade,card,T("startSaveTitle"),name,close);
    }
    void RemoveStartPoint() {
        var point = SelectedStartPoint();
        if (point == null || point.Origin != StartPoints.OriginOwn) return;
        Ask(T("startRemoveAsk",point.Name),T("startRemoveBody"),T("startRemoveDo"),delegate {
            if (demo) return;
            StartPoints.RemoveOwn(home,point);
            FillStartPoints();
        },true);
    }

    List<StartPoint> DemoStartPoints() {
        return new List<StartPoint> {
            new StartPoint { Id = StartPoints.OriginBenchmark, Origin = StartPoints.OriginBenchmark, Name = T("startBenchName"), Situation = T("startBenchSituation") },
            new StartPoint { Id = "team-harbor-night", Origin = StartPoints.OriginTeam,
                Name = StartPointChannel.Localized(new Dictionary<string,string> { {"en","Harbor at night"} },locale.Code),
                Situation = StartPointChannel.Localized(DemoHarborSituation,locale.Code) },
            new StartPoint { Id = "own-5e2a7c90d1f3", Origin = StartPoints.OriginOwn, Name = "Lighthouse climb", Situation = "Halfway up, rain starting.", Added = Demo.Clock.AddDays(-1) } };
    }
    internal static readonly Dictionary<string,string> DemoHarborSituation = new Dictionary<string,string> {
        {"en","Docks district, 22:00, the last ferry about to leave."},
        {"fr","Quartier des docks, 22 h, le dernier ferry sur le départ."},
        {"es","Barrio de los muelles, 22:00, el último ferri a punto de zarpar."},
        {"de","Hafenviertel, 22:00 Uhr, die letzte Fähre legt gleich ab."},
        {"it","Quartiere del porto, ore 22:00, l'ultimo traghetto sta per partire."},
        {"zh-CN","港区，22:00。末班渡轮即将启航。"},
        {"pl","Dzielnica portowa, 22:00. Za chwilę odpływa ostatni prom."},
        {"pt-BR","Bairro das docas, 22h, a última balsa prestes a partir."},
        {"ru","Район доков, 22:00, последний паром вот-вот отойдёт."} };
}
}
