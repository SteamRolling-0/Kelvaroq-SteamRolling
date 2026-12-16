// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;
using System.Numerics;
using System.Security.Cryptography;
using System.Text;

namespace Kelvaroq {
internal static class ChangelogChecks {
    const string KeyId = "changelog-test", Channel = "testers";

    internal static void Run() {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("changelogTolerant: " + what); };
        var key = new ThrowawayKey();
        need(Ed25519.Verify(key.Public,new byte[]{1,2,3},key.Sign(new byte[]{1,2,3})),"the throwaway key's signature holds for the launcher's Ed25519");
        string keyBefore = Environment.GetEnvironmentVariable("KELVAROQ_UPDATE_TEST_KEY");
        bool testKeysBefore = UpdateKeys.TestKeysForTests;
        try {
            UpdateKeys.TestKeysForTests = true;
            Environment.SetEnvironmentVariable("KELVAROQ_UPDATE_TEST_KEY",KeyId + ":" + Convert.ToBase64String(key.Public));
            need(UpdateKeys.Trusted().ContainsKey(KeyId),"the throwaway key trusted, for a service on this PC");

            Func<string,byte[]> withReleases = value => Encoding.UTF8.GetBytes("{\"format\":\"kelvaroq-changelog\",\"version\":1,\"product\":\"kelvaroq\",\"channel\":\""
                + Channel + "\",\"generated\":\"2026-12-09T20:00:00Z\",\"releases\":" + value + "}");
            Func<IEnumerable<string>,byte[]> payloadOf = releases => withReleases("[" + String.Join(",",releases) + "]");
            Func<byte[],string> signed = payload => Envelope(payload,KeyId,key.Sign(payload));
            Func<Dictionary<string,object>,string> json = r => Files.Json.Serialize(r);
            string[] languages = {"fr","en","de","es","it","pt-BR","ru"};
            Func<string,int,int,Dictionary<string,object>> release = (version,entries,chars) => {
                var highlights = new Dictionary<string,object>(); var notes = new Dictionary<string,object>();
                foreach (string l in languages) {
                    string language = l;
                    Func<string,List<object>> lines = g => Enumerable.Range(1,entries).Select(i => (object)Words(language + " " + g + " " + i + " of " + version,chars)).ToList();
                    highlights[language] = new Dictionary<string,object> { {"title","Title " + version}, {"items",lines("highlight")} };
                    notes[language] = new Dictionary<string,object> { {"new",lines("new")}, {"improved",lines("improved")}, {"fixed",lines("fixed")}, {"known",lines("known")} };
                }
                return new Dictionary<string,object> { {"version",version}, {"date","2026-12-09"}, {"channel",Channel}, {"highlights",highlights}, {"notes",notes} };
            };
            Func<Dictionary<string,object>,string,string,Dictionary<string,object>> part = (r,field,language) => (Dictionary<string,object>)((Dictionary<string,object>)r[field])[language];

            int most = Changelog.MaxChars;
            need(Changelog.Fit(null) == null && Changelog.Fit(Words("x",most)) == Words("x",most),"a line of " + most + " characters kept as it is");
            string fitted = Changelog.Fit(Words("x",most + 1));
            need(fitted.Length <= most && fitted.EndsWith(Changelog.Ellipsis,StringComparison.Ordinal),"a line of " + (most + 1) + " characters cut, \"…\" at the end");

            string longLine = Words("A long line",600), pairs = String.Concat(Enumerable.Repeat("\uD83D\uDE00",300));
            var first = release("0.3.1-test.33",3,120);
            part(first,"notes","en")["fixed"] = new List<object> { "Before", longLine, "After" };
            part(first,"notes","en")["known"] = new List<object> { pairs };
            part(first,"highlights","fr")["title"] = Words("Un titre",600);
            part(first,"highlights","en")["image"] = "https://example.net/33.png";
            var three = new List<string> { json(first), json(release("0.3.1-test.32",3,120)), json(release("0.3.1-test.31",3,120)) };
            byte[] good = payloadOf(three);
            string goodText = signed(good);
            var file = Changelog.Open(goodText,Channel);
            need(file != null && file.releases.Select(r => r.version).SequenceEqual(new[]{"0.3.1-test.33","0.3.1-test.32","0.3.1-test.31"}),"a line of 600 characters: the file read, every release kept");
            var fixedEn = file.releases[0].notes["en"].@fixed;
            need(fixedEn.Count == 3 && fixedEn[0] == "Before" && fixedEn[2] == "After","the lines around it kept as they are");
            string cut = fixedEn[1];
            need(cut.Length <= most && cut.Length > most - 80 && cut.EndsWith(Changelog.Ellipsis,StringComparison.Ordinal)
                && longLine.StartsWith(cut.Substring(0,cut.Length - 1),StringComparison.Ordinal) && longLine[cut.Length - 1] == ' ',"the long line cut at a space, \"…\" at the end: " + cut);
            string pairCut = file.releases[0].notes["en"].known[0];
            need(pairCut.Length <= most && pairCut.EndsWith(Changelog.Ellipsis,StringComparison.Ordinal) && (pairCut.Length - 1) % 2 == 0
                && pairs.StartsWith(pairCut.Substring(0,pairCut.Length - 1),StringComparison.Ordinal),"a line of UTF-16 pairs cut between two of them (" + pairCut.Length + " characters)");
            var titleFr = file.releases[0].highlights["fr"].title;
            need(titleFr.Length <= most && titleFr.EndsWith(Changelog.Ellipsis,StringComparison.Ordinal) && file.releases[0].highlights["en"].title == "Title 0.3.1-test.33","a title of 600 characters cut, the other languages' as they are");
            need(file.releases[0].notes["de"].@new.Count == 3 && file.releases[1].notes["en"].@fixed.SequenceEqual(((List<object>)part(release("0.3.1-test.32",3,120),"notes","en")["fixed"]).Cast<string>()),
                "the other languages and releases kept word for word");
            need(file.SetAside.Count == 3 && file.SetAside.Any(s => s.StartsWith("v0.3.1-test.33 notes.en.fixed: 1 line(s) cut",StringComparison.Ordinal))
                && file.SetAside.Any(s => s.StartsWith("v0.3.1-test.33 highlights.fr.title: cut",StringComparison.Ordinal)),"what was cut said for launcher.log: " + String.Join(" | ",file.SetAside));

            var envelope = Files.Json.Deserialize<SignedChannel>(goodText);
            byte[] sig = Convert.FromBase64String(envelope.signatures[0].sig);
            string text = Encoding.UTF8.GetString(good);
            byte[] later = Encoding.UTF8.GetBytes(text.Replace("\"After\"","\"Later\""));
            need(Changelog.Open(Envelope(good,KeyId,sig),Channel) != null && Changelog.Parse(later,Channel) != null && Changelog.Open(Envelope(later,KeyId,sig),Channel) == null,"a word of the payload changed under the same signature: refused whole");
            byte[] precut = Encoding.UTF8.GetBytes(text.Replace(longLine,Changelog.Fit(longLine)));
            need(Changelog.Parse(precut,Channel) != null && Changelog.Open(Envelope(precut,KeyId,sig),Channel) == null,"the payload with its long line already cut under the original signature: refused whole");
            var flipped = (byte[])sig.Clone(); flipped[5] ^= 1;
            need(Changelog.Open(Envelope(good,KeyId,flipped),Channel) == null,"a byte of the signature changed: refused whole");
            need(Changelog.Open(Envelope(good,"other",sig),Channel) == null,"a key the launcher does not know: refused whole");
            need(Changelog.Open(Envelope(good,KeyId,new ThrowawayKey().Sign(good)),Channel) == null,"signed by another key under the trusted name: refused whole");
            need(Changelog.Open(Files.Json.Serialize(new SignedChannel { payload = envelope.payload, signatures = new List<ChannelSignature>() }),Channel) == null
                && Changelog.Open(Files.Json.Serialize(new SignedChannel { payload = envelope.payload }),Channel) == null,"no signature: refused whole");
            need(Changelog.Open("not json",Channel) == null && Changelog.Open(signed(Encoding.UTF8.GetBytes("{ not json")),Channel) == null
                && Changelog.Open(signed(new byte[]{0xff,0xfe,0x7b}),Channel) == null,"unreadable JSON, signed or not: refused whole");
            need(Changelog.Open(goodText,"beta") == null && Changelog.Open(signed(Encoding.UTF8.GetBytes(text.Replace("\"kelvaroq-changelog\"","\"other\""))),Channel) == null
                && Changelog.Open(signed(Encoding.UTF8.GetBytes(text.Replace("\"version\":1,","\"version\":2,"))),Channel) == null
                && Changelog.Open(signed(withReleases("{\"0\":" + three[0] + "}")),Channel) == null && Changelog.Open(signed(withReleases("null")),Channel) == null,
                "another channel, format or version, releases not a list or absent: refused whole");
            UpdateKeys.TestKeysForTests = false;
            need(!UpdateKeys.Trusted().ContainsKey(KeyId) && Changelog.Open(goodText,Channel) == null,"outside a self-test: the throwaway key never trusted");
            UpdateKeys.TestKeysForTests = true;

            var many = release("0.3.1-test.20",3,100);
            part(many,"notes","en")["new"] = Enumerable.Range(1,Changelog.MaxEntries + 5).Select(i => (object)("Entry " + i)).ToList();
            part(many,"notes","en")["improved"] = "not a list";
            part(many,"notes","en")["fixed"] = new List<object> { "Kept", null, 12, new Dictionary<string,object>(), "Kept too" };
            part(many,"highlights","en")["title"] = 7;
            many["date"] = 20261209;
            var bounds = new List<string> {
                json(release("0.3.1-test.22",3,100)),
                json(new Dictionary<string,object> { {"version",""}, {"notes",new Dictionary<string,object>()} }),
                json(new Dictionary<string,object> { {"version",new string('9',65)} }),
                json(new Dictionary<string,object> { {"version",21} }),
                "\"not a release\"",
                "null",
                json(many),
                json(new Dictionary<string,object> { {"version","0.3.1-test.19"}, {"highlights","not an object"},
                    {"notes",new Dictionary<string,object> { {"en","not an object"}, {"fr",null} }} }),
            };
            var kept = Changelog.Open(signed(payloadOf(bounds)),Channel);
            need(kept != null && kept.releases.Select(r => r.version).SequenceEqual(new[]{"0.3.1-test.22","0.3.1-test.20","0.3.1-test.19"}),
                "releases without a proper version (empty, 65 characters, a number, not an object) set aside, the others kept in order");
            var m = kept.releases[1].notes["en"];
            need(m.@new.Count == Changelog.MaxEntries && m.@new[0] == "Entry 1" && m.@new[Changelog.MaxEntries - 1] == "Entry " + Changelog.MaxEntries,
                (Changelog.MaxEntries + 5) + " entries: the first " + Changelog.MaxEntries + " kept");
            need(m.improved == null && m.@fixed.SequenceEqual(new[]{"Kept","Kept too"}) && m.known.Count == 3,"a group of the wrong type set aside, entries of the wrong type set aside, the others kept");
            need(kept.releases[1].date == null && kept.releases[1].highlights["en"].title == null && kept.releases[1].highlights["en"].items.Count == 3
                && kept.releases[1].notes["fr"].@new.Count == 3,"fields of the wrong type set aside, the rest of the release kept");
            need(kept.releases[2].highlights == null && kept.releases[2].notes != null && kept.releases[2].notes.Count == 0,"highlights and notes not objects: set aside, the release kept");
            foreach (string said in new[]{ "release #2 set aside", "release #3 set aside", "release #4 set aside", "release #5 set aside: not an object", "release #6 set aside",
                "v0.3.1-test.20.date set aside: not text", "v0.3.1-test.20 highlights.en.title set aside: not text", "v0.3.1-test.20 notes.en.new: 5 entry(ies) past",
                "v0.3.1-test.20 notes.en.improved set aside: not a list", "v0.3.1-test.20 notes.en.fixed: 3 entry(ies) not text", "v0.3.1-test.19.highlights set aside: not an object",
                "v0.3.1-test.19 notes.en set aside: not an object" })
                need(kept.SetAside.Any(s => s.StartsWith(said,StringComparison.Ordinal)),"set aside and said: " + said + " (" + String.Join(" | ",kept.SetAside) + ")");
            var crowd = Enumerable.Range(0,Changelog.MaxReleases + 5).Select(i => json(new Dictionary<string,object> { {"version","0.0." + (300 - i)} })).ToList();
            var crowded = Changelog.Open(signed(payloadOf(crowd)),Channel);
            need(crowded != null && crowded.releases.Count == Changelog.MaxReleases && crowded.releases[0].version == "0.0.300"
                && crowded.releases[Changelog.MaxReleases - 1].version == "0.0." + (300 - Changelog.MaxReleases + 1) && crowded.SetAside.Any(s => s.StartsWith("5 release(s) past",StringComparison.Ordinal)),
                (Changelog.MaxReleases + 5) + " releases: the newest " + Changelog.MaxReleases + " kept");
            need(Changelog.Open(signed(payloadOf(new[]{ "\"x\"", "{}" })),Channel) == null,"no release could be kept: refused whole, the kept file stays");
            var empty = Changelog.Open(signed(payloadOf(new string[0])),Channel);
            need(empty != null && empty.releases.Count == 0,"an empty list of releases: read, as before");

            Func<int,List<string>> upTo = size => {
                var list = new List<string>(); int bytes = payloadOf(new string[0]).Length;
                for (int i = 0; ; i++) {
                    string r = json(release("0.3.1-test." + (900 - i),10,180));
                    int more = Encoding.UTF8.GetByteCount(r) + 1;
                    if (bytes + more > size) return list;
                    list.Add(r); bytes += more;
                }
            };
            var half = upTo(500 * 1024);
            byte[] near = payloadOf(half);
            var read = Changelog.Open(signed(near),Channel);
            need(near.Length > 400 * 1024 && near.Length <= 500 * 1024 && read != null && read.releases.Count == half.Count && read.SetAside.Count == 0,
                "500 KiB of releases (" + near.Length + " bytes, " + half.Count + " releases): read whole");
            var full = upTo(Changelog.MaxBytes);
            byte[] edge = payloadOf(full);
            string edgeText = signed(edge);
            var big = Changelog.Open(edgeText,Channel);
            need(edge.Length > Changelog.MaxBytes - 100 * 1024 && edge.Length <= Changelog.MaxBytes && Encoding.UTF8.GetByteCount(edgeText) <= Changelog.MaxBytes * 2
                && big != null && big.releases.Count == full.Count && big.SetAside.Count == 0,"just under the hard limit (" + edge.Length + " bytes, " + full.Count + " releases): read whole");
            full.Add(json(release("0.3.1-test.1",20,180)));
            byte[] over = payloadOf(full);
            need(over.Length > Changelog.MaxBytes && Changelog.Parse(over,Channel) != null && Changelog.Open(signed(over),Channel) == null,
                "over the hard limit (" + over.Length + " bytes), signed by a trusted key: refused whole");
            need(Changelog.Open(new string(' ',Changelog.MaxBytes * 2 + 1),Channel) == null,"a text over MaxBytes * 2: refused before it is read");
            Console.WriteLine("changelogTolerant: a line of 600 characters cut alone (at a space, between UTF-16 pairs, \"…\"), the rest kept word for word; "
                + "entries past " + Changelog.MaxEntries + ", fields of the wrong type and releases without a proper version set aside alone, said for launcher.log; past "
                + Changelog.MaxReleases + " releases the oldest go; " + near.Length + " and " + edge.Length + " bytes read; refused whole: payload or signature changed, "
                + "untrusted key, no signature, unreadable JSON, another channel or format, over " + Changelog.MaxBytes + " bytes");
        } finally {
            Environment.SetEnvironmentVariable("KELVAROQ_UPDATE_TEST_KEY",keyBefore);
            UpdateKeys.TestKeysForTests = testKeysBefore;
        }
    }
    internal static string Envelope(byte[] payload,string keyId,byte[] signature) {
        return Files.Json.Serialize(new SignedChannel { payload = Convert.ToBase64String(payload),
            signatures = new List<ChannelSignature> { new ChannelSignature { key = keyId, sig = Convert.ToBase64String(signature) } } });
    }
    static string Words(string head,int length) {
        var text = new StringBuilder(head);
        while (text.Length < length) text.Append(" word").Append(text.Length % 7);
        return text.ToString(0,length);
    }

    internal sealed class ThrowawayKey {
        static readonly BigInteger P = BigInteger.Pow(2,255) - 19;
        static readonly BigInteger L = BigInteger.Pow(2,252) + BigInteger.Parse("27742317777372353535851937790883648493");
        static readonly BigInteger D = Mod(-121665 * BigInteger.ModPow(121666,P - 2,P));
        static readonly BigInteger[] B = BasePoint();
        readonly BigInteger scalar;
        readonly byte[] prefix = new byte[32];
        internal readonly byte[] Public;

        internal ThrowawayKey() {
            var seed = new byte[32];
            using (var random = RandomNumberGenerator.Create()) random.GetBytes(seed);
            byte[] h = Hash(seed);
            h[0] &= 248; h[31] &= 127; h[31] |= 64;
            scalar = Little(h,0,32);
            Buffer.BlockCopy(h,32,prefix,0,32);
            Public = Encode(Multiply(scalar,B));
            Array.Clear(seed,0,seed.Length); Array.Clear(h,0,h.Length);
        }
        internal byte[] Sign(byte[] message) {
            BigInteger r = Little(Hash(prefix,message),0,64) % L;
            byte[] point = Encode(Multiply(r,B));
            BigInteger k = Little(Hash(point,Public,message),0,64) % L;
            byte[] s = ((r + k * scalar) % L).ToByteArray();
            var signature = new byte[64];
            Buffer.BlockCopy(point,0,signature,0,32);
            Buffer.BlockCopy(s,0,signature,32,Math.Min(s.Length,32));
            return signature;
        }
        static byte[] Hash(params byte[][] parts) {
            using (var sha = SHA512.Create()) {
                foreach (var part in parts) sha.TransformBlock(part,0,part.Length,null,0);
                sha.TransformFinalBlock(new byte[0],0,0);
                return sha.Hash;
            }
        }
        static BigInteger Mod(BigInteger a) { a %= P; return a.Sign < 0 ? a + P : a; }
        static BigInteger Little(byte[] bytes,int offset,int count) {
            var copy = new byte[count + 1];
            Buffer.BlockCopy(bytes,offset,copy,0,count);
            return new BigInteger(copy);
        }
        static BigInteger[] Add(BigInteger[] p,BigInteger[] q) {
            BigInteger a = Mod((p[1] - p[0]) * (q[1] - q[0])), b = Mod((p[1] + p[0]) * (q[1] + q[0]));
            BigInteger c = Mod(2 * p[3] * q[3] * D), d = Mod(2 * p[2] * q[2]);
            BigInteger e = b - a, f = d - c, g = d + c, h = b + a;
            return new[]{ Mod(e * f), Mod(g * h), Mod(f * g), Mod(e * h) };
        }
        static BigInteger[] Multiply(BigInteger s,BigInteger[] p) {
            var q = new[]{ BigInteger.Zero, BigInteger.One, BigInteger.One, BigInteger.Zero };
            while (s.Sign > 0) {
                if (!s.IsEven) q = Add(q,p);
                p = Add(p,p);
                s >>= 1;
            }
            return q;
        }
        static BigInteger[] BasePoint() {
            BigInteger y = Mod(4 * BigInteger.ModPow(5,P - 2,P));
            BigInteger x2 = Mod((y * y - 1) * BigInteger.ModPow(Mod(D * y * y + 1),P - 2,P));
            BigInteger x = BigInteger.ModPow(x2,(P + 3) / 8,P);
            if (!Mod(x * x - x2).IsZero) x = Mod(x * BigInteger.ModPow(2,(P - 1) / 4,P));
            if (!x.IsEven) x = P - x;
            return new[]{ x, y, BigInteger.One, Mod(x * y) };
        }
        static byte[] Encode(BigInteger[] p) {
            BigInteger z = BigInteger.ModPow(p[2],P - 2,P);
            BigInteger x = Mod(p[0] * z), y = Mod(p[1] * z);
            var bytes = new byte[32];
            byte[] little = y.ToByteArray();
            Buffer.BlockCopy(little,0,bytes,0,Math.Min(little.Length,32));
            if (!x.IsEven) bytes[31] |= 0x80;
            return bytes;
        }
    }
}
}
