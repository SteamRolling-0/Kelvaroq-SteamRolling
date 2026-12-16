// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.IO.Pipes;
using System.Linq;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading.Tasks;

namespace Kelvaroq {
internal sealed class EngineChild : IDisposable {
    internal readonly Process Worker;
    internal readonly StreamWriter StandardInput;
    internal readonly StreamReader StandardOutput;
    readonly StreamReader error;
    Task errors;
    internal readonly bool Protected;
    internal int Id { get { return Worker.Id; } }
    internal int ExitCode { get { return Worker.ExitCode; } }
    internal void Kill() { Worker.Kill(); }
    internal bool WaitForExit(int ms) { return Worker.WaitForExit(ms); }
    internal void WaitForExit() {
        Worker.WaitForExit();
        if (errors != null) errors.GetAwaiter().GetResult();
    }
    internal void ReadErrors(Action<string> receive) {
        errors = Task.Run(delegate {
            try {
                string line;
                while ((line = error.ReadLine()) != null) receive(line);
            } catch (IOException) {} catch (ObjectDisposedException) {}
        });
    }
    EngineChild(Process worker,StreamWriter input,StreamReader output,StreamReader stderr,bool forced) {
        Worker = worker;
        StandardInput = input;
        StandardOutput = output;
        error = stderr;
        Protected = forced;
    }
    public void Dispose() {
        try { StandardInput.Dispose(); } catch (IOException) {}
        StandardOutput.Dispose();
        error.Dispose();
        Worker.Dispose();
    }

    internal static EngineChild Start(ProcessStartInfo start) {
        if (!AslrPolicy.Force || !String.Equals(Path.GetFileName(start.FileName),"kelvaroq-engine.exe",StringComparison.OrdinalIgnoreCase)) {
            var p = Process.Start(start);
            return new EngineChild(p,p.StandardInput,p.StandardOutput,p.StandardError,false);
        }
        if (start.UseShellExecute || !start.RedirectStandardInput || !start.RedirectStandardOutput || !start.RedirectStandardError)
            throw new InvalidOperationException("The preparation requires three redirected streams.");
        AnonymousPipeServerStream input = null, output = null, stderr = null;
        try {
            input = new AnonymousPipeServerStream(PipeDirection.Out,HandleInheritability.Inheritable);
            output = new AnonymousPipeServerStream(PipeDirection.In,HandleInheritability.Inheritable);
            stderr = new AnonymousPipeServerStream(PipeDirection.In,HandleInheritability.Inheritable);
            var writer = new StreamWriter(input,new UTF8Encoding(false)) { AutoFlush = true };
            var reader = new StreamReader(output,start.StandardOutputEncoding ?? Encoding.UTF8);
            var log = new StreamReader(stderr,start.StandardErrorEncoding ?? Encoding.UTF8);
            var worker = Create(start,input,output,stderr);
            return new EngineChild(worker,writer,reader,log,true);
        } catch {
            if (input != null) input.Dispose();
            if (output != null) output.Dispose();
            if (stderr != null) stderr.Dispose();
            throw;
        }
    }

    const int PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY = 0x20007;
    const int PROC_THREAD_ATTRIBUTE_HANDLE_LIST = 0x20002;
    const long PROCESS_CREATION_MITIGATION_POLICY_BOTTOM_UP_ASLR_ALWAYS_ON = 1L << 16;
    const long PROCESS_CREATION_MITIGATION_POLICY_HIGH_ENTROPY_ASLR_ALWAYS_ON = 1L << 20;
    internal const long Policy = PROCESS_CREATION_MITIGATION_POLICY_BOTTOM_UP_ASLR_ALWAYS_ON
                               | PROCESS_CREATION_MITIGATION_POLICY_HIGH_ENTROPY_ASLR_ALWAYS_ON;
    const uint EXTENDED_STARTUPINFO_PRESENT = 0x80000, CREATE_UNICODE_ENVIRONMENT = 0x400,
               CREATE_NO_WINDOW = 0x8000000, CREATE_SUSPENDED = 4, STARTF_USESTDHANDLES = 0x100;

    [StructLayout(LayoutKind.Sequential)]
    struct StartupInfoEx {
        internal int cb;
        internal IntPtr reserved, desktop, title;
        internal uint x, y, width, height, columns, rows, fill, flags;
        internal ushort show, reservedBytes;
        internal IntPtr reservedData, input, output, error, attributes;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct ProcessInfo {
        internal IntPtr process, thread;
        internal int pid, tid;
    }
    [DllImport("kernel32.dll",SetLastError=true)]
    static extern bool InitializeProcThreadAttributeList(IntPtr list,int count,int flags,ref IntPtr size);
    [DllImport("kernel32.dll",SetLastError=true)]
    static extern bool UpdateProcThreadAttribute(IntPtr list,uint flags,IntPtr key,IntPtr data,IntPtr size,IntPtr previous,IntPtr returned);
    [DllImport("kernel32.dll")]
    static extern void DeleteProcThreadAttributeList(IntPtr list);
    [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true,ExactSpelling=true)]
    static extern bool CreateProcessW(string exe,StringBuilder args,IntPtr process,IntPtr thread,bool inherit,uint flags,
                                      IntPtr environment,string folder,ref StartupInfoEx info,out ProcessInfo child);
    [DllImport("kernel32.dll",SetLastError=true)]
    static extern uint ResumeThread(IntPtr thread);
    [DllImport("kernel32.dll")]
    static extern bool TerminateProcess(IntPtr process,uint code);
    [DllImport("kernel32.dll")]
    static extern bool CloseHandle(IntPtr handle);

    static string EnvironmentBlock(ProcessStartInfo start) {
        var block = new StringBuilder();
        var vars = start.EnvironmentVariables;
        foreach (string key in vars.Keys.Cast<string>().OrderBy(k => k,StringComparer.OrdinalIgnoreCase)) {
            string value = vars[key] ?? "";
            if (key.IndexOf('\0') >= 0 || value.IndexOf('\0') >= 0) throw new ArgumentException("NUL in environment");
            block.Append(key).Append('=').Append(value).Append('\0');
        }
        return block.Length == 0 ? "\0" : block.ToString();
    }

    static Process Create(ProcessStartInfo start,AnonymousPipeServerStream input,AnonymousPipeServerStream output,AnonymousPipeServerStream error) {
        var info = new StartupInfoEx {
            cb = Marshal.SizeOf(typeof(StartupInfoEx)), flags = STARTF_USESTDHANDLES,
            input = input.ClientSafePipeHandle.DangerousGetHandle(), output = output.ClientSafePipeHandle.DangerousGetHandle(),
            error = error.ClientSafePipeHandle.DangerousGetHandle()
        };
        IntPtr bytes = IntPtr.Zero, env = IntPtr.Zero, data = IntPtr.Zero;
        bool initialized = false;
        try {
            InitializeProcThreadAttributeList(IntPtr.Zero,2,0,ref bytes);
            if (bytes == IntPtr.Zero) throw new Win32Exception();
            info.attributes = Marshal.AllocHGlobal(bytes);
            if (!InitializeProcThreadAttributeList(info.attributes,2,0,ref bytes)) throw new Win32Exception();
            initialized = true;
            data = Marshal.AllocHGlobal(8 + 3 * IntPtr.Size);
            Marshal.WriteInt64(data,Policy);
            IntPtr handles = IntPtr.Add(data,8);
            Marshal.Copy(new[]{info.input,info.output,info.error},0,handles,3);
            if (!UpdateProcThreadAttribute(info.attributes,0,(IntPtr)PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY,data,(IntPtr)8,IntPtr.Zero,IntPtr.Zero)
                || !UpdateProcThreadAttribute(info.attributes,0,(IntPtr)PROC_THREAD_ATTRIBUTE_HANDLE_LIST,handles,(IntPtr)(3 * IntPtr.Size),IntPtr.Zero,IntPtr.Zero))
                throw new Win32Exception();
            env = Marshal.StringToHGlobalUni(EnvironmentBlock(start));
            var args = new StringBuilder("\"" + start.FileName + "\" " + start.Arguments);
            uint flags = EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED;
            if (start.CreateNoWindow) flags |= CREATE_NO_WINDOW;
            ProcessInfo made;
            if (!CreateProcessW(start.FileName,args,IntPtr.Zero,IntPtr.Zero,true,flags,env,start.WorkingDirectory,ref info,out made))
                throw new Win32Exception();
            Process worker = null;
            try {
                input.DisposeLocalCopyOfClientHandle();
                output.DisposeLocalCopyOfClientHandle();
                error.DisposeLocalCopyOfClientHandle();
                worker = Process.GetProcessById(made.pid);
                if (worker.Handle == IntPtr.Zero || ResumeThread(made.thread) == UInt32.MaxValue) throw new Win32Exception();
                return worker;
            } catch {
                TerminateProcess(made.process,1);
                if (worker != null) worker.Dispose();
                throw;
            } finally {
                CloseHandle(made.thread);
                CloseHandle(made.process);
            }
        } finally {
            if (initialized) DeleteProcThreadAttributeList(info.attributes);
            Marshal.FreeHGlobal(info.attributes);
            Marshal.FreeHGlobal(data);
            Marshal.FreeHGlobal(env);
        }
    }
}
}
