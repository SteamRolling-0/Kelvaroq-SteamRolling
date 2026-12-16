#if KELVAROQ_PC_BIND
using System;
using System.IO;
using System.Text;
using System.Text.RegularExpressions;

namespace Kelvaroq {
internal static class TesterField {
    internal const int Size = 7168;
    const string Prefix = "KELVAROQ-BUILD-PQ1[", Suffix = "]KV-END";
    internal static readonly Regex Format = new Regex(
        @"\Akvbuild1:[a-f0-9]{32}:[1-9][0-9]{0,19}:[a-f0-9]{32}:[0-9]+\.[0-9]+\.[0-9]+-test\.[0-9]+:[1-9][0-9]{0,11}:[a-f0-9]{64}:[a-f0-9]{6746}\z");

    static long Offset(FileStream file,out string value) {
        int count = (int)Math.Min(file.Length,128 * 1024);
        long start = file.Length - count;
        file.Position = start;
        byte[] bytes = new BinaryReader(file).ReadBytes(count);
        string tail = Encoding.ASCII.GetString(bytes);
        int pos = tail.IndexOf(Prefix,StringComparison.Ordinal);
        int field = pos + Prefix.Length;
        if (pos < 0 || pos != tail.LastIndexOf(Prefix,StringComparison.Ordinal) ||
            field + Size + Suffix.Length > tail.Length || tail.Substring(field+Size,Suffix.Length) != Suffix)
            throw new InvalidDataException("Missing tester manifest");
        value = tail.Substring(field,Size).TrimEnd(' ');
        return start + field;
    }
    internal static string Read(string path) {
        string claim;
        using (var file = File.OpenRead(path)) Offset(file,out claim);
        if (!Format.IsMatch(claim)) throw new InvalidDataException("Invalid tester manifest");
        return claim;
    }
    internal static void Install(string path,string claim) {
        if (claim == null || claim.Length > Size || !Format.IsMatch(claim))
            throw new InvalidDataException("Invalid tester manifest");
        using (var file = new FileStream(path,FileMode.Open,FileAccess.ReadWrite,FileShare.None)) {
            string before;
            long offset = Offset(file,out before);
            if (before == claim) return;
            if (before.Length != 0) throw new InvalidDataException("Expected a fresh template");
            file.Position = offset;
            byte[] data = Encoding.ASCII.GetBytes(claim.PadRight(Size));
            file.Write(data,0,data.Length);
            file.Flush(true);
        }
        if (Read(path) != claim) throw new InvalidDataException("Incomplete tester manifest");
    }
    internal static string BlankHash(string path,out string claim) {
        using (var file = File.OpenRead(path)) {
            long offset = Offset(file,out claim);
            if (!Format.IsMatch(claim)) throw new InvalidDataException("Invalid tester manifest");
            file.Position = 0;
            using (var sha = System.Security.Cryptography.SHA256.Create()) {
                var buffer = new byte[1 << 20];
                byte[] blank = Encoding.ASCII.GetBytes(new string(' ',Size));
                long at = 0; int n;
                while ((n = file.Read(buffer,0,buffer.Length)) > 0) {
                    long first = Math.Max(at,offset), end = Math.Min(at + n,offset + Size);
                    if (first < end) Buffer.BlockCopy(blank,(int)(first - offset),buffer,(int)(first - at),(int)(end - first));
                    sha.TransformBlock(buffer,0,n,null,0);
                    at += n;
                }
                sha.TransformFinalBlock(buffer,0,0);
                return BitConverter.ToString(sha.Hash).Replace("-","").ToLowerInvariant();
            }
        }
    }
}
}
#endif
