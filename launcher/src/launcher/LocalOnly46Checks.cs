// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text.RegularExpressions;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Documents;

namespace Kelvaroq {
internal sealed partial class Shell {
    static void NeedLocal(bool ok,string what) { if (!ok) throw new InvalidOperationException("localOnly46: " + what); }

    static readonly Regex GoneKeys = new Regex(@"\A(activ(ation|ate)|pcLimit|pcConfirm|pcRemov|ticket|enrol|kvsig|sent[A-Z]|send[A-Z]|" +
        @"autoSend|benchSend|consent|selfData|myData|privacy|handle|pseudo|tester|pipelinesShare|tourShare|tour_share|legalNotice|cookies|" +
        @"docsHome|updateNotice|checkUpdates|updateCheck)",RegexOptions.CultureInvariant);

    static readonly Dictionary<string,Regex> GoneWords = new Dictionary<string,Regex> {
        {"en", LocalWords(@"privacy|consent|your data|activation code|activate this pc|nickname|\bhandle\b|\btesters?\b|data sent|legal notice|cookies|" +
            @"\bsend (it|them|a report|the error report|now)\b|\bsends the team\b|install identifier|sent identifier|from the server|, sealed,")},
        {"fr", LocalWords(@"confidentialit|consentement|vos donn[ée]es|code d.activation|activer ce pc|\bpseudo|\btesteurs?\b|donn[ée]es envoy[ée]es|mentions l[ée]gales|cookies|" +
            @"envoyez|envoie à l.équipe|identifiant d.installation|identifiant envoyé|du serveur|envoyer maintenant|scellé")},
        {"de", LocalWords(@"datenschutz|einwilligung|zustimmung|deine daten|ihre daten|aktivierungscode|spitzname|\bpseudonym|\btester\b|gesendete daten|impressum|cookies|" +
            @"senden sie|sendet dem team|installationskennung|gesendete kennung|vom server|jetzt senden|versiegelt")},
        {"es", LocalWords(@"privacidad|consentimiento|tus datos|sus datos|c[óo]digo de activaci[óo]n|\bapodo|\btesters?\b|probadores|datos enviados|aviso legal|cookies|" +
            @"envía (un|el|al)|envíalo|identificador de instalación|identificador enviado|del servidor|enviar ahora|sellad")},
        {"it", LocalWords(@"privacy|riservatezza|consenso|i tuoi dati|codice di attivazione|soprannome|\bnickname|\btester\b|dati inviati|note legali|cookie|" +
            @"invia (un|il|al)|invialo|identificativo di installazione|identificativo inviato|dal server|invia ora|sigillat")},
        {"pt-BR", LocalWords(@"privacidade|consentimento|seus dados|c[óo]digo de ativa[çc][ãa]o|apelido|testadores?|dados enviados|aviso legal|cookies|" +
            @"envie|envia à equipe|identificador da instalação|identificador enviado|do servidor|enviar agora|selad")},
        {"ru", LocalWords(@"конфиденциальн|согласи[ея]|ваши данные|код активации|псевдоним|тестировщик|отправленные данные|правов[ао]я информац|cookie|" +
            @"отправьте|отправляет команде|идентификатор\w* установки|идентификатор отправки|сервер не ответил|отправить сейчас|запечат|отправятся")},
        {"pl", LocalWords(@"prywatno[śs]|zgod[aęy]|twoje dane|kod aktywacyjn|pseudonim|\btester|testerzy|wysy[łl]ane dane|nota prawna|cookies|" +
            @"wyślij|wysyła zespołowi|zaszyfrowan|identyfikator\w* instalacji|wysłanego raportu|serwer nie odpowiedział|zapiecz")},
        {"zh-CN", LocalWords(@"隐私|同意书|同意共享|同意发送|你的数据|您的数据|激活码|昵称|测试者|测试人员|发送的数据|法律声明|cookie|" +
            @"发送报告|发送弹出|向团队发送|安装标识符|发送崩溃报告|服务器.*未响应|立即发送|加密发送|加密后发送")} };
    static Regex LocalWords(string words) { return new Regex(words,RegexOptions.IgnoreCase | RegexOptions.CultureInvariant); }

    static List<string> ScreenTexts(DependencyObject top) {
        var found = new List<string>();
        foreach (var t in Below<TextBlock>(top)) { found.Add(t.Text ?? ""); foreach (var run in t.Inlines.OfType<Run>()) found.Add(run.Text ?? ""); }
        foreach (var box in Below<TextBox>(top)) found.Add(box.Text ?? "");
        foreach (var e in Below<FrameworkElement>(top).Concat(Logical(top).OfType<FrameworkElement>())) {
            found.Add(NameOf(e));
            var tip = e.ToolTip as string; if (tip != null) found.Add(tip);
        }
        found.AddRange(LogicalTexts(top));
        return found.Where(s => !String.IsNullOrWhiteSpace(s)).Distinct().ToList();
    }
    static void NoWords(string lang,string where,IEnumerable<string> texts) {
        var bad = texts.Where(t => GoneWords[lang].IsMatch(t)).Distinct().Take(6).ToList();
        NeedLocal(bad.Count == 0,lang + " " + where + ": « " + String.Join(" » | « ",bad) + " »");
    }
    static void LocalClick(Button b) { b.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent)); }

    internal static void LocalOnly46Checks(string root) {
        UiContext();
        Motion.Still = true;
        string home = Directory.CreateDirectory(Path.Combine(root,"localonly")).FullName;
        var oldOpen = OpenProbe;
        int keys = 0, screens = 0, steps = 0;
        var guides = new HashSet<string>(StringComparer.Ordinal);
        var sizes = new Size(1440,900);
        try {
            foreach (string lang in Locale.Codes) {
                var locale = new Locale(lang);
                var agents = new HashSet<string>(locale.Strings.Where(pair => pair.Key.StartsWith("agent",StringComparison.Ordinal)).Select(pair => pair.Value));
                var gone = locale.Strings.Keys.Where(k => GoneKeys.IsMatch(k)).Take(8).ToList();
                NeedLocal(gone.Count == 0,lang + ": keys of what left: " + String.Join(", ",gone));
                NoWords(lang,"locale",locale.Strings.Where(pair => !pair.Key.StartsWith("agent",StringComparison.Ordinal)).Select(pair => pair.Value));
                keys += locale.Strings.Count;

                var p = new Preferences { onboarded = true, language = lang };
                var shell = new Shell(home,p,true);
                Demo.Fill(p);
                shell.view = sizes; shell.Draw();
                Action lay = delegate { for (int pass = 0; pass < 2; pass++) { shell.root.Measure(shell.view); shell.root.Arrange(new Rect(shell.view)); shell.root.UpdateLayout(); } };

                var sections = shell.Sections();
                NeedLocal(!sections.Contains("privacy") && sections[0] == "general" && sections[sections.Count - 1] == "about",
                    lang + ": sections " + String.Join(",",sections));
                foreach (string which in sections) {
                    shell.page = "settings"; shell.section = which; shell.current = null;
                    shell.RenderPage(false); lay();
                    NoWords(lang,"Settings › " + which,ScreenTexts(shell.root).Where(t => !agents.Contains(t)));
                    screens++;
                    var opened = new List<string>();
                    OpenProbe = url => opened.Add(url);
                    var buttons = Logical(shell.stage).OfType<Button>().Where(b => b.IsEnabled).ToList();
                    foreach (var b in buttons.Where(b => (b.ToolTip as string ?? "").EndsWith(".md",StringComparison.Ordinal))) LocalClick(b);
                    guides.UnionWith(opened);
                    if (which != "about") continue;
                    opened.Clear();
                    foreach (var b in buttons.Where(b => NameOf(b) != shell.T("tourReplay") && !LogicalTexts(b).Contains(shell.T("tourReplay")))) LocalClick(b);
                    NeedLocal(opened.Count == 2 && opened.Contains(Brand.Site) && opened.Contains(Brand.Fluxer),
                        lang + ": About opens " + String.Join(", ",opened) + " (kelvaroq.eu and Fluxer only)");
                    NeedLocal(!Logical(shell.stage).OfType<Hyperlink>().Any(),lang + ": a hyperlink in About (the credits are plain text)");
                }
                foreach (string kind in new[]{ "full","empty","mini" }) {
                    var q = new Preferences { onboarded = true, language = lang };
                    var tour = new Shell(home,q,true);
                    Demo.Fill(q);
                    if (kind == "empty") q.library.Clear();
                    tour.view = sizes; tour.Draw();
                    if (kind == "mini") { tour.current = q.library[0]; tour.page = "details"; tour.detailsTab = "overview"; tour.RenderPage(false); }
                    tour.StartTour(0,kind == "mini");
                    NeedLocal(tour.tourSteps != null,lang + " " + kind + ": no tour");
                    for (int i = 0; i < tour.tourSteps.Count; i++) {
                        if (i > 0) tour.TourMove(1);
                        var step = tour.tourSteps[tour.tourAt];
                        NeedLocal(step.Key.IndexOf("share",StringComparison.OrdinalIgnoreCase) < 0,lang + " " + kind + ": a step on sharing (" + step.Key + ")");
                        NoWords(lang,"tour " + kind + " " + step.Key,new[]{ step.Title(),step.Body() });
                        steps++;
                    }
                }
                foreach (bool crashed in new[]{ false,true }) {
                    var r = new Preferences { onboarded = true, language = lang };
                    var report = new Shell(home,r,true);
                    Demo.Fill(r);
                    report.current = r.library[0]; report.view = sizes; report.Draw();
                    if (crashed) report.ShowReport(new Crash { Game = r.library[0], Code = 1, EngineCode = 4, Cause = "device-removed",
                        Summary = "device removed", Engine = "kelvaroq 0.1.0", ReportPath = @"%APPDATA%\Kelvaroq\crash.txt",
                        Duration = TimeSpan.FromMinutes(1), Detail = Demo.LogTail.Last() });
                    else report.ShowReport(null,true);
                    Pump(() => false,300);
                    var shade = report.overlay.Children.OfType<Grid>().LastOrDefault();
                    NeedLocal(shade != null,lang + ": the report not shown");
                    report.root.Measure(report.view); report.root.Arrange(new Rect(report.view)); report.root.UpdateLayout();
                    var said = ScreenTexts(shade);
                    NoWords(lang,crashed ? "a stop's report" : "Report an issue",said);
                    NeedLocal(said.Contains(report.T("saveReport")) && said.Contains(report.T("close")),lang + ": the report's Save and Close");
                    screens++;
                }
                var player = ShellIn(home,new Preferences { onboarded = true, language = lang });
                player.view = sizes; player.Draw();
                player.root.Measure(player.view); player.root.Arrange(new Rect(player.view)); player.root.UpdateLayout();
                NoWords(lang,"the window",ScreenTexts(player.root));
                NeedLocal(player.statusLines != null && player.statusLines.Children.Count > 0 && !Logical(player.statusLines).OfType<Border>().Any(b => b.Child is TextBlock
                    && ((TextBlock)b.Child).Text != null && ((TextBlock)b.Child).Text.Length > 0),lang + ": a badge on the version line");
                player.Close();
                screens++;
            }
            var wrong = guides.Where(u => !GuidesChecks.LocalFile(u) ||
                Regex.IsMatch(u,@"privacy|confidentialit|donnees|data|activation|code|/pc|inscription|enrol|update|mise-a-jour",RegexOptions.IgnoreCase)).ToList();
            NeedLocal(wrong.Count == 0,"guides to pages of what left: " + String.Join(", ",wrong));
        } finally { OpenProbe = oldOpen; }
        Console.WriteLine("localOnly46: 9 languages: no consent, privacy, code, handle, tester's nor send's word in " + keys + " texts, " + screens +
            " screens (Settings, the report, the window) and " + steps + " tour steps; About's two links kelvaroq.eu and Fluxer, no other; " +
            guides.Count + " guides, each a file of the package; the report saved on this PC, nothing to send");
    }
}
}
