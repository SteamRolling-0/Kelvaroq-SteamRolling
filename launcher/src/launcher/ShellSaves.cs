// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using Microsoft.Win32;
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Threading;

namespace Kelvaroq {
internal sealed partial class Shell {
    readonly bool saveListTheme = Product.Enabled("KELVAROQ_SAVE_LIST_THEME");
    ListBox saveFilesList, historyList;
    TextBlock saveFilesEmpty, historyEmpty;
    Button saveDelete;
    readonly List<Button> historyButtons = new List<Button>();
    FrameworkElement saveFilesCard;
    FileSystemWatcher savesWatch, historyWatch;
    DispatcherTimer savesCalm;
    DateTime savesStirred;
    bool savesDirty, historyDirty;
    const int CalmMs = 600, FirstMs = 3000;
    internal static readonly string[] SavesShots = {"details-saves","details-saves-delete","details-saves-replace","details-saves-refused",
        "details-profiles","details-profile-new","details-profile-switch","details-start-points","details-start-open","details-start-save"};

    bool SavesHeld() { return !demo && (playing || warmGame != null || EngineRuns()); }
    static bool EngineRuns() { return EngineRunningProbe != null ? EngineRunningProbe() : Product.Engines() != EngineState.None; }

    ListBox SaveList(string title,SelectionMode mode) {
        var list = new ListBox { MaxHeight = 214, Background = Brushes.Transparent, BorderThickness = new Thickness(0),
            Margin = new Thickness(-6,4,-6,0), Foreground = P("Ink"), SelectionMode = mode };
        ScrollViewer.SetHorizontalScrollBarVisibility(list,ScrollBarVisibility.Disabled);
        AutomationProperties.SetName(list,title);
        ApplySaveListTemplate(list,SystemParameters.HighContrast);
        return list;
    }

    void ApplySaveListTemplate(ListBox list,bool highContrast) {
        if (!saveListTheme || list == null) return;
        if (highContrast) list.ClearValue(Control.TemplateProperty);
        else list.Template = (ControlTemplate)Resources["SaveListTemplate"];
    }

    void SaveFilesCard(Panel column) {
        var refresh = Btn("",delegate { RefreshSaves(true,true); },"IconStyle",Icons.Of("refresh-cw"));
        refresh.ToolTip = T("saveRefresh"); AutomationProperties.SetName(refresh,T("saveRefresh"));
        var card = Card(column,T("saveFiles"),null,refresh);
        saveFilesCard = column.Children[column.Children.Count - 1] as FrameworkElement;
        saveFilesList = SaveList(T("saveFiles"),SelectionMode.Extended);
        saveFilesList.KeyDown += (s,e) => { if (e.Key == Key.Delete) { e.Handled = true; Guard(DeleteSaves); } };
        saveFilesEmpty = Text(T("saveFilesEmpty"),13.5,P("Muted")); saveFilesEmpty.Margin = new Thickness(0,6,0,6);
        card.Children.Add(saveFilesList); card.Children.Add(saveFilesEmpty);
        var actions = Actions(card,12);
        saveDelete = Add(actions,Btn(T("saveDelete"),DeleteSaves,"DangerStyle",Icons.Of("trash")));
        var import = Add(actions,Btn(T("import"),delegate { ImportSaves(false); },"Button",Icons.Of("import")));
        var folder = Add(actions,Btn(T("saveImportFolder"),delegate { ImportSaves(true); },"Button",Icons.Of("folder-input")));
        WhilePlaying(import); WhilePlaying(folder);
        saveFilesList.SelectionChanged += delegate { SaveDeleteState(); };
        FillSaveFiles();
        WatchSaves();
    }
    void SaveDeleteState() {
        if (saveDelete == null || saveFilesList == null) return;
        saveDelete.IsEnabled = !playing && saveFilesList.SelectedItems.Count > 0;
        if (playing) WhilePlaying(saveDelete);
    }
    void FillSaveFiles() {
        if (saveFilesList == null) return;
        var kept = new HashSet<string>(saveFilesList.SelectedItems.Cast<ListBoxItem>().Select(i => SlotKey((SaveSlot)i.Tag)),Files.Names);
        List<SaveSlot> slots;
        try { slots = demo ? SaveSamples() : SaveFiles.List(prefs.ActiveData); }
        catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException || e is Problem)) throw; slots = new List<SaveSlot>(); }
        saveFilesList.Items.Clear();
        foreach (var slot in slots) {
            var line = new DockPanel();
            string size = Size(slot.Size);
            var right = Text(size,12.5,P("Muted")); DockPanel.SetDock(right,Dock.Right); line.Children.Add(right);
            var text = new StackPanel();
            text.Children.Add(Line(slot.Label,13.5,P("Ink"),600));
            string detail = slot.Time.ToLocalTime().ToString("g",locale.Culture);
            if (slot.Label != slot.Name) detail = slot.Name + "  ·  " + detail;
            if (slot.Damaged) detail = T("saveDamaged") + "  ·  " + detail;
            text.Children.Add(Line(detail,12.5,slot.Damaged ? P("Danger") : P("Muted")));
            line.Children.Add(text);
            var item = new ListBoxItem { Content = line, Tag = slot };
            AutomationProperties.SetName(item,slot.Label + ", " + detail + ", " + size);
            saveFilesList.Items.Add(item);
            if (kept.Contains(SlotKey(slot))) item.IsSelected = true;
        }
        saveFilesList.Visibility = slots.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
        saveFilesEmpty.Visibility = slots.Count > 0 ? Visibility.Collapsed : Visibility.Visible;
        SaveDeleteState();
    }
    static string SlotKey(SaveSlot slot) { return slot.Folder ?? slot.Name; }
    List<SaveSlot> SaveSamples() {
        var now = Demo.Clock;
        Func<string,string,long,double,SaveSlot> slot = (name,caption,size,hours) =>
            new SaveSlot { Name = name, Display = name, Caption = caption, Size = size, Time = now.AddHours(-hours) };
        return new List<SaveSlot> { slot("SLOT0002","Harbor lights",309168,0.2), slot("Player","Player",2012,0.2),
            slot("SLOT0001","Night ferry",296240,5), slot("SLOT0000","Coastal road",276272,26), slot("SettingsProfileSettings","Profile Settings",7344,50) };
    }

    void DeleteSaves() {
        if (demo || saveFilesList == null) return;
        var slots = saveFilesList.SelectedItems.Cast<ListBoxItem>().Select(i => (SaveSlot)i.Tag).ToList();
        if (slots.Count == 0) return;
        if (SavesHeld()) throw new Problem("savesHeld");
        string title = slots.Count == 1 ? T("saveDeleteOne",slots[0].Label) : T("saveDeleteMany",slots.Count);
        string done = slots.Count == 1 ? T("saveDeletedOne",slots[0].Label) : T("saveDeletedMany",slots.Count);
        string data = prefs.ActiveData;
        Ask(title,T("saveDeleteBody"),T("saveDelete").TrimEnd('…'),delegate {
            if (SavesHeld()) throw new Problem("savesHeld");
            Work(() => Task.Run(() => SaveFiles.Delete(slots,data,history,BuildId,prefs,EngineRuns)),T("busy"),null,null,done);
        },true);
    }

    void ImportSaves(bool folder) {
        if (demo) return;
        if (SavesHeld()) throw new Problem("savesHeld");
        string[] picked;
        if (folder) {
            string chosen = FolderPicker.Show(this,T("saveImportFolder").TrimEnd('…'),null);
            if (chosen == null) return;
            picked = new[]{chosen};
        } else {
            var open = new OpenFileDialog { Filter = T("saveFilesFilter") + "|*.*|" + T("zipFilter") + " (*.zip)|*.zip", CheckFileExists = true,
                Multiselect = true, Title = T("import").TrimEnd('…') };
            if (open.ShowDialog(this) != true) return;
            picked = open.FileNames;
        }
        string active = Files.Full(prefs.ActiveData);
        foreach (var path in picked) {
            string full = Files.Full(path);
            if (Files.Within(full,active) || folder && Files.Within(active,full)) throw new Problem("saveSameFolder");
        }
        if (!folder && picked.Length == 1 && SaveFiles.IsSnapshot(picked[0])) {
            string file = picked[0];
            Ask(T("import").TrimEnd('…'),T("confirmRestore"),T("import").TrimEnd('…'),delegate {
                if (SavesHeld()) throw new Problem("savesHeld");
                Work(() => Task.Run(() => Archives.Restore(file,prefs,history,BuildId)),T("busy"));
            },true);
            return;
        }
        string data = prefs.ActiveData;
        SavesStep(() => SaveFiles.Plan(picked,folder,data),plan => ConfirmImport((SaveImport)plan));
    }
    void ConfirmImport(SaveImport plan) {
        if (plan.Count == 0) { plan.Discard(); Toast(T("saveImportedSame"),null,"info"); return; }
        int n = plan.Slots.Count;
        string done = n == 1 ? T("saveImportedOne",plan.Slots[0].Key.Label) : n > 1 ? T("saveImportedMany",n) : T("saveImportedData");
        string data = prefs.ActiveData;
        Action go = delegate {
            if (SavesHeld()) { plan.Discard(); throw new Problem("savesHeld"); }
            Work(() => Task.Run(() => SaveFiles.Apply(plan,data,history,BuildId,prefs,EngineRuns)),T("busy"),plan.Discard,null,done);
        };
        if (plan.Replaced.Count == 0) { go(); return; }
        string title = plan.Replaced.Count == 1 ? T("saveReplaceOne",plan.Replaced[0]) : T("saveReplaceMany",plan.Replaced.Count);
        Ask(title,T("saveReplaceBody"),T("saveReplace"),go,true,plan.Discard);
    }
    async void SavesStep(Func<object> step,Action<object> then) {
        if (working) return;
        working = true; SetBusy(true,T("busy"));
        object result = null; Exception failure = null;
        try { result = await Task.Run(step); }
        catch (Exception ex) { failure = ex; }
        finally { working = false; SetBusy(false,null); }
        if (failure is OutOfMemoryException) throw failure;
        if (failure != null) { Toast(T("saveRefused"),locale.Error(failure),"error"); return; }
        Guard(delegate { then(result); });
    }

    void Saves(Panel column) {
        var card = Card(column,T("saves"),Product.Enabled("KELVAROQ_SAVE_SNAPSHOTS") ? T("historyHint") : null);
        historyList = SaveList(T("saves"),SelectionMode.Single);
        historyEmpty = Text(T("empty"),13.5,P("Muted")); historyEmpty.Margin = new Thickness(0,6,0,6);
        card.Children.Add(historyList); card.Children.Add(historyEmpty);
        var actions = Actions(card,12);
        historyButtons.Clear();
        foreach (string key in new[]{"restore","export","verify"}) {
            string k = key;
            historyButtons.Add(Add(actions,Btn(T(k),delegate { if (!demo) SaveAction(k,(ListBoxItem)historyList.SelectedItem); })));
        }
        var create = new DockPanel { Margin = new Thickness(0,6,0,8) };
        var button = Btn(T("snapshot"),null,"Button","");
        DockPanel.SetDock(button,Dock.Right); button.Margin = new Thickness(10,0,0,0); create.Children.Add(button);
        var label = new TextBox { Style = S("FieldStyle"), Tag = T("label"), MaxLength = 120 };
        AutomationProperties.SetName(label,T("label")); create.Children.Add(label);
        button.Click += delegate { Guard(delegate {
            if (demo) return; string value = label.Text.Trim();
            Work(() => Task.Run(delegate { Archives.Write(prefs.ActiveData,history,BuildId,"manual",value); Archives.Prune(history,prefs); }),T("busy"));
        }); };
        card.Children.Add(create);
        FillHistory();
    }
    static readonly string[] SnapshotReasons = {"beforeLaunch","afterExit","beforeRestore","beforeDelete","beforeImport","badArchive","beforeSwitch","beforeStart"};
    void FillHistory() {
        if (historyList == null) return;
        var selected = historyList.SelectedItem as ListBoxItem;
        string kept = selected == null ? null : ((Snapshot)selected.Tag).Path;
        List<Snapshot> entries;
        try { entries = demo ? Samples() : Archives.History(history); }
        catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException)) throw; entries = new List<Snapshot>(); }
        historyList.Items.Clear();
        foreach (var snap in entries) {
            var line = new DockPanel();
            var size = Text(Size(snap.Info.files.Sum(f => f.size)),12.5,P("Muted")); DockPanel.SetDock(size,Dock.Right); line.Children.Add(size);
            var text = new StackPanel();
            text.Children.Add(Line(snap.Time.ToLocalTime().ToString("g",locale.Culture),13.5,P("Ink"),600));
            string reason = snap.Info.reason;
            text.Children.Add(Line((String.IsNullOrEmpty(snap.Info.label) ? T(SnapshotReasons.Contains(reason) ? reason : "manual") : snap.Info.label) +
                "  ·  v" + snap.Info.launcher_version + "  ·  " + BuildText(snap.Info.engine_build),12.5,P("Muted")));
            line.Children.Add(text);
            var item = new ListBoxItem { Content = line, Tag = snap };
            historyList.Items.Add(item);
            if (kept != null && kept == snap.Path) item.IsSelected = true;
        }
        if (historyList.SelectedItem == null && entries.Count > 0) historyList.SelectedIndex = 0;
        historyList.Visibility = entries.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
        historyEmpty.Visibility = entries.Count > 0 ? Visibility.Collapsed : Visibility.Visible;
        foreach (var b in historyButtons) { b.IsEnabled = entries.Count > 0; b.ToolTip = null; }
        if (historyButtons.Count > 0) WhilePlaying(historyButtons[0]);
    }
    void SaveAction(string key,ListBoxItem item) {
        if (item == null) return;
        string file = ((Snapshot)item.Tag).Path;
        string filter = T("zipFilter") + " (*.zip)|*.zip";
        if (key == "export") {
            var save = new SaveFileDialog { Filter = filter, DefaultExt = ".zip", Title = T("export"), FileName = "Kelvaroq-" + DateTime.Today.ToString("yyyyMMdd") };
            if (save.ShowDialog(this) != true) return;
            foreach (var path in new[]{prefs.data,prefs.cache,home}) Files.Separate(save.FileName,path);
            Work(() => Task.Run(() => Archives.Export(file,save.FileName)),T("busy"));
        } else if (key == "verify") {
            Work(() => Task.Run(() => Archives.Inspect(file,null)),T("busy"),null,null,T("verified"));
        } else {
            if (SavesHeld()) throw new Problem("savesHeld");
            Ask(T(key).TrimEnd('…'),T("confirmRestore"),T(key).TrimEnd('…'),delegate {
                if (SavesHeld()) throw new Problem("savesHeld");
                Work(() => Task.Run(() => Archives.Restore(file,prefs,history,BuildId)),T("busy"));
            },true);
        }
    }
    List<Snapshot> Samples() {
        return Enumerable.Range(0,4).Select(n => new Snapshot { Info = new Manifest { created_at = new DateTime(2026,11,26,16 - n * 5,30,0,DateTimeKind.Utc).ToString("o"),
            reason = n == 2 ? "manual" : n % 2 == 1 ? "beforeLaunch" : "afterExit", label = n == 2 ? T("sampleLabel") : null,
            launcher_version = Product.Version, engine_build = "2c83edaa3c7d",
            files = new List<SavedFile> { new SavedFile { size = 87040 - n * 1024 } } } }).ToList();
    }

    void WatchSaves() {
        if (demo) return;
        if (savesCalm == null) {
            savesCalm = new DispatcherTimer(DispatcherPriority.Background,Dispatcher) { Interval = TimeSpan.FromMilliseconds(CalmMs) };
            savesCalm.Tick += delegate {
                savesCalm.Stop();
                if (working) { savesCalm.Start(); return; }
                Guard(delegate { RefreshSaves(savesDirty,historyDirty); });
            };
            Closed += delegate { savesCalm.Stop(); Unwatch(ref savesWatch); Unwatch(ref historyWatch); };
        }
        savesWatch = Watch(savesWatch,prefs.ActiveData,true);
        historyWatch = Watch(historyWatch,history,false);
    }
    static void Unwatch(ref FileSystemWatcher watch) { if (watch != null) { watch.Dispose(); watch = null; } }
    FileSystemWatcher Watch(FileSystemWatcher old,string folder,bool saves) {
        if (old != null && Files.Names.Equals(old.Path,folder) && old.EnableRaisingEvents) return old;
        Unwatch(ref old);
        try {
            if (!Directory.Exists(folder)) return null;
            var watch = new FileSystemWatcher(folder) { IncludeSubdirectories = saves, InternalBufferSize = 65536,
                NotifyFilter = NotifyFilters.FileName | NotifyFilters.DirectoryName | NotifyFilters.LastWrite | NotifyFilters.Size };
            if (!saves) watch.Filter = "*.zip";
            FileSystemEventHandler changed = (s,e) => Stirred(saves,e.FullPath);
            watch.Created += changed; watch.Deleted += changed; watch.Changed += changed;
            watch.Renamed += (s,e) => Stirred(saves,e.FullPath);
            watch.Error += (s,e) => Stirred(saves,null);
            watch.EnableRaisingEvents = true;
            return watch;
        } catch (Exception e) {
            if (e is ArgumentException || e is IOException || e is UnauthorizedAccessException || e is PlatformNotSupportedException) return null;
            throw;
        }
    }
    void Stirred(bool saves,string path) {
        if (saves && path != null && path.IndexOf(@"\saves",StringComparison.OrdinalIgnoreCase) < 0) return;
        Dispatcher.BeginInvoke(new Action(delegate {
            if (savesCalm == null) return;
            if (saves) savesDirty = true; else historyDirty = true;
            if (RestingInGame) return;
            var now = DateTime.UtcNow;
            if (!savesCalm.IsEnabled) { savesStirred = now; savesCalm.Start(); }
            else if ((now - savesStirred).TotalMilliseconds < FirstMs) { savesCalm.Stop(); savesCalm.Start(); }
        }));
    }
    void RefreshSaves(bool files,bool snapshots) {
        if (files) { savesDirty = false; if (saveFilesList != null && saveFilesList.IsLoaded) FillSaveFiles(); }
        if (snapshots) { historyDirty = false; if (historyList != null && historyList.IsLoaded) FillHistory(); }
        WatchSaves();
    }

    void SavesShot(string shot) {
        if (!SavesShots.Contains(shot) || saveFilesCard == null) return;
        if (shot.StartsWith("details-profile",StringComparison.Ordinal) || shot.StartsWith("details-start",StringComparison.Ordinal)) { ProfilesShot(shot); return; }
        if (saveFilesList != null && saveFilesList.Items.Count > 2) ((ListBoxItem)saveFilesList.Items[2]).IsSelected = true;
        root.Measure(view); root.Arrange(new Rect(view)); root.UpdateLayout();
        ScrollViewer scroller = null;
        for (DependencyObject up = saveFilesCard; up != null && scroller == null; up = VisualTreeHelper.GetParent(up)) scroller = up as ScrollViewer;
        var content = scroller == null ? null : scroller.Content as Visual;
        if (content != null && saveFilesCard.IsDescendantOf(content)) {
            scroller.ScrollToVerticalOffset(Math.Max(0,saveFilesCard.TransformToAncestor(content).Transform(new Point(0,0)).Y - 22));
            root.UpdateLayout();
        }
        if (shot == "details-saves-delete") Ask(T("saveDeleteOne","Night ferry"),T("saveDeleteBody"),T("saveDelete").TrimEnd('…'),delegate {},true);
        if (shot == "details-saves-replace") Ask(T("saveReplaceMany",2),T("saveReplaceBody"),T("saveReplace"),delegate {},true);
        if (shot == "details-saves-refused") Toast(T("saveRefused"),locale.Error(new Problem("saveSignature","SLOT0003")),"error");
    }
}
}
