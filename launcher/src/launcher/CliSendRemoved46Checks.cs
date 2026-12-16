// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;
using System.Reflection;
using System.Reflection.Emit;

namespace Kelvaroq {
internal static class CliSendRemoved46Checks {
    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException("cliSendRemoved46: " + what); }
    internal static void Run(string home) {
        Need(Cli.SendRemoved == "Sending results was removed in test.46: results stay on this PC.","the message: " + Cli.SendRemoved);
        var forms = new[]{
            new[]{"send"},
            new[]{"send","run:20261209-120000"},
            new[]{"send","run:20261209-120000","--preview","--json"},
            new[]{"send","run:20261209-120000","--with-shots","--origin","agent","--owner","s","--json"},
            new[]{"SEND","--help"},
            new[]{"send","--limit","x","--bogus","sweep:a/step-1"} };
        var loaded = new List<string>();
        AssemblyLoadEventHandler seen = (o,e) => loaded.Add(e.LoadedAssembly.GetName().Name);
        var lines = new List<string>();
        AppDomain.CurrentDomain.AssemblyLoad += seen;
        Cli.Sink = lines.Add;
        try {
            foreach (var args in forms) {
                string what = String.Join(" ",args), error;
                var r = Cli.Parse(args,out error);
                Need(r != null && error == null && r.Command == "send" && r.Json == args.Contains("--json") && !r.Help,what + ": not read as send (" + error + ")");
                Cli.AsJson = r.Json;
                lines.Clear();
                int code = Cli.Sending();
                Need(code == Cli.Usage,what + ": code " + code);
                Need(Cli.LastReason == null,what + ": a reason_id (" + Cli.LastReason + ")");
                Need(lines.Count == 1,what + ": " + lines.Count + " lines (" + String.Join(" | ",lines) + ")");
                if (r.Json) {
                    var said = Files.Json.Deserialize<Dictionary<string,object>>(lines[0]);
                    Need(said != null && said.Get("event") as string == "error" && said.Get("message") as string == Cli.SendRemoved && !said.ContainsKey("reason_id"),
                        what + ": " + lines[0]);
                } else Need(lines[0] == "kelvaroq: " + Cli.SendRemoved,what + ": " + lines[0]);
                lines.Clear();
                Need(CliGate.Pass(r,home,args) == Cli.Usage && lines.Count == 1 && lines[0].Contains(Cli.SendRemoved),what + ": the gate (" + String.Join(" | ",lines) + ")");
            }
        } finally {
            AppDomain.CurrentDomain.AssemblyLoad -= seen;
            Cli.Sink = null; Cli.AsJson = false;
        }
        Need(!loaded.Any(n => n.StartsWith("System.Net",StringComparison.OrdinalIgnoreCase)),"a network assembly loaded: " + String.Join(", ",loaded));
        var named = new List<string>();
        Named(typeof(Cli).GetMethod("Sending",BindingFlags.Static | BindingFlags.NonPublic),new HashSet<MethodBase>(),named,0);
        Need(named.Count == 0,"System.Net named on send's way: " + String.Join(", ",named.Distinct()));
        Need(!Cli.Commands.Contains("send"),"send among the commands");
        Need(Cli.Help("en").Contains("Removed in test.46: results stay on this PC.") && Cli.Help("fr").Contains("Retiré en test.46 : les résultats restent sur ce PC."),"the help");
        Need(new[]{"en","fr"}.All(lang => !Cli.Help(lang).Contains("--preview") && !Cli.Help(lang).Contains("--with-shots")),"send's old options in the help");
        Console.WriteLine("cliSendRemoved46: send answered with its removal (code 2, no reason_id) in text and JSON, whatever follows it; no network touched");
    }

    static readonly Dictionary<short,OpCode> Codes = typeof(OpCodes).GetFields(BindingFlags.Public | BindingFlags.Static)
        .Select(f => (OpCode)f.GetValue(null)).ToDictionary(c => c.Value);
    static bool Network(Type type) { return type != null && (type.Namespace ?? "").StartsWith("System.Net",StringComparison.Ordinal); }
    static void Named(MethodBase method,HashSet<MethodBase> seen,List<string> named,int depth) {
        if (method == null || depth > 6 || !seen.Add(method)) return;
        var body = method.GetMethodBody();
        if (body == null) return;
        byte[] il = body.GetILAsByteArray();
        Type[] typeArgs = method.DeclaringType != null && method.DeclaringType.IsGenericType ? method.DeclaringType.GetGenericArguments() : null;
        Type[] methodArgs = method.IsGenericMethod ? method.GetGenericArguments() : null;
        for (int i = 0; i < il.Length; ) {
            bool two = il[i] == 0xFE && i + 1 < il.Length;
            short value = two ? unchecked((short)(0xFE00 | il[i + 1])) : (short)il[i];
            i += two ? 2 : 1;
            OpCode code;
            if (!Codes.TryGetValue(value,out code)) return;
            int size;
            switch (code.OperandType) {
                case OperandType.InlineNone: size = 0; break;
                case OperandType.ShortInlineBrTarget: case OperandType.ShortInlineI: case OperandType.ShortInlineVar: size = 1; break;
                case OperandType.InlineVar: size = 2; break;
                case OperandType.InlineI8: case OperandType.InlineR: size = 8; break;
                case OperandType.InlineSwitch: size = 4 + 4 * BitConverter.ToInt32(il,i); break;
                default: size = 4; break;
            }
            if (code.OperandType == OperandType.InlineField || code.OperandType == OperandType.InlineMethod ||
                code.OperandType == OperandType.InlineTok || code.OperandType == OperandType.InlineType) {
                MemberInfo member = null;
                try { member = method.Module.ResolveMember(BitConverter.ToInt32(il,i),typeArgs,methodArgs); }
                catch (ArgumentException) {} catch (BadImageFormatException) {}
                if (member != null) {
                    var field = member as FieldInfo;
                    var callee = member as MethodBase;
                    var callInfo = member as MethodInfo;
                    if (Network(member as Type ?? member.DeclaringType) || (field != null && Network(field.FieldType)) || (callInfo != null && Network(callInfo.ReturnType)))
                        named.Add((member.DeclaringType != null ? member.DeclaringType.FullName + "." : "") + member.Name);
                    if (callee != null && callee.Module == typeof(Cli).Module) Named(callee,seen,named,depth + 1);
                }
            }
            i += size;
        }
    }
}
}
