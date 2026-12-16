// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Net;
using System.Reflection;
using System.Reflection.Emit;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;

namespace Kelvaroq {
internal sealed class NetworkWatch46 : IDisposable {
    readonly Thread poller;
    volatile bool stop;
    readonly List<string> seen = new List<string>();
    internal List<string> Seen { get { lock (seen) return seen.ToList(); } }

    static int created;
    static readonly List<string> createdFor = new List<string>();
    static bool registered;
    internal static int Created { get { return Interlocked.CompareExchange(ref created,0,0); } }
    internal static List<string> CreatedFor { get { lock (createdFor) return createdFor.ToList(); } }

    sealed class Recorder : IWebRequestCreate {
        public WebRequest Create(Uri uri) {
            Interlocked.Increment(ref created);
            lock (createdFor) createdFor.Add(uri == null ? "?" : uri.AbsoluteUri);
            throw new WebException("noNetwork46: a request was created",WebExceptionStatus.RequestCanceled);
        }
    }

    internal NetworkWatch46() {
        if (!registered) {
            var recorder = new Recorder();
            if (!WebRequest.RegisterPrefix("http://",recorder) || !WebRequest.RegisterPrefix("https://",recorder))
                throw new InvalidOperationException("noNetwork46: the request recorder could not be registered");
            registered = true;
        }
        poller = new Thread(Poll) { IsBackground = true, Name = "noNetwork46 TCP table" };
        poller.Start();
    }

    [DllImport("iphlpapi.dll",SetLastError = true)]
    static extern uint GetExtendedTcpTable(IntPtr table,ref int size,bool order,int family,int tableClass,uint reserved);
    const int AfInet = 2, AfInet6 = 23, OwnerPidAll = 5;
    static int PortOf(uint raw) { return (int)(((raw & 0xFF) << 8) | ((raw >> 8) & 0xFF)); }
    void Poll() {
        int pid = System.Diagnostics.Process.GetCurrentProcess().Id;
        while (!stop) {
            foreach (int family in new[]{ AfInet, AfInet6 }) {
                int size = 0;
                GetExtendedTcpTable(IntPtr.Zero,ref size,false,family,OwnerPidAll,0);
                if (size <= 0) continue;
                IntPtr table = Marshal.AllocHGlobal(size);
                try {
                    if (GetExtendedTcpTable(table,ref size,false,family,OwnerPidAll,0) != 0) continue;
                    int rows = Marshal.ReadInt32(table);
                    int rowSize = family == AfInet ? 24 : 56;
                    for (int i = 0; i < rows; i++) {
                        IntPtr row = IntPtr.Add(table,4 + i * rowSize);
                        uint state, owner, localPort, remotePort;
                        if (family == AfInet) {
                            state = (uint)Marshal.ReadInt32(row,0); localPort = (uint)Marshal.ReadInt32(row,8);
                            remotePort = (uint)Marshal.ReadInt32(row,16); owner = (uint)Marshal.ReadInt32(row,20);
                        } else {
                            localPort = (uint)Marshal.ReadInt32(row,20); remotePort = (uint)Marshal.ReadInt32(row,44);
                            state = (uint)Marshal.ReadInt32(row,48); owner = (uint)Marshal.ReadInt32(row,52);
                        }
                        if (owner != pid) continue;
                        string what = (family == AfInet ? "tcp4" : "tcp6") + " state " + state + " local :" + PortOf(localPort) + " remote :" + PortOf(remotePort);
                        lock (seen) if (!seen.Contains(what)) seen.Add(what);
                    }
                } finally { Marshal.FreeHGlobal(table); }
            }
            Thread.Sleep(25);
        }
    }
    public void Dispose() { stop = true; }
}

internal sealed partial class Shell {
    static void NeedNet(bool ok,string what) { if (!ok) throw new InvalidOperationException("noNetwork46: " + what); }

    internal static void NoNetwork46Checks(string root) {
        UiContext();
        Motion.Still = true;
        string home = Directory.CreateDirectory(Path.Combine(root,"nonetwork","Roaming","Kelvaroq")).FullName;
        string updates = Directory.CreateDirectory(Path.Combine(root,"nonetwork","updates")).FullName;
        string[] variables = { "KELVAROQ_UPDATE_URL","KELVAROQ_UPDATE_STREAM","KELVAROQ_IMMEDIATE_UPDATE","KELVAROQ_TEST_UPDATE_SECONDS",
            "KELVAROQ_AUTO_SEND","KELVAROQ_OPTIONAL_START_POINTS","KELVAROQ_PERSONAL_NEWS","KELVAROQ_LAUNCHER_UPDATES" };
        var before = variables.ToDictionary(v => v,v => Environment.GetEnvironmentVariable(v));
        string oldRoot = Updater.RootForTests;
        var opened = new List<string>();
        var oldOpen = OpenProbe; var oldCopy = CopyProbe;
        int pages = 0, sections = 0, clicks = 0;
        using (var watch = new NetworkWatch46()) {
            try {
                Environment.SetEnvironmentVariable("KELVAROQ_UPDATE_URL","http://127.0.0.1:9/updates/");
                Environment.SetEnvironmentVariable("KELVAROQ_UPDATE_STREAM","1");
                Environment.SetEnvironmentVariable("KELVAROQ_IMMEDIATE_UPDATE","1");
                Environment.SetEnvironmentVariable("KELVAROQ_TEST_UPDATE_SECONDS","2");
                Environment.SetEnvironmentVariable("KELVAROQ_AUTO_SEND","1");
                Environment.SetEnvironmentVariable("KELVAROQ_OPTIONAL_START_POINTS","1");
                Environment.SetEnvironmentVariable("KELVAROQ_PERSONAL_NEWS","1");
                Environment.SetEnvironmentVariable("KELVAROQ_LAUNCHER_UPDATES",null);
                Updater.RootForTests = updates;
                OpenProbe = url => opened.Add(url);
                CopyProbe = text => {};

                File.WriteAllText(Path.Combine(home,"settings"),"{\"schema_version\":2,\"onboarded\":true,\"language\":\"en\",\"updates\":true," +
                    "\"autoInstallIdle\":true,\"updateNoticesOff\":false,\"channel\":\"preview\",\"handleShare\":true,\"handle\":\"player\",\"agentSends\":true}");
                File.WriteAllText(Path.Combine(home,"latest-release.json"),"{\"attempted\":1,\"succeeded\":true,\"latest\":{\"tag_name\":\"v9.9.9-test.99\",\"body\":\"- newer\"}}");
                var fortyFive = Directory.GetFiles(home).ToDictionary(f => f,f => File.ReadAllBytes(f));

                var store = UpdateStore.Current;
                string staged = Directory.CreateDirectory(Path.Combine(store.Root,"v" + Product.Version,"staged")).FullName;
                var record = new UpdateRecord { tag = "v" + Product.Version, from = "0.3.1-test.45", install = store.Install, staged = staged,
                    backup = Path.Combine(store.Install,".kelvaroq-backup-0.3.1-test.45"), state = "applied",
                    helper = System.Diagnostics.Process.GetCurrentProcess().Id };
                store.Publish(record);
                var waiting = store.Load();
                NeedNet(waiting != null && waiting.state == "applied" && !Updater.RecoverIfInterrupted(store,Product.Version) && store.Load().state == "applied",
                    "the 45's update applied, its helper waiting: nothing rolled back at start");

                var p = Preferences.Load(home);
                NeedNet(p.onboarded && p.language == "en","the 45's settings read");
                var shell = ShellIn(home,p);
                shell.RaiseEvent(new RoutedEventArgs(FrameworkElement.LoadedEvent));
                Pump(() => false,1500);
                var confirmed = store.Load();
                NeedNet(confirmed != null && confirmed.state == "confirmed","the 45's update confirmed by this version's start (" +
                    (confirmed == null ? "no journal" : confirmed.state) + ")");
                string title = Directory.CreateDirectory(Path.Combine(root,"nonetwork","title")).FullName;
                File.WriteAllText(Path.Combine(title,"MicrosoftGame.config"),
                    "<Game><ExecutableList><Executable Name='title.exe' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
                File.WriteAllText(Path.Combine(title,"title.exe"),"a stand-in, not a title");
                var g = shell.AddGame(Path.Combine(title,"title.exe"));
                foreach (string page in new[]{ "library","warmup","mods","news","settings","details:overview","details:settings" }) {
                    shell.page = page.Split(':')[0]; shell.current = g;
                    if (page.StartsWith("details:",StringComparison.Ordinal)) shell.detailsTab = page.Substring(8);
                    shell.RenderPage(false); Pump(() => false,200); pages++;
                }
                foreach (string which in shell.Sections()) {
                    shell.page = "settings"; shell.section = which; shell.current = null;
                    shell.RenderPage(false); Pump(() => false,200); sections++;
                    if (which != "updates" && which != "about") continue;
                    foreach (var button in Logical(shell.stage).OfType<Button>().Where(b => b.IsEnabled).ToList()) {
                        button.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent)); Pump(() => false,100); clicks++;
                    }
                    shell.CloseTour(false);
                }
                shell.page = "news"; shell.current = null; shell.RenderPage(false);
                foreach (var button in Logical(shell.stage).OfType<Button>().Where(b => b.IsEnabled).ToList()) {
                    button.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent)); Pump(() => false,100); clicks++;
                }
                shell.CloseTour(false);
                Pump(() => false,20000);
                NeedNet(NetworkWatch46.Created == 0 && watch.Seen.Count == 0,
                    "a connection or a request at start or from a page (" + String.Join(" | ",watch.Seen.Concat(NetworkWatch46.CreatedFor)) + ")");
                NeedNet(opened.Contains(Brand.Site) && opened.Contains(Brand.Fluxer)
                    && opened.All(u => u == Brand.Site || u == Brand.Fluxer || GuidesChecks.LocalFile(u)),
                    "the links opened, kelvaroq.eu's and Fluxer's only: " + String.Join(", ",opened));
                foreach (var pair in fortyFive)
                    NeedNet(Path.GetFileName(pair.Key) == "settings" || File.Exists(pair.Key) && File.ReadAllBytes(pair.Key).SequenceEqual(pair.Value),
                        "a 45's file changed or removed: " + Path.GetFileName(pair.Key));
                shell.Close();
            } finally {
                foreach (var pair in before) Environment.SetEnvironmentVariable(pair.Key,pair.Value);
                Updater.RootForTests = oldRoot; OpenProbe = oldOpen; CopyProbe = oldCopy;
            }
        }
        Console.WriteLine("noNetwork46: a 45's profile started; " + pages + " pages, " + sections + " Settings sections, " + clicks +
            " buttons, 20 s past the 45's first check: 0 connection, 0 request created; the links kelvaroq.eu's and Fluxer's only;"
            + " the 45's update confirmed at start (applied, then confirmed), nothing rolled back");
    }
}

internal static class NoNetworkIL46Checks {
    const string Suite = "noNetworkIL46";
    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException(Suite + ": " + what); }

    static readonly string[] TestTypes = { "NetworkWatch46" };
    static readonly string[] GoneTypes = { "UpdateChannel", "UpdateStream" };
    static readonly string[] BannedDlls = { "ws2_32", "wsock32", "mswsock", "wininet", "winhttp", "urlmon", "dnsapi", "httpapi", "websocket" };
    static readonly string[] BannedStrings = { "System.Net.Http", "System.Net.Sockets", "System.Net.WebClient", "System.Net.WebRequest",
        "System.Net.HttpWebRequest", "System.Net.Dns", "WinHttp.WinHttpRequest", "XMLHTTP", "Invoke-WebRequest", "Invoke-RestMethod",
        "Start-BitsTransfer", "bitsadmin", "curl.exe", "certutil" };

    static readonly OpCode[] One = new OpCode[256], Two = new OpCode[256];
    static readonly bool[] HasOne = new bool[256], HasTwo = new bool[256];
    static NoNetworkIL46Checks() {
        foreach (var f in typeof(OpCodes).GetFields(BindingFlags.Public | BindingFlags.Static)) {
            var op = (OpCode)f.GetValue(null);
            int value = (ushort)op.Value;
            if (op.Size == 1) { One[value & 0xFF] = op; HasOne[value & 0xFF] = true; }
            else if ((value >> 8) == 0xFE) { Two[value & 0xFF] = op; HasTwo[value & 0xFF] = true; }
        }
    }
    static int OperandSize(OperandType type,byte[] il,int at) {
        switch (type) {
            case OperandType.InlineNone: return 0;
            case OperandType.ShortInlineBrTarget: case OperandType.ShortInlineI: case OperandType.ShortInlineVar: return 1;
            case OperandType.InlineVar: return 2;
            case OperandType.InlineI8: case OperandType.InlineR: return 8;
            case OperandType.InlineSwitch: return 4 + 4 * BitConverter.ToInt32(il,at);
            default: return 4;
        }
    }

    static Type Outer(Type t) { while (t.DeclaringType != null) t = t.DeclaringType; return t; }
    static bool IsTest(Type t) {
        var o = Outer(t);
        return o.Name.EndsWith("Checks",StringComparison.Ordinal) || TestTypes.Contains(o.Name);
    }
    static string Name(Type t) { return t == null ? "?" : t.FullName ?? t.Name; }
    static string Name(MemberInfo m) {
        var t = m as Type;
        return t != null ? Name(t) : Name(m.DeclaringType) + "." + m.Name;
    }

    static string Banned(Type t) {
        if (t == null || t.IsGenericParameter) return null;
        if (t.HasElementType) return Banned(t.GetElementType());
        if (t.IsGenericType && !t.IsGenericTypeDefinition) {
            foreach (var a in t.GetGenericArguments()) { string why = Banned(a); if (why != null) return why; }
            return Banned(t.GetGenericTypeDefinition());
        }
        string ns = t.Namespace ?? "";
        foreach (string space in new[]{ "System.Net.Http", "System.Net.Sockets", "System.Net.WebSockets" })
            if (ns == space || ns.StartsWith(space + ".",StringComparison.Ordinal)) return space;
        if (t == typeof(WebRequest) || t.IsSubclassOf(typeof(WebRequest))) return "System.Net.WebRequest";
        if (t == typeof(WebResponse) || t.IsSubclassOf(typeof(WebResponse))) return "System.Net.WebResponse";
        if (t == typeof(WebClient) || t.IsSubclassOf(typeof(WebClient))) return "System.Net.WebClient";
        if (t == typeof(Dns)) return "System.Net.Dns";
        if (t == typeof(HttpListener) || t == typeof(System.Net.NetworkInformation.Ping) || t == typeof(System.Net.Mail.SmtpClient)) return t.FullName;
        if (t.Assembly == typeof(NoNetworkIL46Checks).Assembly)
            for (var at = t; at != null; at = at.DeclaringType) if (GoneTypes.Contains(at.Name)) return "the launcher's " + at.Name;
        return null;
    }
    static string Banned(MemberInfo m) {
        var t = m as Type;
        if (t != null) return Banned(t);
        string why = Banned(m.DeclaringType);
        if (why != null) return why;
        var f = m as FieldInfo;
        if (f != null) return Banned(f.FieldType);
        var method = m as MethodBase;
        if (method == null) return null;
        var info = method as MethodInfo;
        if (info != null) {
            why = Banned(info.ReturnType);
            if (why != null) return why;
            if (info.IsGenericMethod) foreach (var a in info.GetGenericArguments()) { why = Banned(a); if (why != null) return why; }
        }
        foreach (var p in method.GetParameters()) { why = Banned(p.ParameterType); if (why != null) return why; }
        return null;
    }

    internal static void Run() {
        var assembly = typeof(NoNetworkIL46Checks).Assembly;
        Type[] types;
        try { types = assembly.GetTypes(); }
        catch (ReflectionTypeLoadException e) {
            Need(false,"the launcher's types unreadable: " + String.Join(" | ",e.LoaderExceptions.Where(x => x != null).Select(x => x.Message).Distinct().Take(4)));
            return;
        }
        var gone = types.Where(t => GoneTypes.Contains(t.Name)).Select(t => Name(t)).ToList();
        Need(gone.Count == 0,"the launcher's former network types still there: " + String.Join(", ",gone));

        var production = new List<string>();
        var testNetwork = new SortedSet<string>(StringComparer.Ordinal);
        var exempt = new SortedSet<string>(StringComparer.Ordinal);
        int methods = 0, instructions = 0, tokens = 0;
        bool sawWatch = false;
        const BindingFlags all = BindingFlags.DeclaredOnly | BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Instance | BindingFlags.Static;
        Action<Type,string,string> found = (holder,place,what) => {
            if (IsTest(holder)) {
                testNetwork.Add(Name(Outer(holder)));
                if (Outer(holder).Name == "NetworkWatch46" && what.Contains("System.Net.WebRequest")) sawWatch = true;
            } else production.Add(place + " → " + what);
        };
        foreach (var type in types) {
            if (IsTest(type)) exempt.Add(Name(Outer(type)));
            string why = Banned(type.BaseType) ?? type.GetInterfaces().Select(i => Banned(i)).FirstOrDefault(x => x != null);
            if (why != null) found(type,Name(type),"derives from or implements " + why);
            foreach (var f in type.GetFields(all)) { why = Banned(f.FieldType); if (why != null) found(type,Name(f),"a field of " + why); }

            var bodies = type.GetMethods(all).Cast<MethodBase>().Concat(type.GetConstructors(all)).ToList();
            if (type.TypeInitializer != null && !bodies.Contains(type.TypeInitializer)) bodies.Add(type.TypeInitializer);
            foreach (var method in bodies) {
                methods++;
                string where = Name(type) + "." + method.Name;
                why = Banned((MemberInfo)method);
                if (why != null && Banned(type) == null) found(type,where,"its signature: " + why);
                if ((method.Attributes & MethodAttributes.PinvokeImpl) != 0)
                    foreach (DllImportAttribute import in method.GetCustomAttributes(typeof(DllImportAttribute),false)) {
                        string dll = (import.Value ?? "").ToLowerInvariant();
                        if (dll.EndsWith(".dll",StringComparison.Ordinal)) dll = dll.Substring(0,dll.Length - 4);
                        if (BannedDlls.Contains(dll)) found(type,where,"imports " + import.Value);
                    }
                MethodBody body;
                try { body = method.GetMethodBody(); } catch (Exception e) { if (e is OutOfMemoryException) throw; body = null; }
                if (body == null) continue;
                foreach (var local in body.LocalVariables) { why = Banned(local.LocalType); if (why != null) found(type,where,"a local of " + why); }
                foreach (var clause in body.ExceptionHandlingClauses)
                    if (clause.Flags == ExceptionHandlingClauseOptions.Clause) { why = Banned(clause.CatchType); if (why != null) found(type,where,"catches " + why); }
                byte[] il = body.GetILAsByteArray();
                if (il == null) continue;
                Type[] typeArgs = type.IsGenericType ? type.GetGenericArguments() : null;
                Type[] methodArgs = method.IsGenericMethod ? method.GetGenericArguments() : null;
                for (int at = 0; at < il.Length; ) {
                    OpCode op;
                    if (il[at] == 0xFE) {
                        if (at + 1 >= il.Length || !HasTwo[il[at + 1]]) Need(false,where + ": an unknown opcode 0xFE at " + at);
                        op = Two[il[at + 1]]; at += 2;
                    } else {
                        if (!HasOne[il[at]]) Need(false,where + ": an unknown opcode 0x" + il[at].ToString("X2") + " at " + at);
                        op = One[il[at]]; at += 1;
                    }
                    instructions++;
                    int size = OperandSize(op.OperandType,il,at);
                    int token = size == 4 && at + 4 <= il.Length ? BitConverter.ToInt32(il,at) : 0;
                    switch (op.OperandType) {
                        case OperandType.InlineMethod: case OperandType.InlineField: case OperandType.InlineType: case OperandType.InlineTok: {
                            tokens++;
                            MemberInfo member;
                            try { member = method.Module.ResolveMember(token,typeArgs,methodArgs); }
                            catch (Exception e) {
                                if (e is OutOfMemoryException) throw;
                                if (!IsTest(type)) production.Add(where + " → an unresolved token 0x" + token.ToString("X8") + " (" + e.GetType().Name + ": " + e.Message + ")");
                                break;
                            }
                            why = Banned(member);
                            if (why != null) found(type,where,op.Name + " " + Name(member) + " (" + why + ")");
                            break;
                        }
                        case OperandType.InlineString: {
                            string text;
                            try { text = method.Module.ResolveString(token); } catch (ArgumentException) { text = null; }
                            if (text != null) foreach (string word in BannedStrings)
                                if (text.IndexOf(word,StringComparison.OrdinalIgnoreCase) >= 0) found(type,where,"ldstr \"" + text + "\" (" + word + ")");
                            break;
                        }
                    }
                    at += size;
                }
            }
        }
        Need(methods > 1000 && instructions > 100000 && sawWatch,"the scanner read less than it should (methods " + methods + ", instructions " + instructions +
            ", NetworkWatch46's recorder " + (sawWatch ? "seen" : "not seen") + ")");
        var distinct = production.Distinct().ToList();
        Need(distinct.Count == 0,distinct.Count + " reference(s) to the network in the launcher's own code: " + String.Join(" | ",distinct.Take(12)) +
            (distinct.Count > 12 ? " | …" : ""));
        Console.WriteLine("noNetworkIL46: " + methods + " methods, " + instructions + " instructions, " + tokens + " tokens of the launcher read: " +
            "no reference to the network outside the tests; UpdateChannel and UpdateStream gone; " + exempt.Count +
            " test types exempted by name, those that name a network type: " + String.Join(", ",testNetwork));
    }
}
}
