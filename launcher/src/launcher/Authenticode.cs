using System;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;

namespace Kelvaroq {
internal static class Authenticode {
    [StructLayout(LayoutKind.Sequential)]
    sealed class TrustFile {
        public uint cbStruct = (uint)Marshal.SizeOf(typeof(TrustFile));
        [MarshalAs(UnmanagedType.LPWStr)] public string path;
        public IntPtr file = IntPtr.Zero, subject = IntPtr.Zero;
    }
    [StructLayout(LayoutKind.Sequential)]
    sealed class TrustData : IDisposable {
        public uint cbStruct = (uint)Marshal.SizeOf(typeof(TrustData));
        public IntPtr policy = IntPtr.Zero, sip = IntPtr.Zero;
        public uint ui = 2, revocation = 0, choice = 1;
        public IntPtr fileInfo;
        public uint stateAction = 0;
        public IntPtr state = IntPtr.Zero, url = IntPtr.Zero;
        public uint provider = 0x1000, context = 0;
        public IntPtr settings = IntPtr.Zero;
        internal TrustData(string path) {
            fileInfo = Marshal.AllocCoTaskMem(Marshal.SizeOf(typeof(TrustFile)));
            Marshal.StructureToPtr(new TrustFile { path = path },fileInfo,false);
        }
        public void Dispose() {
            if (fileInfo != IntPtr.Zero) { Marshal.DestroyStructure(fileInfo,typeof(TrustFile)); Marshal.FreeCoTaskMem(fileInfo); fileInfo = IntPtr.Zero; }
        }
    }
    [DllImport("wintrust.dll",ExactSpelling = true,CharSet = CharSet.Unicode)]
    static extern int WinVerifyTrust(IntPtr window,[MarshalAs(UnmanagedType.LPStruct)] Guid action,[In] TrustData data);
    static readonly Guid GenericVerify = new Guid("00AAC56B-CD44-11d0-8CC2-00C04FC295EE");
    internal sealed class SignedBy {
        internal readonly string Subject, Thumbprint;
        internal SignedBy(string subject,string thumbprint) { Subject = subject; Thumbprint = thumbprint; }
    }
    internal static string Signer(string path) {
        var signed = Certificate(path);
        return signed == null ? null : signed.Subject;
    }
    internal static SignedBy Certificate(string path) {
        try {
            using (var data = new TrustData(path))
                if (WinVerifyTrust(IntPtr.Zero,GenericVerify,data) != 0) return null;
            var certificate = new X509Certificate2(X509Certificate.CreateFromSignedFile(path));
            return new SignedBy(certificate.Subject,certificate.Thumbprint);
        } catch (CryptographicException) { return null; }
    }
}
}
