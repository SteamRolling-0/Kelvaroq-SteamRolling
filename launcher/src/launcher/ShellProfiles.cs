// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;

namespace Kelvaroq {
internal sealed partial class Shell {
    string history { get { return PlayerProfiles.HistoryOf(prefs,home); } }

    ListBox profilesList;
    Button profileUse, profileRename, profileDelete;
    FrameworkElement profilesCard;

    sealed class ProfileLine {
        internal string Id, Name, Detail;
        internal bool InUse;
        internal PlayerProfile Profile;
    }
    List<PlayerProfile> ProfilesShown { get { return demo ? DemoProfiles() : prefs.profiles ?? new List<PlayerProfile>(); } }
    string ProfileInUseId { get { return demo ? PlayerProfiles.DefaultId : PlayerProfiles.IdOf(PlayerProfiles.InUse(prefs)); } }
    string ProfileName(PlayerProfile x) { return x == null ? T("profileMain") : x.name; }

    void ProfilesCard(Panel column) {
        var card = Card(column,T("profiles"));
        profilesCard = column.Children[column.Children.Count - 1] as FrameworkElement;
        profilesList = new ListBox { MaxHeight = 214, Background = Brushes.Transparent, BorderThickness = new Thickness(0), Margin = new Thickness(-6,4,-6,0),
            Foreground = P("Ink") };
        ScrollViewer.SetHorizontalScrollBarVisibility(profilesList,ScrollBarVisibility.Disabled);
        AutomationProperties.SetName(profilesList,T("profiles"));
        card.Children.Add(profilesList);
        var actions = Actions(card,12);
        profileUse = Add(actions,Btn(T("profileUse"),UseProfile,"Primary",Icons.Of("check")));
        var create = Add(actions,Btn(T("profileNew"),delegate { NewProfile(); },"Button",Icons.Of("plus")));
        profileRename = Add(actions,Btn(T("profileRename"),RenameProfile,"Button"));
        profileDelete = Add(actions,Btn(T("profileDelete"),DeleteProfile,"DangerStyle",Icons.Of("trash")));
        WhilePlaying(create);
        profilesList.SelectionChanged += delegate { ProfileButtons(); };
        profilesList.MouseDoubleClick += (s,e) => { if (profileUse.IsEnabled) Guard(UseProfile); };
        FillProfiles();
    }
    void FillProfiles() {
        if (profilesList == null) return;
        var selected = SelectedProfile();
        string kept = selected != null ? selected.Id : ProfileInUseId, inUse = ProfileInUseId;
        var lines = new List<ProfileLine> { new ProfileLine { Id = PlayerProfiles.DefaultId, Name = T("profileMain"), InUse = inUse == PlayerProfiles.DefaultId } };
        foreach (var x in ProfilesShown) {
            string created = DateTimeOffset.FromUnixTimeSeconds(x.created).ToLocalTime().ToString("d",locale.Culture);
            lines.Add(new ProfileLine { Id = x.id, Name = x.name, Profile = x, InUse = x.id == inUse,
                Detail = x.kind == PlayerProfiles.Start ? T("profileStartKind") : T("profileMadeOn",created) });
        }
        profilesList.Items.Clear();
        foreach (var line in lines) {
            var row = new DockPanel();
            if (line.InUse) { var badge = Badge(T("profileInUse"),P("AccentSoft"),P("AccentLine")); DockPanel.SetDock(badge,Dock.Right); row.Children.Add(badge); }
            var text = new StackPanel();
            text.Children.Add(Line(line.Name,13.5,P("Ink"),600));
            if (line.Detail != null) text.Children.Add(Line(line.Detail,12.5,P("Muted")));
            row.Children.Add(text);
            var item = new ListBoxItem { Content = row, Tag = line };
            AutomationProperties.SetName(item,line.Name + (line.Detail != null ? ", " + line.Detail : "") + (line.InUse ? ", " + T("profileInUse") : ""));
            profilesList.Items.Add(item);
            if (line.Id == kept) item.IsSelected = true;
        }
        ProfileButtons();
    }
    ProfileLine SelectedProfile() {
        var item = profilesList == null ? null : profilesList.SelectedItem as ListBoxItem;
        return item == null ? null : item.Tag as ProfileLine;
    }
    void ProfileButtons() {
        var line = SelectedProfile();
        if (profileUse == null) return;
        profileUse.IsEnabled = line != null && !line.InUse && !playing;
        profileRename.IsEnabled = line != null && line.Profile != null;
        profileDelete.IsEnabled = line != null && line.Profile != null && !line.InUse && !playing;
        if (playing) { WhilePlaying(profileUse); WhilePlaying(profileDelete); }
    }

    void UseProfile() {
        var line = SelectedProfile();
        if (line == null || line.InUse) return;
        if (SavesHeld()) throw new Problem("savesHeld");
        string leaving = ProfileName(demo ? null : PlayerProfiles.InUse(prefs));
        Ask(T("profileUseAsk",line.Name),T("profileUseBody",leaving),T("profileUseDo"),delegate {
            if (demo) return;
            if (SavesHeld()) throw new Problem("savesHeld");
            string id = line.Id;
            Work(() => QueueSettings(() => PlayerProfiles.Switch(prefs,home,id,BuildId,EngineRuns,DateTime.UtcNow)),T("busy"),null,null,T("profileSwitched",line.Name));
        });
    }

    void NewProfile(string shot = null) {
        if (overlay == null) return;
        var shade = new Grid { Background = P("Shade") };
        StackPanel body;
        var card = FloatingCard(480,"Accent",out body);
        body.Children.Add(Heading(T("profileNewTitle"),19,P("Ink")));
        var name = new TextBox { Style = S("FieldStyle"), Tag = T("profileName"), MaxLength = Presets.MostName, MinHeight = 34, Margin = new Thickness(0,16,0,0),
            Text = shot ?? "" };
        AutomationProperties.SetName(name,T("profileName"));
        body.Children.Add(name);
        var graphicsLabel = Text(T("profileGraphics"),13.5,P("Ink"),600); graphicsLabel.Margin = new Thickness(0,16,0,6);
        body.Children.Add(graphicsLabel);
        List<Presets.Preset> presets;
        try { presets = demo ? DemoPresets() : Presets.List(home); }
        catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; presets = new List<Presets.Preset>(); }
        var graphics = new ComboBox { MinWidth = 260, HorizontalAlignment = HorizontalAlignment.Left };
        graphics.Items.Add(new ComboBoxItem { Content = T("profileGraphicsCurrent") });
        foreach (var p in presets) graphics.Items.Add(new ComboBoxItem { Content = p.Name });
        graphics.SelectedIndex = 0;
        AutomationProperties.SetName(graphics,T("profileGraphics"));
        body.Children.Add(graphics);
        var useRow = new StackPanel { Orientation = Orientation.Horizontal, Margin = new Thickness(0,18,0,0) };
        var now = new CheckBox { Style = S("Check"), IsChecked = true, Margin = new Thickness(0,0,8,0) };
        AutomationProperties.SetName(now,T("profileUseNow"));
        var useWords = Text(T("profileUseNow"),13.5,P("Ink")); useWords.Cursor = Cursors.Hand;
        useRow.Children.Add(now); useRow.Children.Add(useWords);
        body.Children.Add(useRow);
        var note = Text(T("profileUseNowNote"),12.5,P("Muted")); note.Margin = new Thickness(28,4,0,0);
        body.Children.Add(note);
        Action follow = delegate { note.Visibility = now.IsChecked == true ? Visibility.Visible : Visibility.Collapsed; };
        now.Click += delegate { follow(); };
        useWords.MouseLeftButtonUp += delegate { now.IsChecked = now.IsChecked != true; follow(); };
        var buttons = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right, Margin = new Thickness(0,24,0,0) };
        bool wasEnabled = layout.IsEnabled;
        Action close = delegate { overlay.Children.Remove(shade); if (!Locked) layout.IsEnabled = wasEnabled; };
        Action create = delegate {
            if (demo) { close(); return; }
            string chosen = name.Text, preset = graphics.SelectedIndex > 0 ? presets[graphics.SelectedIndex - 1].Name : null;
            bool use = now.IsChecked == true;
            if (Presets.Clean(chosen) == null) throw new Problem("profileNameEmpty");
            if (PlayerProfiles.Taken(prefs,Presets.Clean(chosen),null)) throw new Problem("profileNameTaken",Presets.Clean(chosen));
            if (use && SavesHeld()) throw new Problem("savesHeld");
            close();
            Work(() => QueueSettings(delegate {
                var made = PlayerProfiles.Create(prefs,home,chosen,PlayerProfiles.Player,null,preset,DateTime.UtcNow);
                if (use) PlayerProfiles.Switch(prefs,home,made.id,BuildId,EngineRuns,DateTime.UtcNow);
            }),T("busy"),null,null,use ? T("profileSwitched",Presets.Clean(chosen)) : T("profileMade",Presets.Clean(chosen)));
        };
        var cancel = Btn(T("cancel"),delegate { close(); },"Button");
        var ok = Btn(T("profileCreate"),create,"Primary",Icons.Of("plus"));
        ok.Margin = new Thickness(10,0,0,0);
        buttons.Children.Add(cancel); buttons.Children.Add(ok);
        body.Children.Add(buttons);
        name.KeyDown += (s,e) => { if (e.Key == Key.Enter) { e.Handled = true; Guard(create); } };
        Dialog(shade,card,T("profileNewTitle"),name,close);
    }
    void RenameProfile() {
        var line = SelectedProfile();
        if (line == null || line.Profile == null || overlay == null) return;
        var shade = new Grid { Background = P("Shade") };
        StackPanel body;
        var card = FloatingCard(440,"Accent",out body);
        body.Children.Add(Heading(T("profileRenameTitle"),19,P("Ink")));
        var name = new TextBox { Style = S("FieldStyle"), Tag = T("profileName"), MaxLength = Presets.MostName, MinHeight = 34, Margin = new Thickness(0,16,0,0), Text = line.Name };
        AutomationProperties.SetName(name,T("profileName"));
        body.Children.Add(name);
        var buttons = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right, Margin = new Thickness(0,24,0,0) };
        bool wasEnabled = layout.IsEnabled;
        Action close = delegate { overlay.Children.Remove(shade); if (!Locked) layout.IsEnabled = wasEnabled; };
        Action rename = delegate {
            string chosen = name.Text;
            close();
            if (demo) { FillProfiles(); return; }
            Work(() => QueueSettings(() => PlayerProfiles.Rename(prefs,home,line.Id,chosen)),T("busy"));
        };
        var cancel = Btn(T("cancel"),delegate { close(); },"Button");
        var ok = Btn(T("profileRenameDo"),rename,"Primary",Icons.Of("check"));
        ok.Margin = new Thickness(10,0,0,0);
        buttons.Children.Add(cancel); buttons.Children.Add(ok);
        body.Children.Add(buttons);
        name.KeyDown += (s,e) => { if (e.Key == Key.Enter) { e.Handled = true; Guard(rename); } };
        Dialog(shade,card,T("profileRenameTitle"),name,close);
        name.SelectAll();
    }
    void DeleteProfile() {
        var line = SelectedProfile();
        if (line == null || line.Profile == null || line.InUse) return;
        if (SavesHeld()) throw new Problem("savesHeld");
        Ask(T("profileDeleteAsk",line.Name),T("profileDeleteBody"),T("profileDeleteDo"),delegate {
            if (demo) return;
            if (SavesHeld()) throw new Problem("savesHeld");
            string id = line.Id;
            Work(() => QueueSettings(delegate { PlayerProfiles.Remove(prefs,home,id,BuildId,EngineRuns); }),T("busy"),null,null,T("profileDeleted",line.Name));
        },true);
    }
    void Dialog(Grid shade,Grid card,string name,Control focus,Action close) {
        shade.Children.Add(card);
        shade.PreviewKeyDown += (s,e) => { if (e.Key == Key.Escape) { close(); e.Handled = true; } };
        AutomationProperties.SetName(card,name);
        layout.IsEnabled = false;
        overlay.Children.Add(shade);
        Motion.Enter(card,12,0,200);
        Dispatcher.BeginInvoke(new Action(delegate { focus.Focus(); }),System.Windows.Threading.DispatcherPriority.Input);
    }

    List<PlayerProfile> DemoProfiles() {
        long day = 86400, now = new DateTimeOffset(Demo.Clock).ToUnixTimeSeconds();
        return new List<PlayerProfile> {
            new PlayerProfile { id = "4c1d9e07a2b3", name = "Second run", kind = PlayerProfiles.Player, created = now - 9 * day, folder = @"D:\Kelvaroq\profiles\4c1d9e07a2b3" },
            new PlayerProfile { id = "9f30b6c18d45", name = "Harbor at night", kind = PlayerProfiles.Start, point = "team-harbor-night", created = now - 2 * day,
                folder = @"D:\Kelvaroq\profiles\9f30b6c18d45" } };
    }
    void ProfilesShot(string shot) {
        var target = shot.StartsWith("details-start",StringComparison.Ordinal) ? startPointsCard : profilesCard;
        if (target == null) return;
        if (profilesList != null && profilesList.Items.Count > 1) ((ListBoxItem)profilesList.Items[1]).IsSelected = true;
        if (startPointsList != null && startPointsList.Items.Count > 1) ((ListBoxItem)startPointsList.Items[1]).IsSelected = true;
        root.Measure(view); root.Arrange(new Rect(view)); root.UpdateLayout();
        ScrollViewer scroller = null;
        for (DependencyObject up = target; up != null && scroller == null; up = VisualTreeHelper.GetParent(up)) scroller = up as ScrollViewer;
        var content = scroller == null ? null : scroller.Content as Visual;
        if (content != null && target.IsDescendantOf(content)) {
            scroller.ScrollToVerticalOffset(Math.Max(0,target.TransformToAncestor(content).Transform(new Point(0,0)).Y - 22));
            root.UpdateLayout();
        }
        if (shot == "details-profile-new") NewProfile("Co-op weekend");
        if (shot == "details-profile-switch") Ask(T("profileUseAsk","Second run"),T("profileUseBody",T("profileMain")),T("profileUseDo"),delegate {});
        if (shot == "details-start-open") Ask(T("startOpenAsk","Harbor at night"),T("startOpenBody"),T("startOpenDo"),delegate {});
        if (shot == "details-start-save") NewStartPoint("Lighthouse climb");
    }
}
}
